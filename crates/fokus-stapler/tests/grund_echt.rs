//! Grund (glatter Hintergrund) der Verfahren Gewichtet und Tiefenkarte an echten Reihen, nur auf
//! Abruf, weil die Reihen nicht im Repo liegen:
//!
//! ```text
//! FOKUS_GRUND_ECHT=<reihe>[:<reihe>…] cargo test --release -p fokus-stapler \
//!     --test grund_echt -- --ignored --nocapture
//! ```
//!
//! Je Reihe (Ordner mit Rohbildern, **Kopie**, nie die Originale) läuft `stapeln` mit
//! Gewichtet 16/10 bis zur Fusion und bricht dort ab; die ausgerichteten Vollbilder
//! (`.arbeit/a-*.f32`) bleiben liegen. Darauf rechnen Gewichtet 16/10 und Tiefenkarte 8/4 wie in
//! `stapeln`. Gemessen wird wie mit der Werkbank des Prüfstands: sechs Flecken von
//! 150 × 150 px (vier Ecken und oben Mitte als glatter Grund, links Mitte nur
//! angezeigt), Luminanz im Tonwert der Ausgabe, Ergebnis gegen das Mittel der
//! ausgerichteten Quellen. Kriterium: Kein Fleck des glatten Grunds liegt mehr als 3 %
//! unter dem Quellmittel. Zwischendaten liegen unter `TMPDIR` (je Reihe bis etwa
//! 2 · Bildzahl · Breite · Höhe · 12 Byte) und werden danach gelöscht. Vorausgesetzt ist ein Lauf mit
//! Maßstab 1 (ausgerichteter Rahmen höchstens so groß wie das entwickelte Bild).
#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Testcode (CONTRIBUTING.md erlaubt unwrap in Tests).

