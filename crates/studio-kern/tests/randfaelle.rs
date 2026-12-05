//! Randfälle Ende zu Ende über den Kern (Fehlersuche vor der Vorführung): zwei Quellen,
//! gemischte Bitbreiten und Formate, Graustufen, Alpha, sehr kleine Bilder, ungleiche
//! Größen und Ausrichtung, alle Bilder abgehakt. Erwartet wird je Fall entweder ein
//! fertiges Ergebnis oder eine verständliche Fehlermeldung, nie eine Panik und nie
//! liegengebliebene Ordner.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen berechnet.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use image::DynamicImage;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use studio_kern::{
    render::{verwaiste_ordner, Lauf},
    sitzung::{Ergebnis, Sitzung},
    KernFehler, Methode,
};

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "kern-randfaelle-{}-{}",
            std::process::id(),
            NAECHSTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p.canonicalize().unwrap())
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn textur(x: usize, y: usize) -> f32 {
    let (bx, by) = ((x / 2) as u32, (y / 2) as u32);
    let h = bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663);
    (h.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0
}

fn weich(feld: &[f32], b: usize, h: usize, r: usize) -> Vec<f32> {
    let mut aus = feld.to_vec();
    for _ in 0..2 {
        let quelle = aus.clone();
        for y in 0..h {
            for x in 0..b {
                let (x0, x1) = (x.saturating_sub(r), (x + r).min(b - 1));
                let (y0, y1) = (y.saturating_sub(r), (y + r).min(h - 1));
                let mut s = 0.0;
                for yy in y0..=y1 {
                    for xx in x0..=x1 {
                        s += quelle[yy * b + xx];
                    }
                }
                aus[y * b + x] = s / ((x1 - x0 + 1) * (y1 - y0 + 1)) as f32;
            }
        }
    }
    aus
}

