//! Die drei Methoden über die Bedienschnittstelle `methoden_parameter::optionen` und `stapeln`,
//! geprüft an zwei synthetischen Fokusreihen mit bekannter Tiefe (`fokusreihe`).
//!
//! **Schräge Ebene (`Rampe`), das Kriterium wörtlich:** Die Tiefe steigt stetig
//! über die Bildbreite, jedes Messband überdeckt knapp zwei Bilder Tiefe. Kein
//! Einzelbild ist im ganzen Band scharf, also gilt hier „in jedem Band schärfer als
//! jedes Einzelbild“ ohne Abstriche, für allen drei Methoden, mit Ausrichten aus und an (an:
//! gegen die mit denselben Transformationen verzerrten Quellen). Gebrochene Tiefen
//! berühren Parabel-Subpixel und Interpolation von Tiefenkarte; Tiefenkarte muss die Tiefe im Mittel auf
//! 0,15 Bild treffen (gemessen 0,08; ganzzahlige Karte 0,25, Subpixel mit falschem
//! Vorzeichen 0,5). Zusätzlich ein Mindestanteil der Schärfe der scharfen Wahrheit:
//! Gewichtet 0,85, Tiefenkarte 0,8, Pyramide 0,8 (gemessen Gewichtet 0,92, Tiefenkarte 0,93, Pyramide 0,87). Die Tiefenkarten-Schwelle liegt
//! zwischen korrekter linearer Mischung an der wahren Tiefe (0,88) und vertauschten
//! Gewichten (0,5); beides prüfen die Negativkontrollen.
//!
//! **Felder konstanter Tiefe (`Szene`):** Hier ist die Quelle `d` im Feld `d` selbst
//! die Wahrheit, „schärfer als jedes Einzelbild“ kann dort nicht wörtlich gelten.
//! Geprüft wird je Feld K1: Ergebnis erreicht mindestens `anteil` der Schärfe der dort
//! scharfen Quelle (Gewichtet 0,95, Tiefenkarte und Pyramide 0,97, knapp unter den gemessenen 0,974/1,0/0,992),
//! und K2: Ergebnis ist schärfer als jede andere Quelle. Dazu die Tiefenkarte ±1 Bild.
//!
//! Schärfe = mittlerer quadrierter Laplace-Wert der Luminanz.
#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
mod fokusreihe;

use fokus_stapler::{
    fusion_gewichtet, fusion_tiefenkarte,
    methoden_parameter::{self, Methode, MethodenParameter},
    pyramide::Ebene,
    reihe, stapeln, Ausgabe, Bild, Optionen, StaplerFehler, Tonwert,
};
use fokusreihe::{feldschaerfe, lum_lesen, Szene};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "stapler-methoden-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

/// Feldrand, der nicht gemessen wird: deckt Messfenster, Glättung und den
/// Regionsradius der Pyramide (etwa 36 px) ab.
const RAND: usize = 40;
const BREITE: usize = 512;
const HOEHE: usize = 256;
const N: usize = 8;

fn basis(ausrichten: bool) -> Optionen {
    Optionen {
        speicher_mb: 512,
        threads: 2,
        eingabe_linear: true,
        ausrichten,
        ausgabe: Ausgabe {
            tonwert: Tonwert::Linear16,
            belichtung_ev: 0.0,
        },
        ..Optionen::default()
    }
}

/// K1 und K2 (siehe Modulkommentar). `Err` nennt das erste verletzte Feld.
fn pruefen(ergebnis: &[f32], quellen: &[Vec<f32>], s: &Szene, anteil: f64) -> Result<(), String> {
    let res = feldschaerfe(ergebnis, s, RAND);
    let einzel: Vec<Vec<f64>> = quellen.iter().map(|q| feldschaerfe(q, s, RAND)).collect();
    for (feld, &d) in s.tiefe.iter().enumerate() {
        let scharf = einzel[d][feld];
        if res[feld] < anteil * scharf {
            return Err(format!(
                "K1 Feld {feld} (Tiefe {d}): {:.3e} < {anteil} · {:.3e}",
                res[feld], scharf
            ));
        }
        for (k, e) in einzel.iter().enumerate() {
            if k != d && res[feld] <= e[feld] {
                return Err(format!(
                    "K2 Feld {feld}: Ergebnis {:.3e} ≤ Quelle {k} {:.3e}",
                    res[feld], e[feld]
                ));
            }
        }
    }
    Ok(())
}