use fokus_stapler::{
    ausgabe::tonwert,
    fusion_gewichtet, fusion_tiefenkarte,
    methoden_parameter::{self, Methode, MethodenParameter},
    pyramide::Ebene,
    stapeln, Bild, Fortschritt, Optionen, Reihe, StaplerFehler, Stufe,
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// Bricht ab, sobald die Fusion beginnt; die ausgerichteten Vollbilder liegen dann vor.
struct BisZurFusion(AtomicBool);
impl Fortschritt for BisZurFusion {
    fn stufe(&self, stufe: Stufe, _: u64, _: u64) {
        if matches!(stufe, Stufe::FusionGewichtet | Stufe::FusionTiefenkarte) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    fn abgebrochen(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn optionen(methode: Methode, radius: u32, glaettung: u32) -> Optionen {
    methoden_parameter::optionen(
        &Optionen::default(),
        &MethodenParameter {
            methode,
            radius,
            glaettung,
        },
    )
    .unwrap()
}

/// Rahmen (Breite, Höhe) aus der Pixelzahl eines ausgerichteten Vollbilds. Der
/// Rahmen ist nach dem Beschnitt der Ausrichtung etwas kleiner als das entwickelte Bild
/// (bei Reihe 3: 6256 × 4172) und steht nirgends im Arbeitsordner; gesucht wird die
/// größte Breite bis zur entwickelten, die die Pixelzahl teilt und das Seitenverhältnis
/// auf 1 % trifft.
fn rahmen(pixel: usize, entwickelt: (usize, usize)) -> (usize, usize) {
    let (ew, eh) = entwickelt;
    (ew * 9 / 10..=ew)
        .rev()
        .filter(|w| pixel.is_multiple_of(*w))
        .map(|w| (w, pixel / w))
        .find(|(w, h)| *h <= eh && (w * eh).abs_diff(h * ew) * 100 <= ew * eh)
        .unwrap_or_else(|| panic!("kein Rahmen zu {pixel} Pixeln bei {ew} × {eh}"))
}

/// Ausgerichtete Vollbilder aus dem Arbeitsordner eines abgebrochenen Laufs.
fn ausgerichtet(arbeit: &Path) -> Vec<Ebene> {
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(arbeit.join("original-0000.json")).unwrap()).unwrap();
    let entwickelt = (
        meta["breite"].as_u64().unwrap() as usize,
        meta["hoehe"].as_u64().unwrap() as usize,
    );
    let erste = std::fs::metadata(arbeit.join("a-0000.f32")).unwrap().len() as usize;
    assert!(erste.is_multiple_of(12), "beschädigtes Vollbild");
    let (breite, hoehe) = rahmen(erste / 12, entwickelt);
    let mut quellen = Vec::new();
    loop {
        let pfad = arbeit.join(format!("a-{:04}.f32", quellen.len()));
        let Ok(m) = std::fs::metadata(&pfad) else {
            break;
        };
        assert_eq!(m.len() as usize, erste, "{}: andere Größe", pfad.display());
        quellen.push(Ebene {
            pfad,
            breite,
            hoehe,
        });
    }
    assert!(quellen.len() >= 2, "keine ausgerichteten Vollbilder");
    quellen
}

fn luma(p: [f32; 3], o: &Optionen) -> f64 {
    let t = tonwert(p, &o.ausgabe);
    (0.2126 * f64::from(t[0]) + 0.7152 * f64::from(t[1]) + 0.0722 * f64::from(t[2])) / 65535.0
}

const KANTE: usize = 150;

fn fleckmittel(b: &Bild, o: &Optionen) -> f64 {
    b.rgb.iter().map(|p| luma(*p, o)).sum::<f64>() / b.rgb.len() as f64
}

fn ausschnitt(b: &Bild, x0: usize, y0: usize) -> Bild {
    Bild {
        breite: KANTE,
        hoehe: KANTE,
        rgb: (y0..y0 + KANTE)
            .flat_map(|y| b.rgb[y * b.breite + x0..y * b.breite + x0 + KANTE].to_vec())
            .collect(),
    }
}

#[test]
#[ignore = "braucht echte Reihen: FOKUS_GRUND_ECHT=<ordner>[:<ordner>…]"]
fn gewichtet_und_tiefenkarte_geben_den_echten_grund_am_quellmittel_wieder() {
    let Some(liste) = std::env::var_os("FOKUS_GRUND_ECHT") else {
        panic!("FOKUS_GRUND_ECHT nicht gesetzt");
    };
    let mut verstoesse = Vec::new();
    for (nr, ordner) in std::env::split_paths(&liste).enumerate() {
        let name = ordner.file_name().map_or_else(
            || format!("reihe-{nr}"),
            |n| n.to_string_lossy().into_owned(),
        );
        let ziel = Temp(
            std::env::temp_dir().join(format!("stapler-grund-echt-{}-{nr}", std::process::id())),
        );
        std::fs::create_dir_all(&ziel.0).unwrap();
        let oa = optionen(Methode::Gewichtet, 16, 10);
        let reihe = Reihe::lesen(&ordner).unwrap();
        let mut f = BisZurFusion(AtomicBool::new(false));
        match stapeln(&reihe, &oa, &mut f, &ziel.0) {
            Err(StaplerFehler::Abgebrochen) => {}
            Err(e) => panic!("{name}: Abbruch an der Fusion erwartet, Fehler: {e}"),
            Ok(_) => panic!("{name}: Abbruch an der Fusion erwartet, Lauf fertig"),
        }
        let quellen = ausgerichtet(&ziel.0.join(".arbeit"));
        let (w, h) = (quellen[0].breite, quellen[0].hoehe);
        let flecken = [
            ("oben-links", 50, 50, true),
            ("oben-mitte", w / 2 - KANTE / 2, 50, true),
            ("oben-rechts", w - 50 - KANTE, 50, true),
            ("links-mitte", 50, h / 2 - KANTE / 2, false),
            ("unten-links", 50, h - 50 - KANTE, true),
            ("unten-rechts", w - 50 - KANTE, h - 50 - KANTE, true),
        ];
        let quellmittel: Vec<f64> = flecken
            .iter()
            .map(|(_, x, y, _)| {
                quellen
                    .iter()
                    .map(|q| fleckmittel(&q.fenster(*x, *y, KANTE, KANTE).unwrap(), &oa))
                    .sum::<f64>()
                    / quellen.len() as f64
            })
            .collect();
        let ob = optionen(Methode::Tiefenkarte, 8, 4);
        let kein_abbruch = AtomicBool::new(false);
        let laeufe = [
            (
                "A 16/10",
                fusion_gewichtet::fusion(&quellen, &oa, &kein_abbruch).unwrap(),
            ),
            (
                "B 8/4",
                fusion_tiefenkarte::fusion(&quellen, &ob, &kein_abbruch)
                    .unwrap()
                    .bild,
            ),
        ];
        for (lauf, bild) in &laeufe {
            eprintln!("### {name} {lauf} ({} Quellen, {w} × {h})", quellen.len());
            for ((fleck, x, y, glatt), mittel) in flecken.iter().zip(&quellmittel) {
                let ergebnis = fleckmittel(&ausschnitt(bild, *x, *y), &oa);
                let abw = ergebnis / mittel - 1.0;
                eprintln!(
                    "  {fleck:<13} Ergebnis {ergebnis:.4}  Quellmittel {mittel:.4}  {:+.2} %{}",
                    100.0 * abw,
                    if *glatt {
                        ""
                    } else {
                        "  (motivnah, nur angezeigt)"
                    }
                );
                if *glatt && abw < -0.03 {
                    verstoesse.push(format!("{name} {lauf} {fleck} {:+.2} %", 100.0 * abw));
                }
            }
        }
    }
    assert!(
        verstoesse.is_empty(),
        "glatter Grund mehr als 3 % unter dem Quellmittel: {verstoesse:?}"
    );
}
