#![allow(clippy::unwrap_used, clippy::expect_used)]
// Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
//! Regressionstests zu Befunden an echten Reihen mit der Methode Pyramide. Alle Daten
//! synthetisch.
//!
//! - Befund 1: Eine Aufnahme, deren Ausrichtung verworfen wurde, wurde bisher mit der
//!   Identität (also um die volle Fokusatmung falsch) gestapelt. Die Fusion wählte sie
//!   dort, wo sie am schärfsten war, und erzeugte schwarze Flecken mit Farbsäumen. Jetzt
//!   zählt der einzelne Messschritt, und die Fusion bleibt über dem Quellminimum.
//! - Befund 2: Das Ziel der Hintergrundkorrektur war das Minimum aller Quellen je Pixel,
//!   im Rauschen systematisch dunkler als jede einzelne Quelle; dazu hielt es
//!   Vignettierungs- und Belichtungsunterschiede der Quellen für Lichthöfe.
//! - Befund 4: Der Rahmen folgte dem kleinsten Abbildungsmaßstab statt der vollen
//!   Auflösung der am stärksten vergrößerten Aufnahme.
//! - Befund 3: `--radius`/`--glaettung` der Engine-Kommandozeile wirkten für Pyramide nicht.
use fokus_stapler::{
    fusion_pyramide, geometrie, pyramide, schreiben, stapeln, Ausgabe, Bild, Exif, Fortschritt,
    Optionen, Reihe, Stufe, Tonwert,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "methode-pyramide-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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
fn hinweise() -> Hinweise {
    Hinweise(Mutex::new(Vec::new()))
}

fn optionen() -> Optionen {
    Optionen {
        speicher_mb: 512,
        threads: 2,
        eingabe_linear: true,
        ausgabe: Ausgabe {
            tonwert: Tonwert::Linear16,
            belichtung_ev: 0.0,
        },
        ..Optionen::default()
    }
}

/// Stetige Szene in Bildkoordinaten: grobe Struktur (für die Ausrichtung) plus feines
/// Detail, dessen Stärke `fein` die Schärfe der Aufnahme an dieser Stelle darstellt.
fn szene(x: f64, y: f64, fein: f64) -> f64 {
    let grob = 0.30
        + 0.10 * (0.11 * x).sin() * (0.09 * y).cos()
        + 0.06 * (0.043 * x + 0.061 * y).sin()
        + 0.05 * (-((x - 40.0).powi(2) + (y - 30.0).powi(2)) / 120.0).exp();
    grob + fein * 0.08 * (1.3 * x).sin() * (1.1 * y).cos()
}

/// Aufnahme `w × h` der Szene, um die Bildmitte mit `massstab` abgebildet (größer als 1
/// = vergrößert). `fein(x)` gibt die Detailstärke je Spalte (Fokuslage).
fn aufnahme(w: usize, h: usize, massstab: f64, fein: &dyn Fn(f64) -> f64) -> Bild {
    let (cx, cy) = ((w - 1) as f64 / 2.0, (h - 1) as f64 / 2.0);
    Bild {
        breite: w,
        hoehe: h,
        rgb: (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f64, (i / w) as f64);
                let (sx, sy) = ((x - cx) / massstab + cx, (y - cy) / massstab + cy);
                let v = szene(sx, sy, fein(sx)) as f32;
                [v, 0.9 * v, 0.8 * v]
            })
            .collect(),
    }
}

fn reihe_schreiben(ordner: &Path, bilder: &[Bild]) -> Reihe {
    std::fs::create_dir_all(ordner).unwrap();
    let pfade = bilder
        .iter()
        .enumerate()
        .map(|(k, b)| {
            let p = ordner.join(format!("quelle-{k:03}.tiff"));
            schreiben(
                &p,
                b,
                &Exif::default(),
                &Ausgabe {
                    tonwert: Tonwert::Linear16,
                    belichtung_ev: 0.0,
                },
            )
            .unwrap();
            p
        })
        .collect();
    Reihe {
        bilder: pfade,
        startschritt: None,
        inkrement: None,
        profil: None,
    }
}