fn rendern(m: Methode, ordner: &Path, s: &Szene, ausrichten: bool) -> PathBuf {
    let r = s.schreiben(ordner, 0);
    let o = methoden_parameter::optionen(
        &basis(ausrichten),
        &MethodenParameter {
            methode: m,
            ..MethodenParameter::default()
        },
    )
    .unwrap();
    let ziel = ordner.join(format!("ergebnis-{m:?}"));
    let e = stapeln(&r, &o, &mut AtomicBool::new(false), &ziel).unwrap();
    assert!(ziel.join("fertig").is_file());
    assert!(!ziel.join(".arbeit").exists());
    e.bild
}

fn methode_pruefen(m: Methode, anteil: f64) -> (Szene, Temp) {
    let t = Temp::new();
    let s = Szene::neu(BREITE, HOEHE, N);
    let bild = rendern(m, &t.0, &s, false);
    let (w, h, lum) = lum_lesen(&bild);
    assert_eq!(
        (w, h),
        (BREITE, HOEHE),
        "Ausrichten aus behält die Quellmaße"
    );
    let quellen: Vec<_> = (0..N).map(|k| s.quelle(k)).collect();
    let res = feldschaerfe(&lum, &s, RAND);
    let scharf: Vec<_> = s
        .tiefe
        .iter()
        .enumerate()
        .map(|(f, &d)| feldschaerfe(&quellen[d], &s, RAND)[f])
        .collect();
    eprintln!(
        "{m:?}: Anteil je Feld {:?}",
        res.iter()
            .zip(&scharf)
            .map(|(a, b)| (a / b * 1000.0).round() / 1000.0)
            .collect::<Vec<_>>()
    );
    pruefen(&lum, &quellen, &s, anteil).unwrap();
    (s, t)
}

#[test]
fn methode_gewichtet_ist_in_jedem_feld_scharf() {
    let (_, t) = methode_pruefen(Methode::Gewichtet, 0.95);
    let side: serde_json::Value =
        serde_json::from_slice(&std::fs::read(t.0.join("ergebnis-Gewichtet/stapel.json")).unwrap())
            .unwrap();
    assert_eq!(side["verfahren"]["name"], "gewichtet");
    assert_eq!(
        side["verfahren"]["parameter"]["exponent"],
        f64::from(fusion_gewichtet::EXPONENT)
    );
    assert!(!t.0.join("ergebnis-Gewichtet/tiefe16.tiff").exists());
}

#[test]
fn methode_pyramide_ist_in_jedem_feld_scharf() {
    let (_, t) = methode_pruefen(Methode::Pyramide, 0.97);
    let side: serde_json::Value =
        serde_json::from_slice(&std::fs::read(t.0.join("ergebnis-Pyramide/stapel.json")).unwrap())
            .unwrap();
    assert_eq!(side["verfahren"]["name"], "pyramide");
}

/// Mittlere absolute Abweichung der Tiefenkarte je Feldinneres.
fn tiefenfehler(index: &[f32], s: &Szene) -> Vec<f64> {
    s.tiefe
        .iter()
        .enumerate()
        .map(|(feld, &d)| {
            let [x0, x1, y0, y1] = s.inneres(feld, RAND);
            let mut summe = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    summe += (index[y * s.breite + x] as f64 - d as f64).abs();
                }
            }
            summe / ((x1 - x0) * (y1 - y0)) as f64
        })
        .collect()
}
fn tiefe_trifft(index: &[f32], s: &Szene) -> Result<(), String> {
    let fehler = tiefenfehler(index, s);
    let mittel = fehler.iter().sum::<f64>() / fehler.len() as f64;
    if mittel > 1.0 || fehler.iter().any(|f| *f > 1.0) {
        return Err(format!("Tiefenfehler je Feld {fehler:?}, Mittel {mittel}"));
    }
    Ok(())
}