/// Helligkeit 0…1 von Bild `k` aus `n` einer Fokusreihe: Spaltenstreifen `k` scharf.
fn werte(k: usize, n: usize, breite: usize, hoehe: usize) -> Vec<f32> {
    let roh: Vec<f32> = (0..breite * hoehe)
        .map(|i| textur(i % breite, i / breite))
        .collect();
    let unscharf = weich(&roh, breite, hoehe, 3);
    (0..breite * hoehe)
        .map(|i| {
            let streifen = (i % breite) * n / breite;
            let wert = if streifen == k { roh[i] } else { unscharf[i] };
            0.12 + 0.75 * wert
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Art {
    Rgb8,
    Rgb16,
    Grau8,
    Grau16,
    Rgba8,
}

fn bild(art: Art, v: &[f32], b: usize, h: usize) -> DynamicImage {
    let (bw, bh) = (b as u32, h as u32);
    let at = |x: u32, y: u32| v[y as usize * b + x as usize];
    match art {
        Art::Rgb8 => DynamicImage::ImageRgb8(image::RgbImage::from_fn(bw, bh, |x, y| {
            let g = (at(x, y) * 255.0).round() as u8;
            image::Rgb([g, (f32::from(g) * 0.9) as u8, (f32::from(g) * 0.8) as u8])
        })),
        Art::Rgb16 => DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(bw, bh, |x, y| {
            let g = (at(x, y) * 65535.0).round() as u16;
            image::Rgb([g, (f32::from(g) * 0.9) as u16, (f32::from(g) * 0.8) as u16])
        })),
        Art::Grau8 => DynamicImage::ImageLuma8(image::GrayImage::from_fn(bw, bh, |x, y| {
            image::Luma([(at(x, y) * 255.0).round() as u8])
        })),
        Art::Grau16 => DynamicImage::ImageLuma16(image::ImageBuffer::from_fn(bw, bh, |x, y| {
            image::Luma([(at(x, y) * 65535.0).round() as u16])
        })),
        Art::Rgba8 => DynamicImage::ImageRgba8(image::RgbaImage::from_fn(bw, bh, |x, y| {
            let g = (at(x, y) * 255.0).round() as u8;
            // Alpha nicht konstant: Die Engine darf es ignorieren, aber nicht daran scheitern.
            image::Rgba([g, g, g, if (x + y) % 7 == 0 { 0 } else { 255 }])
        })),
    }
}

/// Schreibt je Eintrag (Art, Endung, Breite, Höhe) Bild k einer Reihe der Länge n.
fn reihe(ordner: &Path, liste: &[(Art, &str, usize, usize)]) -> Vec<PathBuf> {
    let n = liste.len();
    liste
        .iter()
        .enumerate()
        .map(|(k, &(art, endung, b, h))| {
            let p = ordner.join(format!("fokus-{:02}.{endung}", k + 1));
            let img = bild(art, &werte(k, n, b, h), b, h);
            if endung == "jpg" {
                DynamicImage::ImageRgb8(img.to_rgb8()).save(&p).unwrap();
            } else {
                img.save(&p).unwrap();
            }
            p
        })
        .collect()
}

fn abwarten(lauf: &mut Lauf) -> Result<Ergebnis, KernFehler> {
    let start = Instant::now();
    loop {
        if let Some(e) = lauf.ergebnis() {
            return e;
        }
        assert!(start.elapsed() < Duration::from_secs(300), "Rendern hängt");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Rendert die Sitzung des Ordners mit Methode `m`; prüft, dass ein Fehlschlag keinen
/// Ergebnisordner hinterlässt und ein Erfolg ein lesbares, endliches Bild liefert.
fn rendern(ordner: &Path, m: Methode) -> Result<Ergebnis, KernFehler> {
    rendern_mit(ordner, m, true)
}

fn rendern_mit(ordner: &Path, m: Methode, ausrichten: bool) -> Result<Ergebnis, KernFehler> {
    let mut s = Sitzung::oeffnen(ordner).unwrap();
    s.einstellungen.ausrichten = ausrichten;
    s.einstellungen.regler.methode = m;
    s.einstellungen.regler.radius = 4;
    s.einstellungen.regler.glaettung = 2;
    let ergebnis = Lauf::starten(&s).and_then(|mut l| abwarten(&mut l));
    match &ergebnis {
        Ok(e) => {
            let b = image::open(&e.bild).unwrap().into_rgb16();
            assert!(b.width() > 0 && b.height() > 0);
            assert!(e.vorschau.is_file(), "{m:?}: Vorschau fehlt");
        }
        Err(f) => {
            assert!(
                verwaiste_ordner(&s).is_empty(),
                "{m:?}: Ordner nach Fehler liegen geblieben: {f}"
            );
            let text = f.to_string();
            assert!(
                !text.is_empty() && !text.contains("unerwartet beendet"),
                "{m:?}: Renderthread abgestürzt: {text}"
            );
        }
    }
    ergebnis
}

const ALLE: [Methode; 3] = [Methode::Gewichtet, Methode::Tiefenkarte, Methode::Pyramide];

#[test]
fn zwei_quellen_rendern_mit_allen_methoden() {
    for m in ALLE {
        let t = Temp::neu();
        reihe(&t.0, &[(Art::Rgb8, "tif", 160, 120); 2]);
        rendern(&t.0, m).unwrap_or_else(|f| panic!("{m:?}: {f}"));
    }
}

#[test]
fn jpeg_8_bit_neben_tiff_16_bit() {
    for m in ALLE {
        let t = Temp::neu();
        reihe(
            &t.0,
            &[
                (Art::Rgb8, "jpg", 160, 120),
                (Art::Rgb16, "tif", 160, 120),
                (Art::Rgb8, "jpg", 160, 120),
                (Art::Rgb16, "tif", 160, 120),
            ],
        );
        rendern(&t.0, m).unwrap_or_else(|f| panic!("{m:?}: {f}"));
    }
}

#[test]
fn graustufen_tiff_8_und_16_bit() {
    for art in [Art::Grau8, Art::Grau16] {
        for m in ALLE {
            let t = Temp::neu();
            reihe(&t.0, &[(art, "tif", 160, 120); 3]);
            rendern(&t.0, m).unwrap_or_else(|f| panic!("{art:?} {m:?}: {f}"));
        }
    }
}

#[test]
fn png_mit_alpha() {
    for m in ALLE {
        let t = Temp::neu();
        reihe(&t.0, &[(Art::Rgba8, "png", 160, 120); 3]);
        rendern(&t.0, m).unwrap_or_else(|f| panic!("{m:?}: {f}"));
    }
}

#[test]
fn sehr_kleine_bilder_ohne_panik() {
    for (b, h) in [(64, 48), (32, 24), (17, 13), (8, 8), (3, 2), (1, 1)] {
        for m in ALLE {
            let t = Temp::neu();
            reihe(&t.0, &[(Art::Rgb8, "png", b, h); 3]);
            // Ergebnis oder verständlicher Fehler; geprüft in `rendern`.
            for ausrichten in [true, false] {
                match rendern_mit(&t.0, m, ausrichten) {
                    Ok(_) => eprintln!("{b} × {h} {m:?} ausrichten={ausrichten}: fertig"),
                    Err(f) => eprintln!("{b} × {h} {m:?} ausrichten={ausrichten}: {f}"),
                }
            }
        }
    }
}

#[test]
fn hoch_und_quer_gemischt_scheitert_verstaendlich() {
    for m in ALLE {
        let t = Temp::neu();
        reihe(
            &t.0,
            &[
                (Art::Rgb8, "png", 160, 120),
                (Art::Rgb8, "png", 120, 160),
                (Art::Rgb8, "png", 160, 120),
            ],
        );
        // Die Meldung nennt die abweichende Datei und beide Maße (vorher nur
        // „Unterschiedliche Bildmaße“, ohne zu sagen, welche Aufnahme).
        let f = rendern(&t.0, m).expect_err("Hoch neben Quer muss scheitern");
        let text = f.to_string();
        eprintln!("{m:?}: {text}");
        assert!(
            text.contains("fokus-02.png")
                && text.contains("120 × 160")
                && text.contains("160 × 120"),
            "{m:?}: {text}"
        );
    }
}

#[test]
fn unterschiedliche_groessen_scheitern_verstaendlich() {
    for m in ALLE {
        let t = Temp::neu();
        reihe(
            &t.0,
            &[
                (Art::Rgb8, "png", 160, 120),
                (Art::Rgb8, "png", 200, 150),
                (Art::Rgb8, "png", 160, 120),
            ],
        );
        let f = rendern(&t.0, m).expect_err("Ungleiche Größen müssen scheitern");
        let text = f.to_string();
        eprintln!("{m:?}: {text}");
        assert!(
            text.contains("fokus-02.png") && text.contains("200 × 150"),
            "{m:?}: {text}"
        );
    }
}

#[test]
fn gleichfoermige_bilder_ergeben_keine_nan() {
    for m in ALLE {
        let t = Temp::neu();
        for k in 0..3 {
            image::RgbImage::from_pixel(96, 64, image::Rgb([90, 90, 90]))
                .save(t.0.join(format!("flach-{k}.png")))
                .unwrap();
        }
        let e = rendern(&t.0, m).unwrap_or_else(|f| panic!("{m:?}: {f}"));
        let b = image::open(&e.bild).unwrap().into_rgb16();
        let erster = b.get_pixel(0, 0).0;
        let mittel: f64 =
            b.pixels().map(|p| f64::from(p.0[1])).sum::<f64>() / f64::from(b.width() * b.height());
        eprintln!("{m:?}: erster {erster:?}, Mittel grün {mittel}");
        assert!(mittel > 1000.0, "{m:?}: Ergebnis schwarz ({mittel})");
    }
}

#[test]
fn schwarze_bilder_ergeben_keine_panik() {
    for m in ALLE {
        let t = Temp::neu();
        for k in 0..3 {
            image::RgbImage::from_pixel(96, 64, image::Rgb([0, 0, 0]))
                .save(t.0.join(format!("schwarz-{k}.png")))
                .unwrap();
        }
        match rendern(&t.0, m) {
            Ok(_) => eprintln!("{m:?}: fertig"),
            Err(f) => eprintln!("{m:?}: {f}"),
        }
    }
}

#[test]
fn alle_abgehakt_scheitert_ohne_spuren() {
    let t = Temp::neu();
    reihe(&t.0, &[(Art::Rgb8, "png", 64, 48); 3]);
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    for q in &mut s.quellen {
        q.aktiv = false;
    }
    assert!(Lauf::starten(&s).is_err());
    s.quellen[0].aktiv = true;
    assert!(Lauf::starten(&s).is_err());
    assert_eq!(verwaiste_ordner(&s), Vec::<PathBuf>::new());
}

/// Voller Datenträger, nachgestellt mit einer Dateigrößengrenze (`ulimit -f`, SIGXFSZ
/// ignoriert, dann scheitern zu große Schreibvorgänge mit EFBIG wie bei vollem
/// Datenträger mit ENOSPC). Nur auf Abruf:
///
/// ```text
/// cargo test -p studio-kern --test randfaelle --no-run
/// bash -c "trap '' XFSZ; ulimit -f 200; FOKUS_DATEIGRENZE=1 <testbinär> \
///     voller_datentraeger --ignored --nocapture"
/// ```
#[test]
#[ignore = "braucht eine Dateigrößengrenze: FOKUS_DATEIGRENZE=1 unter ulimit -f"]
fn voller_datentraeger_meldet_verstaendlich_und_raeumt_auf() {
    assert!(
        std::env::var_os("FOKUS_DATEIGRENZE").is_some(),
        "FOKUS_DATEIGRENZE nicht gesetzt"
    );
    for m in ALLE {
        let t = Temp::neu();
        let quellen = reihe(&t.0, &[(Art::Rgb8, "jpg", 320, 240); 3]);
        let vorher: Vec<Vec<u8>> = quellen.iter().map(|p| fs::read(p).unwrap()).collect();
        let f = rendern(&t.0, m).expect_err("Schreiben über der Grenze muss scheitern");
        eprintln!("{m:?}: {f}");
        assert!(f.to_string().contains("Was tun"), "{m:?}: {f}");
        // Quellen unverändert, kein Ergebnisordner, keine temporären Dateien.
        for (p, v) in quellen.iter().zip(&vorher) {
            assert_eq!(&fs::read(p).unwrap(), v, "{} verändert", p.display());
        }
        let s = Sitzung::oeffnen(&t.0).unwrap();
        assert_eq!(verwaiste_ordner(&s), Vec::<PathBuf>::new());
        let reste: Vec<_> = walk(&s.arbeitsordner)
            .into_iter()
            .filter(|p| p.to_string_lossy().contains(".tmp"))
            .collect();
        assert!(reste.is_empty(), "{m:?}: temporäre Reste {reste:?}");
    }
}

fn walk(p: &Path) -> Vec<PathBuf> {
    let mut aus = Vec::new();
    if let Ok(e) = fs::read_dir(p) {
        for e in e.flatten() {
            let q = e.path();
            if q.is_dir() {
                aus.extend(walk(&q));
            }
            aus.push(q);
        }
    }
    aus
}

#[test]
fn engine_mit_einer_quelle_ohne_panik() {
    use fokus_stapler::{
        methoden_parameter::{self, MethodenParameter},
        Optionen, Reihe,
    };
    use std::sync::atomic::AtomicBool;
    for (m, methode) in [
        (Methode::Gewichtet, methoden_parameter::Methode::Gewichtet),
        (
            Methode::Tiefenkarte,
            methoden_parameter::Methode::Tiefenkarte,
        ),
        (Methode::Pyramide, methoden_parameter::Methode::Pyramide),
    ] {
        for ausrichten in [true, false] {
            let temp = Temp::neu();
            let quellen = reihe(&temp.0, &[(Art::Rgb8, "png", 96, 64)]);
            let ziel = temp.0.join("ziel");
            fs::create_dir_all(&ziel).unwrap();
            let basis = Optionen {
                ausrichten,
                ..Optionen::default()
            };
            let optionen = methoden_parameter::optionen(
                &basis,
                &MethodenParameter {
                    methode,
                    radius: 4,
                    glaettung: 2,
                },
            )
            .unwrap();
            let reihe = Reihe {
                bilder: quellen,
                startschritt: None,
                inkrement: None,
                profil: None,
            };
            let mut abbruch = AtomicBool::new(false);
            match fokus_stapler::stapeln(&reihe, &optionen, &mut abbruch, &ziel) {
                Ok(e) => eprintln!("{m:?} ausrichten={ausrichten}: fertig {}", e.bild.display()),
                Err(e) => eprintln!("{m:?} ausrichten={ausrichten}: {e}"),
            }
        }
    }
}

#[test]
fn zwei_laeufe_gleichzeitig_auf_derselben_sitzung() {
    let t = Temp::neu();
    let quellen = reihe(&t.0, &[(Art::Rgb8, "png", 160, 120); 3]);
    let vorher: Vec<Vec<u8>> = quellen.iter().map(|p| fs::read(p).unwrap()).collect();
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    s.einstellungen.regler.radius = 4;
    s.einstellungen.regler.glaettung = 2;
    let mut eins = Lauf::starten(&s).unwrap();
    let mut zwei = Lauf::starten(&s).unwrap();
    assert_ne!(eins.nummer(), zwei.nummer());
    // Ein dritter Lauf wird mitten drin abgebrochen und darf die beiden nicht stören.
    let drei = Lauf::starten(&s).unwrap();
    drei.abbrechen();
    drop(drei);
    let a = abwarten(&mut eins).unwrap();
    let b = abwarten(&mut zwei).unwrap();
    assert_ne!(a.ordner, b.ordner);
    assert!(a.bild.is_file() && b.bild.is_file());
    for (p, v) in quellen.iter().zip(&vorher) {
        assert_eq!(&fs::read(p).unwrap(), v, "{} verändert", p.display());
    }
}