fn pixel_lesen(p: &Path) -> (u32, u32, Vec<u16>) {
    let b = image::open(p).unwrap().into_rgb16();
    (b.width(), b.height(), b.into_raw())
}

/// Drei Fokuslagen (links, Mitte, rechts scharf) einer 128 × 96-Szene.
fn fokusreihe() -> Vec<Bild> {
    (0..3)
        .map(|k| {
            aufnahme(128, 96, 1.0, &move |x| {
                if (x as usize * 3 / 128).min(2) == k {
                    1.0
                } else {
                    0.15
                }
            })
        })
        .collect()
}

/// Befund 1 und 4. Fokusatmung wie bei Reihe 3: je Bild 4 % kleinerer
/// Maßstab, das neunte liegt mit −32 % über der 30-%-Grenze der Ausrichtung ohne Profil.
/// Die Messung ist verlässlich (gleiche Szene); die Aufnahme wird mit ihr ausgerichtet
/// und gestapelt (hochskaliert), nicht mit der Identität (früher: schwarze Flecken)
/// und nicht verworfen (früher: ihre Schärfeebene fehlte). Negativkontrolle: Mit
/// beiden früheren Ständen scheitert der Test.
#[test]
fn fokusatmung_ueber_der_grenze_wird_ausgerichtet_gestapelt() {
    let t = Temp::new();
    let n = 9;
    let alle: Vec<Bild> = (0..n)
        .map(|k| {
            aufnahme(128, 96, 1.0 - 0.04 * k as f64, &move |x| {
                if (x.max(0.0) as usize * n / 128).min(n - 1) == k {
                    1.0
                } else {
                    0.15
                }
            })
        })
        .collect();
    let r = reihe_schreiben(&t.0.join("q"), &alle);
    let mut h = hinweise();
    let e = stapeln(&r, &optionen(), &mut h, &t.0.join("e")).unwrap();
    let h = h.0.into_inner().unwrap();
    let reg = &e.geometrie.registrierung;
    assert!(e.kritisch, "Lage über der Grenze bleibt kritisch: {reg:?}");
    assert!(reg.verworfen.is_empty(), "{reg:?}");
    let letzte = reg.transformationen[n - 1];
    assert!(
        (letzte.massstab() - 0.68).abs() < 0.01,
        "gemessene Ausrichtung angewendet: {letzte:?}"
    );
    assert!(reg.wanderung[n - 2].angewendet);
    assert!(
        h.iter()
            .any(|x| x.starts_with("Aufnahme 9 (quelle-008.tiff)")
                && x.contains("Lage über der Grenze")
                && x.contains("gemessene Ausrichtung verwendet")),
        "{h:?}"
    );
    assert!(!h.iter().any(|x| x.contains("nicht gestapelt")), "{h:?}");
}