#[test]
fn methode_tiefenkarte_ist_in_jedem_feld_scharf_und_trifft_die_tiefe() {
    let (s, t) = methode_pruefen(Methode::Tiefenkarte, 0.97);
    let ziel = t.0.join("ergebnis-Tiefenkarte");
    let side: serde_json::Value =
        serde_json::from_slice(&std::fs::read(ziel.join("stapel.json")).unwrap()).unwrap();
    assert_eq!(side["verfahren"]["name"], "tiefenkarte");
    assert!(side["befund"]["tiefe"]["indexspanne"].is_array());
    let mut decoder =
        tiff::decoder::Decoder::new(std::fs::File::open(ziel.join("tiefe16.tiff")).unwrap())
            .unwrap();
    assert_eq!(decoder.colortype().unwrap(), tiff::ColorType::Gray(16));
    assert_eq!(decoder.dimensions().unwrap(), (BREITE as u32, HOEHE as u32));
    let tiff::decoder::DecodingResult::U16(codes) = decoder.read_image().unwrap() else {
        panic!("tiefe16.tiff ist nicht 16 Bit");
    };
    // Kodierung laut tiefe.json: 1..65535 entsprechen Bild 1..N, 0 = unbekannt.
    assert!(codes.iter().all(|c| *c > 0));
    let index: Vec<f32> = codes
        .iter()
        .map(|c| (*c as f32 - 1.0) / 65534.0 * (N - 1) as f32)
        .collect();
    let fehler = tiefenfehler(&index, &s);
    eprintln!("Tiefenkarte: mittlerer Tiefenfehler je Feld {fehler:?}");
    tiefe_trifft(&index, &s).unwrap();
    assert!(ziel.join("tiefe.json").is_file());
}

#[test]
fn negativkontrollen_scheitern_an_denselben_kriterien() {
    let s = Szene::neu(BREITE, HOEHE, N);
    let quellen: Vec<_> = (0..N).map(|k| s.quelle(k)).collect();
    // Nur Bild 0: in allen Feldern mit Tiefe ≠ 0 unscharf.
    assert!(pruefen(&quellen[0], &quellen, &s, 0.8).is_err());
    // Ungewichteter Mittelwert aller Bilder: die stärkere Kontrolle für Gewichtet.
    let mittel: Vec<f32> = (0..s.breite * s.hoehe)
        .map(|i| quellen.iter().map(|q| q[i]).sum::<f32>() / N as f32)
        .collect();
    let fehler = pruefen(&mittel, &quellen, &s, 0.8).unwrap_err();
    eprintln!("Mittelwert scheitert: {fehler}");
    // Die scharfe Wahrheit besteht (Kriterium ist erfüllbar).
    let wahr: Vec<f32> = (0..s.breite * s.hoehe)
        .map(|i| quellen[s.tiefe[s.feld(i % s.breite, i / s.breite)]][i])
        .collect();
    pruefen(&wahr, &quellen, &s, 0.9).unwrap();
    // Tiefenkarte: eine konstante Karte trifft nicht, die wahre Karte trifft.
    let konstant = vec![(N - 1) as f32 / 2.0; s.breite * s.hoehe];
    assert!(tiefe_trifft(&konstant, &s).is_err());
    let richtig: Vec<f32> = (0..s.breite * s.hoehe)
        .map(|i| s.tiefe[s.feld(i % s.breite, i / s.breite)] as f32)
        .collect();
    tiefe_trifft(&richtig, &s).unwrap();
}

fn ebenen(t: &Temp, s: &Szene) -> Vec<Ebene> {
    (0..s.n)
        .map(|k| {
            let l: Vec<f32> = s
                .quelle(k)
                .into_iter()
                .map(|v| v / fokusreihe::LUM)
                .collect();
            Ebene::schreiben(
                &t.0.join(format!("e-{k}.f32")),
                &Bild {
                    breite: s.breite,
                    hoehe: s.hoehe,
                    rgb: l.into_iter().map(|v| [v, 0.9 * v, 0.8 * v]).collect(),
                },
            )
            .unwrap()
        })
        .collect()
}

#[test]
fn kachelgrenzen_veraendern_gewichtet_und_tiefenkarte_nicht() {
    let t = Temp::new();
    let s = Szene::neu(160, 96, 4);
    let q = ebenen(&t, &s);
    let gross = Optionen {
        kachel_kante: 1024,
        ..basis(false)
    };
    let klein = Optionen {
        kachel_kante: 8,
        threads: 3,
        ..basis(false)
    };
    let f = AtomicBool::new(false);
    let max_diff = |a: &Bild, b: &Bild| {
        a.rgb
            .iter()
            .flatten()
            .zip(b.rgb.iter().flatten())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0_f32, f32::max)
    };
    let a1 = fusion_gewichtet::fusion(&q, &gross, &f).unwrap();
    let a2 = fusion_gewichtet::fusion(&q, &klein, &f).unwrap();
    assert!(max_diff(&a1, &a2) < 1e-5, "A: {}", max_diff(&a1, &a2));
    let b1 = fusion_tiefenkarte::fusion(&q, &gross, &f).unwrap();
    let b2 = fusion_tiefenkarte::fusion(&q, &klein, &f).unwrap();
    assert!(max_diff(&b1.bild, &b2.bild) < 1e-5);
    let d = b1
        .tiefe
        .index
        .iter()
        .zip(&b2.tiefe.index)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0_f32, f32::max);
    assert!(d < 1e-4, "Tiefe: {d}");
    // Gleiche Kachelung, anderer Thread-Zahl: bitgleich.
    let a3 = fusion_gewichtet::fusion(
        &q,
        &Optionen {
            threads: 1,
            ..klein.clone()
        },
        &f,
    )
    .unwrap();
    assert_eq!(a2.rgb, a3.rgb);
}

#[test]
fn zu_kleines_budget_meldet_speicher() {
    let t = Temp::new();
    let s = Szene::neu(400, 400, 2);
    let q = ebenen(&t, &s);
    let o = Optionen {
        speicher_mb: 1,
        ..basis(false)
    };
    let f = AtomicBool::new(false);
    assert!(matches!(
        fusion_gewichtet::fusion(&q, &o, &f),
        Err(StaplerFehler::Speicher(_))
    ));
    assert!(matches!(
        fusion_tiefenkarte::fusion(&q, &o, &f),
        Err(StaplerFehler::Speicher(_))
    ));
}

#[test]
fn einzelbild_bleibt_unveraendert() {
    let t = Temp::new();
    let s = Szene::neu(64, 48, 1);
    let q = ebenen(&t, &s);
    let original = q[0].lesen().unwrap();
    let f = AtomicBool::new(false);
    assert_eq!(
        fusion_gewichtet::fusion(&q, &basis(false), &f).unwrap().rgb,
        original.rgb
    );
    let b = fusion_tiefenkarte::fusion(&q, &basis(false), &f).unwrap();
    assert_eq!(b.bild.rgb, original.rgb);
    assert!(b.tiefe.index.iter().all(|v| *v == 0.0));
}

#[test]
fn ausrichten_gilt_fuer_alle_methoden() {
    let t = Temp::new();
    let s = Szene::neu(160, 96, 4);
    // 2 px Verschiebung je Bild: mit Ausrichten wird der gemeinsame Rahmen beschnitten,
    // ohne Ausrichten bleiben die Quellmaße.
    let r = s.schreiben(&t.0, 2);
    let mut f = AtomicBool::new(false);
    for m in [Methode::Gewichtet, Methode::Tiefenkarte, Methode::Pyramide] {
        for ausrichten in [true, false] {
            let o = methoden_parameter::optionen(
                &basis(ausrichten),
                &MethodenParameter {
                    methode: m,
                    ..MethodenParameter::default()
                },
            )
            .unwrap();
            let ziel = t.0.join(format!("{m:?}-{ausrichten}"));
            let e = stapeln(&r, &o, &mut f, &ziel).unwrap();
            let (w, h, _) = lum_lesen(&e.bild);
            assert_eq!((w, h), (e.rahmen.breite, e.rahmen.hoehe));
            if ausrichten {
                assert!(w < 160, "{m:?}: Rahmen {w}×{h} nicht beschnitten");
                let tx = e
                    .geometrie
                    .registrierung
                    .transformationen
                    .iter()
                    .map(|t| t.tx.abs())
                    .fold(0.0, f64::max);
                assert!(tx > 3.0, "{m:?}: größte Verschiebung {tx}");
            } else {
                assert_eq!((w, h), (160, 96));
                assert!(e
                    .geometrie
                    .registrierung
                    .transformationen
                    .iter()
                    .all(|t| t.tx == 0.0 && t.ty == 0.0));
            }
            let side: serde_json::Value =
                serde_json::from_slice(&std::fs::read(ziel.join("stapel.json")).unwrap()).unwrap();
            assert_eq!(side["optionen"]["ausrichten"], ausrichten);
        }
    }
}

#[test]
fn optionen_ohne_ausrichten_feld_bleiben_lesbar_und_ausrichten_an() {
    let mut v = serde_json::to_value(Optionen::default()).unwrap();
    v.as_object_mut().unwrap().remove("ausrichten");
    v["parameter"]
        .as_object_mut()
        .unwrap()
        .remove("fenster_radius");
    v["parameter"].as_object_mut().unwrap().remove("glaettung");
    let o: Optionen = serde_json::from_value(v).unwrap();
    assert!(o.ausrichten);
    assert_eq!(o.parameter, fokus_stapler::Parameter::default());
}