/// Befund 1, unsichere Messung: Ein unbrauchbares Bild (reines Rauschen) mitten in einer
/// Reihe mit 3 % Fokusatmung je Bild. Es liegt wie seine Vorgängerin; die Aufnahme danach
/// wird gegen die letzte verlässlich liegende gemessen, die Kette bricht nicht ab.
/// Negativkontrolle: Mit einem früheren Stand bekommt das Rauschbild die Identität (um 9 % falsch),
/// und die folgenden Aufnahmen erben den unsicheren Schritt.
#[test]
fn unbrauchbares_bild_liegt_wie_seine_nachbarin() {
    let t = Temp::new();
    let n = 7;
    let mut bilder: Vec<Bild> = (0..n)
        .map(|k| {
            aufnahme(128, 96, 1.0 - 0.03 * k as f64, &move |x| {
                if (x.max(0.0) as usize * n / 128).min(n - 1) == k {
                    1.0
                } else {
                    0.15
                }
            })
        })
        .collect();
    bilder[3].rgb = (0..128 * 96)
        .map(|i: usize| {
            let mut z = (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            z ^= z >> 29;
            let v = 0.2 + 0.2 * ((z >> 40) as f32 / (1u64 << 24) as f32);
            [v, v, v]
        })
        .collect();
    let r = reihe_schreiben(&t.0.join("q"), &bilder);
    let mut h = hinweise();
    let e = stapeln(&r, &optionen(), &mut h, &t.0.join("e")).unwrap();
    let h = h.0.into_inner().unwrap();
    let tr = &e.geometrie.registrierung.transformationen;
    let m: Vec<f64> = tr.iter().map(|t| t.massstab()).collect();
    assert!(
        (m[3] - m[2]).abs() < 1e-12,
        "Rauschbild wie Aufnahme 3: {m:?}"
    );
    for k in [4, 5, 6] {
        assert!(
            (m[k] - (1.0 - 0.03 * k as f64)).abs() < 0.005,
            "Aufnahme {}: {m:?}",
            k + 1
        );
    }
    assert!(e.geometrie.registrierung.verworfen.is_empty());
    assert!(
        h.iter()
            .any(|x| x.starts_with("Aufnahme 4 (quelle-003.tiff)") && x.contains("wie die vorige")),
        "{h:?}"
    );
    assert!(
        h.iter().any(
            |x| x.starts_with("Aufnahme 5 (quelle-004.tiff)") && x.contains("gegen Aufnahme 3")
        ),
        "{h:?}"
    );
}

/// Befund 1, Fusion: Kein Ergebnispixel ist dunkler als alle Quellen an dieser Stelle,
/// auch wenn eine Quelle falsch liegt (hier um 9 px verschoben). Ohne Untergrenze
/// mischte die Laplace-Rekonstruktion Tiefenkarteänder bis unter null (schwarze Flecken mit
/// Farbsäumen). Negativkontrolle: Mit einem früheren Stand liegen Werte unter dem Quellminimum.
#[test]
fn fusion_bleibt_ueber_dem_quellminimum() {
    let (w, h) = (160usize, 120usize);
    // Harte farbige Kanten, damit die Rekonstruktion überschwingen kann.
    let szene = |x: f64, y: f64, scharf: bool| -> [f32; 3] {
        let feld = ((x / 7.0).floor() as i64 + (y / 9.0).floor() as i64).rem_euclid(2) as f64;
        let fein = if scharf { 1.0 } else { 0.2 };
        let v = 0.05 + 0.6 * feld * fein + 0.3 * (1.0 - fein) * 0.5;
        [v as f32, (0.7 * v) as f32, (0.2 + 0.5 * v) as f32]
    };
    let quellen: Vec<Bild> = (0..3)
        .map(|k| Bild {
            breite: w,
            hoehe: h,
            rgb: (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f64, (i / w) as f64);
                    let versatz = if k == 2 { 9.0 } else { 0.0 };
                    let scharf = (x as usize * 3 / w).min(2) == k;
                    szene(x + versatz, y, scharf)
                })
                .collect(),
        })
        .collect();
    let t = Temp::new();
    let pyramiden: Vec<_> = quellen
        .iter()
        .enumerate()
        .map(|(i, b)| pyramide::speichern(b.clone(), &t.0, i).unwrap())
        .collect();
    let o = Optionen {
        threads: 2,
        speicher_mb: 64,
        kachel_kante: 32,
        ..Optionen::default()
    };
    let aus = fusion_pyramide::fusion(&pyramiden, &o, &std::sync::atomic::AtomicBool::new(false))
        .unwrap();
    let mut darunter = 0;
    let mut tiefste = 0.0_f32;
    for (i, p) in aus.rgb.iter().enumerate() {
        for c in 0..3 {
            let boden = quellen
                .iter()
                .map(|q| q.rgb[i][c])
                .fold(f32::INFINITY, f32::min);
            // Die Untergrenze kommt aus den rekonstruierten Pyramiden: Rundung bis 1e-6.
            if p[c] < boden - 1e-6 {
                darunter += 1;
                tiefste = tiefste.min(p[c] - boden);
            }
        }
    }
    assert_eq!(darunter, 0, "unter dem Quellminimum, bis {tiefste}");
}