#[test]
fn png_und_raw_endungen_werden_erkannt_und_png_gelesen() {
    let t = Temp::new();
    for e in [
        "cr3", "CR2", "nef", "arw", "orf", "rw2", "raf", "dng", "pef",
    ] {
        assert!(reihe::ist_roh(Path::new(&format!("x.{e}"))), "{e}");
    }
    for e in ["png", "PNG", "tif", "jpeg"] {
        let p = PathBuf::from(format!("x.{e}"));
        assert!(!reihe::ist_roh(&p));
        assert!(reihe::unterstuetzt(&p), "{e}");
    }
    assert!(!reihe::unterstuetzt(Path::new("x.gif")));
    let pfad = t.0.join("bild.png");
    image::RgbImage::from_fn(5, 3, |x, y| image::Rgb([(x * 40) as u8, (y * 80) as u8, 7]))
        .save(&pfad)
        .unwrap();
    let b = reihe::lesen(&pfad).unwrap();
    assert_eq!((b.breite, b.hoehe), (5, 3));
    assert!((b.rgb[5 + 2][0] - 80.0 / 255.0).abs() < 1e-6);
    // Ordner mit PNG-Quellen ist eine gültige Reihe.
    assert_eq!(reihe::dateien(&t.0).unwrap(), vec![pfad]);
}