/// Befund 2. Negativkontrolle: Mit einem früheren Stand liegt der Grund um rund 1,6 σ unter dem
/// Mittel der Quellen (Minimum von 12 verrauschten Werten) und scheitert.
#[test]
fn hintergrund_bleibt_so_hell_wie_die_quellen() {
    let (w, h, n) = (160usize, 120usize, 12usize);
    let grund = 0.02_f32;
    let sigma = 0.002_f32;
    // Unabhängiges, gleichverteiltes Rauschen je Quelle (Varianz wie Gauß mit σ).
    let rauschen = |k: usize, i: usize| {
        let mut z = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((k as u64 + 1) * 0xD1B5);
        z ^= z >> 31;
        z = z.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 29;
        ((z >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0) * sigma * 3f32.sqrt()
    };
    // Helles Motiv in der Mitte, scharf in Quelle 0, in den übrigen zunehmend unscharf
    // (Kastenmittel), damit Motiv, Lichthof und dunkler Grund vorkommen.
    let motiv = |x: usize, y: usize| (60..100).contains(&x) && (40..80).contains(&y);
    let quellen: Vec<Bild> = (0..n)
        .map(|k| {
            let r = k as isize * 2;
            Bild {
                breite: w,
                hoehe: h,
                rgb: (0..w * h)
                    .map(|i| {
                        let (x, y) = ((i % w) as isize, (i / w) as isize);
                        let mut s = 0.0;
                        let mut z = 0.0;
                        for dy in -r..=r {
                            for dx in -r..=r {
                                let (xx, yy) = (x + dx, y + dy);
                                if xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h {
                                    s += if motiv(xx as usize, yy as usize) {
                                        0.6
                                    } else {
                                        grund
                                    };
                                    z += 1.0;
                                }
                            }
                        }
                        let v = s / z + rauschen(k, i);
                        [v, v, v]
                    })
                    .collect(),
            }
        })
        .collect();
    let t = Temp::new();
    let pyramiden: Vec<_> = quellen
        .iter()
        .enumerate()
        .map(|(i, b)| pyramide::speichern(b.clone(), &t.0, i).unwrap())
        .collect();
    let o = Optionen {
        threads: 2,
        speicher_mb: 64,
        kachel_kante: 32,
        ..Optionen::default()
    };
    let aus = fusion_pyramide::fusion(&pyramiden, &o, &std::sync::atomic::AtomicBool::new(false))
        .unwrap();
    // Grund weit weg vom Motiv (über 30 px Abstand, auch über die stärkste Unschärfe).
    let grundpixel: Vec<usize> = (0..w * h)
        .filter(|&i| {
            let (x, y) = (i % w, i / w);
            !(28..132).contains(&x) || !(8..112).contains(&y)
        })
        .collect();
    let mittel = |b: &Bild| {
        grundpixel.iter().map(|&i| b.rgb[i][1] as f64).sum::<f64>() / grundpixel.len() as f64
    };
    let q: Vec<f64> = quellen.iter().map(mittel).collect();
    let q_mittel = q.iter().sum::<f64>() / n as f64;
    let ergebnis = mittel(&aus);
    println!(
        "Grund: Ergebnis {ergebnis:.5}, Quellen {:.5}…{:.5} (Mittel {q_mittel:.5}), σ {sigma}",
        q.iter().copied().fold(f64::INFINITY, f64::min),
        q.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    );
    // Toleranz 0,25 σ: Das weiche Minimum gewichtet die im Tiefpass dunkleren Quellen
    // etwas stärker und behält eine kleine Restverzerrung nach unten (siehe
    // `DunklerGrund`). Das alte Pixelminimum lag bei 12 Quellen etwa 1,6 σ darunter.
    assert!(
        (ergebnis - q_mittel).abs() <= 0.25 * sigma as f64,
        "Grund {ergebnis} gegen Quellmittel {q_mittel}"
    );
}

/// Befund 2, Vignettierung und Belichtung: Die Quellen sind verschieden hell (±7,5 %
/// Belichtung, dazu ein Randabfall bis 30 %, am stärksten in den ersten Aufnahmen, wie
/// bei Reihe 3). Im Grund weit weg vom Motiv soll der Stapel dem Mittel der
/// Quellen entsprechen, nicht der dunkelsten. Streifen 2100 × 64, damit die
/// Pyramide die Gitterstufe des Grundfelds erreicht. Negativkontrolle: Mit einem früheren Stand liegt
/// der Grund mehrere σ unter dem Quellmittel.
#[test]
fn hintergrund_folgt_nicht_der_vignettierung() {
    let (w, h, n) = (2100usize, 64usize, 8usize);
    let sigma = 0.002_f32;
    let rauschen = |k: usize, i: usize| {
        let mut z = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((k as u64 + 7) * 0xD1B5);
        z ^= z >> 31;
        z = z.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 29;
        ((z >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0) * sigma * 3f32.sqrt()
    };
    let cx = (w - 1) as f64 / 2.0;
    let gewinn = |k: usize, x: usize| {
        let anteil = k as f64 / (n - 1) as f64;
        let r = (x as f64 - cx) / cx;
        (1.0 + 0.15 * (anteil - 0.5)) * (1.0 - 0.3 * (1.0 - anteil) * r * r)
    };
    // Helles Motiv in der Mitte, in Quelle k mit Kastenradius 3k unscharf.
    let motiv = |x: usize| (1000..1100).contains(&x);
    let quellen: Vec<Bild> = (0..n)
        .map(|k| {
            let r = 3 * k as isize;
            let zeile: Vec<f64> = (0..w as isize)
                .map(|x| {
                    let (mut s, mut z) = (0.0, 0.0);
                    for dx in -r..=r {
                        let xx = x + dx;
                        if xx >= 0 && (xx as usize) < w {
                            s += if motiv(xx as usize) { 0.6 } else { 0.1 };
                            z += 1.0;
                        }
                    }
                    s / z * gewinn(k, x as usize)
                })
                .collect();
            Bild {
                breite: w,
                hoehe: h,
                rgb: (0..w * h)
                    .map(|i| {
                        let v = zeile[i % w] as f32 + rauschen(k, i);
                        [v, v, v]
                    })
                    .collect(),
            }
        })
        .collect();
    let t = Temp::new();
    let pyramiden: Vec<_> = quellen
        .iter()
        .enumerate()
        .map(|(i, b)| pyramide::speichern(b.clone(), &t.0, i).unwrap())
        .collect();
    let o = Optionen {
        threads: 2,
        speicher_mb: 256,
        ..Optionen::default()
    };
    let aus = fusion_pyramide::fusion(&pyramiden, &o, &std::sync::atomic::AtomicBool::new(false))
        .unwrap();
    // Grund weit weg vom Motiv und vom Bildrand, in Abschnitten von 100 px.
    let mut schlechteste = 0.0_f64;
    for start in (100..850).step_by(100).chain((1250..2000).step_by(100)) {
        let pixel: Vec<usize> = (0..w * h)
            .filter(|&i| (start..start + 100).contains(&(i % w)))
            .collect();
        let mittel =
            |b: &Bild| pixel.iter().map(|&i| b.rgb[i][1] as f64).sum::<f64>() / pixel.len() as f64;
        let q: Vec<f64> = quellen.iter().map(mittel).collect();
        let q_mittel = q.iter().sum::<f64>() / n as f64;
        let abweichung = (mittel(&aus) - q_mittel) / sigma as f64;
        println!(
            "x {start}: Ergebnis − Quellmittel = {abweichung:+.2} σ (Quellen {:.4}…{:.4})",
            q.iter().copied().fold(f64::INFINITY, f64::min),
            q.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        );
        if abweichung.abs() > schlechteste.abs() {
            schlechteste = abweichung;
        }
    }
    // Toleranz 1 σ des Einzelpixels: Die Quellen streuen hier um bis zu 18 σ, die
    // dunkelste liegt bis zu 9 σ unter dem Mittel. Das Grundfeld löst den Randabfall nur
    // in Zellen von 256 px auf; der Restfehler (Krümmung zwischen den Zellen, Glättung
    // der Gaußstufe) liegt unter 1 σ.
    assert!(
        schlechteste.abs() <= 1.0,
        "Grund weicht {schlechteste:+.2} σ vom Quellmittel ab"
    );
}

/// Befund 4, Speicher: Seit dem vollen Rahmen hat Reihe 3 einen Rahmen von 6256 × 4172 Pixel.
/// Die Reserve der Fusion (vorher pauschal 204 + N Byte je Pixel) lehnte damit schon
/// 40 Aufnahmen im Standardbudget ab, obwohl gemessen 3,4 GiB reichen. `plan` läuft vor
/// dem ersten Lesen; mit nicht vorhandenen Ebenendateien ist danach ein Dateifehler das
/// erwartete Ergebnis, kein Speicherfehler. Negativkontrolle: Mit einem früheren Stand kommt
/// `StaplerFehler::Speicher`.
#[test]
fn speicherplan_reicht_fuer_volle_aufloesung() {
    let t = Temp::new();
    let pyramide = |k: usize, (mut w, mut h): (usize, usize)| {
        let mut e = Vec::new();
        loop {
            e.push(pyramide::Ebene {
                pfad: t.0.join(format!("fehlt-{k}-{}.f32", e.len())),
                breite: w,
                hoehe: h,
            });
            if w.max(h) <= 8 {
                break e;
            }
            (w, h) = (w.div_ceil(2), h.div_ceil(2));
        }
    };
    for (masse, n) in [((6256, 4172), 40), ((6256, 4172), 100), ((8192, 5464), 20)] {
        let quellen: Vec<_> = (0..n).map(|k| pyramide(k, masse)).collect();
        // Festes Budget statt des aus dem freien Speicher abgeleiteten: Der Test prüft
        // den Plan, nicht den Rechner, auf dem er läuft (CI-Runner mit 16 GB hat ~4 GiB).
        let o = Optionen {
            threads: 16,
            speicher_mb: 8 * 1024,
            ..Optionen::default()
        };
        let fehler =
            fusion_pyramide::fusion(&quellen, &o, &std::sync::atomic::AtomicBool::new(false))
                .err()
                .unwrap();
        assert!(
            !matches!(fehler, fokus_stapler::StaplerFehler::Speicher(_)),
            "{masse:?}, {n} Aufnahmen: {fehler}"
        );
    }
}

/// Befund 4, Geometrie: Der Rahmen hat den Maßstab der am stärksten vergrößerten
/// Aufnahme; beschnitten wird nur, wo nicht alle Aufnahmen Inhalt haben.
#[test]
fn rahmen_folgt_der_staerkst_vergroesserten_aufnahme() {
    use geometrie::{rahmen, warp, Aehnlichkeit};
    let skaliert = |s: f64| Aehnlichkeit {
        a: s,
        b: 0.0,
        tx: 0.0,
        ty: 0.0,
    };
    // Fokusatmung: die übrigen Aufnahmen zeigen mehr Bildfeld (Maßstab < 1).
    let r = rahmen([160, 120], &[skaliert(1.0), skaliert(0.9), skaliert(0.8)]).unwrap();
    assert_eq!(r.massstab, 1.0);
    // Volle Größe bis auf die Filterreserve von 3 px je Rand.
    assert!(r.breite >= 160 - 7 && r.hoehe >= 120 - 7, "{r:?}");
    // Ist eine andere Aufnahme stärker vergrößert, bestimmt sie Maßstab und Beschnitt.
    let r = rahmen([160, 120], &[skaliert(1.0), skaliert(1.1)]).unwrap();
    assert!((r.massstab - 1.1).abs() < 1e-12, "{r:?}");
    assert!(r.breite >= 160 - 8 && r.breite <= 160, "{r:?}");
    // Hochskalieren ist erlaubt und trifft eine glatte Funktion genau.
    let b = aufnahme(160, 120, 1.0, &|_| 0.0);
    let t = skaliert(0.8);
    let r = rahmen([160, 120], &[skaliert(1.0), t]).unwrap();
    let v = warp(&b, t, r).unwrap();
    let (cx, cy) = (79.5, 59.5);
    let mut fehler = 0.0_f64;
    for y in 10..r.hoehe - 10 {
        for x in 10..r.breite - 10 {
            let (u, w) = (
                r.ursprung[0] + x as f64 / r.massstab,
                r.ursprung[1] + y as f64 / r.massstab,
            );
            let soll = szene(0.8 * u + cx, 0.8 * w + cy, 0.0);
            fehler = fehler.max((v.rgb[y * r.breite + x][0] as f64 - soll).abs());
        }
    }
    assert!(fehler < 2e-3, "Hochskalierfehler {fehler}");
}

/// Befund 4, Pipeline: Eine Reihe mit 20 % Fokusatmung wird in voller Auflösung des
/// Referenzbildes gestapelt. Negativkontrolle: Mit einem früheren Stand ist der Rahmen 0,8-fach.
#[test]
fn fokusatmung_ergibt_volle_aufloesung() {
    let t = Temp::new();
    let bilder: Vec<Bild> = (0..3)
        .map(|k| {
            let s = 1.0 - 0.1 * k as f64;
            aufnahme(128, 96, s, &move |x| {
                if (x as usize * 3 / 128).min(2) == k {
                    1.0
                } else {
                    0.15
                }
            })
        })
        .collect();
    let r = reihe_schreiben(&t.0.join("q"), &bilder);
    let e = stapeln(&r, &optionen(), &mut hinweise(), &t.0.join("e")).unwrap();
    assert!(!e.kritisch);
    assert!((e.rahmen.massstab - 1.0).abs() < 0.01, "{:?}", e.rahmen);
    assert!(
        e.rahmen.breite >= 128 - 8 && e.rahmen.hoehe >= 96 - 8,
        "{:?}",
        e.rahmen
    );
    let (w, h, _) = pixel_lesen(&e.bild);
    assert_eq!((w as usize, h as usize), (e.rahmen.breite, e.rahmen.hoehe));
}

/// `--radius`/`--glaettung` gehen auch für die Pyramide über `methoden_parameter::optionen`.
/// Negativkontrolle: Ohne die Abbildung blieben `tiefe_radius` 15 und `alpha` 0,75.
#[test]
fn kommandozeile_bildet_radius_und_glaettung_fuer_die_pyramide_ab() {
    let t = Temp::new();
    let r = reihe_schreiben(&t.0.join("q"), &fokusreihe());
    let ordner = r.bilder[0].parent().unwrap().to_owned();
    let lauf = |ziel: &str, extra: &[&str]| {
        let z = t.0.join(ziel);
        let mut args = vec![
            "stapeln".to_owned(),
            ordner.to_string_lossy().into_owned(),
            "--ziel".to_owned(),
            z.to_string_lossy().into_owned(),
            "--eingabe-linear".to_owned(),
            "--speicher-mb".to_owned(),
            "512".to_owned(),
            "--threads".to_owned(),
            "2".to_owned(),
        ];
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
            .args(&args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(z.join("stapel.json")).unwrap()).unwrap();
        json["optionen"].clone()
    };
    let p = lauf(
        "p",
        &[
            "--verfahren",
            "pyramide",
            "--radius",
            "16",
            "--glaettung",
            "10",
        ],
    );
    let erwartet = fokus_stapler::methoden_parameter::optionen(
        &Optionen::default(),
        &fokus_stapler::methoden_parameter::MethodenParameter {
            methode: fokus_stapler::methoden_parameter::Methode::Pyramide,
            radius: 16,
            glaettung: 10,
        },
    )
    .unwrap();
    assert_eq!(p["verfahren"], "pyramide");
    assert_eq!(
        p["parameter"]["tiefe_radius"],
        erwartet.parameter.tiefe_radius
    );
    let alpha = p["parameter"]["alpha"].as_f64().unwrap();
    assert!((alpha - erwartet.parameter.alpha).abs() < 1e-12, "{alpha}");
    assert_ne!(erwartet.parameter.tiefe_radius, 15);
    // Das angeforderte Verfahren bleibt (pyramide,tiefe baut auf der Pyramide auf, Regler wirken genauso).
    let pt = lauf("pt", &["--verfahren", "pyramide,tiefe", "--radius", "16"]);
    assert_eq!(pt["verfahren"], "pyramide,tiefe");
    assert_eq!(
        pt["parameter"]["tiefe_radius"],
        erwartet.parameter.tiefe_radius
    );
    assert_eq!(pt["parameter"]["alpha"], 0.75);
    // Gewichtet: direkte Abbildung.
    let a = lauf(
        "a",
        &[
            "--verfahren",
            "gewichtet",
            "--radius",
            "12",
            "--glaettung",
            "0",
        ],
    );
    assert_eq!(a["parameter"]["fenster_radius"], 12);
    assert_eq!(a["parameter"]["glaettung"], 0);
    // Ohne Regler unverändert die Standardparameter; --alpha gilt vor der Glättung.
    let s = lauf("s", &["--verfahren", "pyramide"]);
    assert_eq!(
        s["parameter"],
        serde_json::to_value(fokus_stapler::Parameter::default()).unwrap()
    );
    let x = lauf(
        "x",
        &[
            "--verfahren",
            "pyramide",
            "--glaettung",
            "10",
            "--alpha",
            "0.6",
        ],
    );
    assert_eq!(x["parameter"]["alpha"], 0.6);
    // Ungültige Regler scheitern wie in der App.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
        .args([
            "stapeln",
            ordner.to_str().unwrap(),
            "--ziel",
            t.0.join("f").to_str().unwrap(),
            "--verfahren",
            "pyramide",
            "--radius",
            "0",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!t.0.join("f").join("stapel.tiff").exists());
}

/// Aufnahme wie [`aufnahme`], zusätzlich um `winkel_grad` um die Bildmitte gedreht.
fn aufnahme_gedreht(
    w: usize,
    h: usize,
    massstab: f64,
    winkel_grad: f64,
    fein: &dyn Fn(f64) -> f64,
) -> Bild {
    let (cx, cy) = ((w - 1) as f64 / 2.0, (h - 1) as f64 / 2.0);
    let (sin, cos) = winkel_grad.to_radians().sin_cos();
    Bild {
        breite: w,
        hoehe: h,
        rgb: (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f64 - cx, (i / w) as f64 - cy);
                let (rx, ry) = (cos * x + sin * y, -sin * x + cos * y);
                let (sx, sy) = (rx / massstab + cx, ry / massstab + cy);
                let v = szene(sx, sy, fein(sx)) as f32;
                [v, 0.9 * v, 0.8 * v]
            })
            .collect(),
    }
}

/// Mit einer nicht gestapelten Aufnahme (verlässlich gemessener Sprung) beschreibt der
/// Tiefenbefund in `stapel.json` dieselbe Reihe wie `tiefe.json` und `stapel-tiefe.json`:
/// Indexspanne und Randkontakt beziehen sich auf alle Aufnahmen, nicht nur auf die
/// gestapelten. Negativkontrolle: Vorher entstand der Befund in `stapel.json` vor der
/// Umrechnung auf die ganze Reihe.
#[test]
fn tiefenbefund_im_sidecar_zaehlt_die_ganze_reihe() {
    let t = Temp::new();
    let n = 6;
    let fein = move |k: usize| {
        move |x: f64| {
            if (x.max(0.0) as usize * n / 128).min(n - 1) == k {
                1.0
            } else {
                0.15
            }
        }
    };
    let bilder: Vec<Bild> = (0..n)
        .map(|k| {
            let winkel = if k == 4 { 9.0 } else { 0.0 };
            aufnahme_gedreht(128, 96, 1.0 - 0.01 * k as f64, winkel, &fein(k))
        })
        .collect();
    let r = reihe_schreiben(&t.0.join("q"), &bilder);
    let mut o = optionen();
    o.verfahren = fokus_stapler::Verfahren::PyramideTiefe;
    let ziel = t.0.join("e");
    let e = stapeln(&r, &o, &mut hinweise(), &ziel).unwrap();
    assert_eq!(
        e.geometrie.registrierung.verworfen,
        vec![4],
        "{:?}",
        e.geometrie.registrierung
    );
    let lesen = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(ziel.join(name)).unwrap()).unwrap()
    };
    let p = lesen("stapel-pyramide.json");
    let tj = lesen("stapel-tiefe.json");
    assert_eq!(p["befund"]["tiefe"], tj["befund"]["tiefe"]);
}