#[test]
fn abbruch_bei_gewichtet_und_tiefenkarte_und_fortsetzen_nach_anderem_verfahren() {
    use fokus_stapler::{Fortschritt, Stufe};
    struct Stop(AtomicBool, Stufe);
    impl Fortschritt for Stop {
        fn stufe(&self, s: Stufe, _: u64, _: u64) {
            if s == self.1 {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        fn abgebrochen(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }
    let t = Temp::new();
    let s = Szene::neu(96, 64, 3);
    let r = s.schreiben(&t.0, 0);
    let mit = |m| {
        methoden_parameter::optionen(
            &basis(true),
            &MethodenParameter {
                methode: m,
                ..MethodenParameter::default()
            },
        )
        .unwrap()
    };
    // (abgebrochenes Verfahren, Abbruchstufe, fortsetzendes Verfahren)
    for (abbruch, stufe, fortsetzung) in [
        (
            Methode::Gewichtet,
            Stufe::FusionGewichtet,
            Methode::Gewichtet,
        ),
        (
            Methode::Tiefenkarte,
            Stufe::FusionTiefenkarte,
            Methode::Tiefenkarte,
        ),
        (
            Methode::Pyramide,
            Stufe::FusionPyramide,
            Methode::Tiefenkarte,
        ),
        (
            Methode::Tiefenkarte,
            Stufe::FusionTiefenkarte,
            Methode::Pyramide,
        ),
    ] {
        let ziel = t.0.join(format!("{abbruch:?}-{fortsetzung:?}"));
        let e = stapeln(
            &r,
            &mit(abbruch),
            &mut Stop(AtomicBool::new(false), stufe),
            &ziel,
        );
        assert!(matches!(e, Err(StaplerFehler::Abgebrochen)), "{abbruch:?}");
        for n in ["fertig", "stapel.tiff", "tiefe16.tiff"] {
            assert!(!ziel.join(n).exists(), "{n}");
        }
        assert!(ziel.join(".arbeit").is_dir());
        stapeln(&r, &mit(fortsetzung), &mut AtomicBool::new(false), &ziel).unwrap();
        assert!(ziel.join("fertig").is_file());
        assert_eq!(
            ziel.join("tiefe16.tiff").is_file(),
            fortsetzung == Methode::Tiefenkarte
        );
        assert!(
            !ziel.join(".arbeit").exists(),
            "{abbruch:?} → {fortsetzung:?}: Arbeitsordner nicht aufgeräumt"
        );
    }
}

// ---------------------------------------------------------------------------
// Schräge Ebene (siehe Modulkommentar).

const R_BREITE: usize = 512;
const R_HOEHE: usize = 128;
const R_BAENDER: usize = 3;

/// Schärfe je Band: Ergebnis, Einzelbilder, Wahrheit (falls bekannt).
struct Bandmessung {
    ergebnis: Vec<f64>,
    einzel: Vec<Vec<f64>>,
    wahr: Option<Vec<f64>>,
}

impl Bandmessung {
    fn neu(
        ergebnis: &[f32],
        quellen: &[Vec<f32>],
        wahr: Option<&[f32]>,
        breite: usize,
        baender: &[[usize; 4]],
    ) -> Self {
        let s = |l: &[f32]| -> Vec<f64> {
            baender
                .iter()
                .map(|b| fokusreihe::schaerfe_in(l, breite, *b))
                .collect()
        };
        Self {
            ergebnis: s(ergebnis),
            einzel: quellen.iter().map(|q| s(q)).collect(),
            wahr: wahr.map(s),
        }
    }
    /// Wörtliches Kriterium und Mindestanteil an der Wahrheit.
    fn pruefen(&self, anteil: f64) -> Result<(), String> {
        for (b, &e) in self.ergebnis.iter().enumerate() {
            for (k, q) in self.einzel.iter().enumerate() {
                if e <= q[b] {
                    return Err(format!(
                        "Band {b}: Ergebnis {e:.3e} ≤ Einzelbild {k} {:.3e}",
                        q[b]
                    ));
                }
            }
            if let Some(w) = &self.wahr {
                if e < anteil * w[b] {
                    return Err(format!(
                        "Band {b}: Ergebnis {e:.3e} < {anteil} · Wahrheit {:.3e}",
                        w[b]
                    ));
                }
            }
        }
        Ok(())
    }
    /// Ergebnis bezogen auf die Wahrheit, ohne Wahrheit auf das beste Einzelbild.
    fn anteile(&self) -> Vec<f64> {
        self.ergebnis
            .iter()
            .enumerate()
            .map(|(b, e)| {
                let bezug = match &self.wahr {
                    Some(w) => w[b],
                    None => self.einzel.iter().map(|q| q[b]).fold(0.0, f64::max),
                };
                (e / bezug * 1000.0).round() / 1000.0
            })
            .collect()
    }
}

fn wahrheit(r: &fokusreihe::Rampe) -> Vec<f32> {
    r.textur.iter().map(|v| v * fokusreihe::LUM).collect()
}

/// Mittlere absolute und mittlere vorzeichenbehaftete Abweichung einer Tiefenkarte
/// (nullbasierter Quellindex je Pixel) von `z(x)`, je Band.
fn rampen_tiefenfehler(index: &[f32], r: &fokusreihe::Rampe) -> Vec<(f64, f64)> {
    r.baender(R_BAENDER, RAND)
        .iter()
        .map(|&[x0, x1, y0, y1]| {
            let (mut betrag, mut summe) = (0.0, 0.0);
            for y in y0..y1 {
                for x in x0..x1 {
                    let e = f64::from(index[y * r.breite + x]) - r.z(x as f64);
                    betrag += e.abs();
                    summe += e;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as f64;
            (betrag / n, summe / n)
        })
        .collect()
}
fn rampen_tiefe_trifft(index: &[f32], r: &fokusreihe::Rampe) -> Result<(), String> {
    let f = rampen_tiefenfehler(index, r);
    if f.iter().any(|(b, s)| *b > 0.15 || s.abs() > 0.05) {
        return Err(format!("Tiefenfehler je Band (|e|, e): {f:?}"));
    }
    Ok(())
}

/// Lineare Mischung der beiden Nachbarquellen an der wahren Tiefe; `vertauscht`
/// setzt die Gewichte (t, 1 − t) statt (1 − t, t).
fn mischung(r: &fokusreihe::Rampe, q: &[Vec<f32>], vertauscht: bool) -> Vec<f32> {
    let n = q.len();
    (0..r.breite * r.hoehe)
        .map(|i| {
            let z = r.z((i % r.breite) as f64) as f32;
            let k0 = (z.floor() as usize).min(n - 1);
            let t = if k0 + 1 < n { z - k0 as f32 } else { 0.0 };
            let t = if vertauscht { 1.0 - t } else { t };
            (1.0 - t) * q[k0][i] + t * q[(k0 + 1).min(n - 1)][i]
        })
        .collect()
}

/// Rampe mit Methode `m` stapeln, mit Ausrichten aus und an prüfen.
fn rampe_pruefen(m: Methode, anteil: f64) {
    let t = Temp::new();
    let r = fokusreihe::Rampe::neu(R_BREITE, R_HOEHE, N);
    let quellen = r.quellen();
    let reihe = r.schreiben(&t.0);
    let baender = r.baender(R_BAENDER, RAND);
    for ausrichten in [false, true] {
        let o = methoden_parameter::optionen(
            &basis(ausrichten),
            &MethodenParameter {
                methode: m,
                ..MethodenParameter::default()
            },
        )
        .unwrap();
        let ziel = t.0.join(format!("{m:?}-{ausrichten}"));
        let e = stapeln(&reihe, &o, &mut AtomicBool::new(false), &ziel).unwrap();
        let (w, h, lum) = lum_lesen(&e.bild);
        let messung = if ausrichten {
            // Quellen mit denselben Transformationen und demselben Rahmen verzerren
            // wie die Pipeline; Tiefenkarteänder in Ausgabekoordinaten umrechnen.
            let rahmen = e.rahmen;
            assert!((w, h) != (R_BREITE, R_HOEHE), "Rahmen nicht beschnitten");
            let verzerrt: Vec<Vec<f32>> = quellen
                .iter()
                .zip(&e.geometrie.registrierung.transformationen)
                .map(|(q, tr)| {
                    let b = Bild {
                        breite: R_BREITE,
                        hoehe: R_HOEHE,
                        rgb: q
                            .iter()
                            .map(|l| {
                                let v = l / fokusreihe::LUM;
                                [v, 0.9 * v, 0.8 * v]
                            })
                            .collect(),
                    };
                    let v = fokus_stapler::geometrie::warp(&b, *tr, rahmen).unwrap();
                    v.rgb
                        .iter()
                        .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
                        .collect()
                })
                .collect();
            let dx = rahmen.ursprung[0] + (R_BREITE - 1) as f64 / 2.0;
            let dy = rahmen.ursprung[1] + (R_HOEHE - 1) as f64 / 2.0;
            let umrechnen = |v: usize, d: f64, grenze: usize| {
                ((v as f64 - d) * rahmen.massstab)
                    .round()
                    .clamp(1.0, (grenze - 2) as f64) as usize
            };
            let aus: Vec<[usize; 4]> = baender
                .iter()
                .map(|b| {
                    [
                        umrechnen(b[0], dx, w),
                        umrechnen(b[1], dx, w),
                        umrechnen(b[2], dy, h),
                        umrechnen(b[3], dy, h),
                    ]
                })
                .collect();
            Bandmessung::neu(&lum, &verzerrt, None, w, &aus)
        } else {
            assert_eq!((w, h), (R_BREITE, R_HOEHE));
            Bandmessung::neu(&lum, &quellen, Some(&wahrheit(&r)), w, &baender)
        };
        eprintln!(
            "{m:?} Rampe, ausrichten={ausrichten}: Anteil je Band {:?} (aus: an der Wahrheit, an: am besten verzerrten Einzelbild)",
            messung.anteile()
        );
        messung
            .pruefen(anteil)
            .unwrap_or_else(|f| panic!("{m:?} ausrichten={ausrichten}: {f}"));
        if m == Methode::Tiefenkarte && !ausrichten {
            let index = tiefe16_lesen(&ziel.join("tiefe16.tiff"), N);
            eprintln!(
                "B Rampe: Tiefenfehler je Band (|e|, e) {:?}",
                rampen_tiefenfehler(&index, &r)
            );
            rampen_tiefe_trifft(&index, &r).unwrap();
        }
    }
}

/// Liest tiefe16.tiff als nullbasierten Quellindex (Kodierung laut tiefe.json).
fn tiefe16_lesen(p: &Path, n: usize) -> Vec<f32> {
    let mut d = tiff::decoder::Decoder::new(std::fs::File::open(p).unwrap()).unwrap();
    let tiff::decoder::DecodingResult::U16(codes) = d.read_image().unwrap() else {
        panic!("tiefe16.tiff ist nicht 16 Bit");
    };
    codes
        .iter()
        .map(|c| (f32::from(*c) - 1.0) / 65534.0 * (n - 1) as f32)
        .collect()
}

#[test]
fn methode_gewichtet_ist_auf_der_rampe_in_jedem_band_schaerfer_als_jedes_einzelbild() {
    rampe_pruefen(Methode::Gewichtet, 0.85);
}
#[test]
fn methode_tiefenkarte_ist_auf_der_rampe_in_jedem_band_schaerfer_und_trifft_die_tiefe() {
    rampe_pruefen(Methode::Tiefenkarte, 0.8);
}
#[test]
fn methode_pyramide_ist_auf_der_rampe_in_jedem_band_schaerfer_als_jedes_einzelbild() {
    rampe_pruefen(Methode::Pyramide, 0.8);
}

#[test]
fn negativkontrollen_der_rampe() {
    let r = fokusreihe::Rampe::neu(R_BREITE, R_HOEHE, N);
    let q = r.quellen();
    let wahr = wahrheit(&r);
    let baender = r.baender(R_BAENDER, RAND);
    let messen = |l: &[f32]| Bandmessung::neu(l, &q, Some(&wahr), r.breite, &baender);
    // Die Wahrheit besteht; kein Einzelbild ist im ganzen Band scharf.
    messen(&wahr).pruefen(0.99).unwrap();
    let w = messen(&wahr);
    let bestes: Vec<f64> = (0..baender.len())
        .map(|b| w.einzel.iter().map(|e| e[b]).fold(0.0, f64::max) / w.ergebnis[b])
        .collect();
    eprintln!("bestes Einzelbild je Band, Anteil an der Wahrheit: {bestes:.3?}");
    // Nur Bild 0 und der ungewichtete Mittelwert scheitern am wörtlichen Kriterium.
    assert!(messen(&q[0]).pruefen(0.0).is_err());
    let mittel: Vec<f32> = (0..wahr.len())
        .map(|i| q.iter().map(|x| x[i]).sum::<f32>() / N as f32)
        .collect();
    assert!(messen(&mittel).pruefen(0.0).is_err());
    // Interpolation: korrekte Gewichte an der wahren Tiefe bestehen die Tiefenkarten-Schwelle,
    // vertauschte Gewichte (Fehler in fusion_tiefenkarte::kachel) scheitern.
    let richtig = messen(&mischung(&r, &q, false));
    let falsch = messen(&mischung(&r, &q, true));
    eprintln!(
        "Mischung richtig {:?}, vertauscht {:?}",
        richtig.anteile(),
        falsch.anteile()
    );
    richtig.pruefen(0.8).unwrap();
    assert!(falsch.pruefen(0.8).is_err());
    // Gewichtet mit 18 % Schärfeverlust gegenüber dem gemessenen Ergebnis (0,92) scheitert:
    // 0,82 · 0,92 ≈ 0,75 < 0,85. Nachgebildet durch Abschwächen der Wahrheit zum
    // Mittelwert hin, bis die Schärfe im Band unter 0,85 fällt.
    let abgeschwaecht: Vec<f32> = wahr
        .iter()
        .zip(&mittel)
        .map(|(w, m)| 0.86 * w + 0.14 * m)
        .collect();
    let a = messen(&abgeschwaecht);
    eprintln!("abgeschwächt {:?}", a.anteile());
    assert!(a.pruefen(0.85).is_err());
    // Tiefenkarte: wahre Karte trifft; ganzzahlig gerundete Karte (kein Subpixel),
    // Subpixel mit falschem Vorzeichen und eine konstante Karte treffen nicht.
    let karte = |f: &dyn Fn(f64) -> f64| -> Vec<f32> {
        (0..r.breite * r.hoehe)
            .map(|i| f(r.z((i % r.breite) as f64)) as f32)
            .collect()
    };
    rampen_tiefe_trifft(&karte(&|z| z), &r).unwrap();
    assert!(rampen_tiefe_trifft(&karte(&f64::round), &r).is_err());
    assert!(rampen_tiefe_trifft(&karte(&|z| 2.0 * z.round() - z), &r).is_err());
    assert!(rampen_tiefe_trifft(&karte(&|_| 3.5), &r).is_err());
}

#[test]
fn ohne_ausrichten_meldet_kein_unpassendes_profil() {
    use fokus_stapler::{profil::Profil, Fortschritt, Stufe};
    use std::sync::Mutex;
    struct Hinweise(Mutex<Vec<String>>);
    impl Fortschritt for Hinweise {
        fn stufe(&self, _: Stufe, _: u64, _: u64) {}
        fn abgebrochen(&self) -> bool {
            false
        }
        fn hinweis(&self, text: &str) {
            self.0.lock().unwrap().push(text.to_owned());
        }
    }
    let t = Temp::new();
    let s = Szene::neu(96, 64, 3);
    let mut r = s.schreiben(&t.0, 0);
    // Profil ohne Schrittangaben: passt nie, mit Ausrichten an kommt der ECC-Hinweis.
    r.profil = Some(Profil {
        version: 2,
        massstab_je_schritt: vec![],
        verschiebung_je_schritt: vec![],
        verzeichnung_je_schritt: vec![],
        bildmasse: None,
        startschritt: None,
        inkrement: None,
        zusatz: Default::default(),
    });
    for ausrichten in [true, false] {
        let mut h = Hinweise(Mutex::new(vec![]));
        stapeln(
            &r,
            &basis(ausrichten),
            &mut h,
            &t.0.join(format!("z-{ausrichten}")),
        )
        .unwrap();
        let h = h.0.into_inner().unwrap();
        let ecc = h.iter().any(|x| x.contains("ECC"));
        let aus = h.iter().any(|x| x.starts_with("Ausrichten aus"));
        assert_eq!((ecc, aus), (ausrichten, !ausrichten), "{h:?}");
    }
}
