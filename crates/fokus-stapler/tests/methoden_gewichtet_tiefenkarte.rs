//! Regressionstests für die an echten Reihen gefundenen Verbesserungen der Methoden
//! Gewichtet und Tiefenkarte.
//!
//! Jeder Test baut eine kleine synthetische Reihe, die den an echten Reihen gesehenen
//! Fehler nachstellt, und prüft das Kriterium zusätzlich an einer Negativkontrolle:
//! dem Verfahren vor der Verbesserung, im Test nachgebaut (Rohkarte bzw. Boxfilter,
//! Kontrast hoch 4 ohne Pyramide). Die Kontrolle muss am Kriterium scheitern, sonst
//! prüft es nichts.
//!
//! - **Loch:** texturloser, verrauschter Grund neben einer Textur in Tiefe 2. Tiefenkarte muss
//!   den Grund mit der Tiefe der Umgebung füllen (dort ≥ 95 % der Pixel ±0,5 Bild).
//!   Kontrolle: die Rohkarte (schärfste Quelle je Pixel) trifft im Rauschen zufällig.
//! - **Sprung:** zwei Texturen in Tiefe 1 und 6. Die Karte darf keine Zwischentiefen
//!   (1,5 bis 5,5) erzeugen. Kontrolle: zuverlässigkeitsgewichteter Boxfilter der
//!   Rohkarte (die alte Tiefenkarte) erzeugt sie in einem Saum um den Sprung.
//! - **Schleier:** heller texturierter Streifen auf dunklem, leicht verrauschtem Grund;
//!   in den unscharfen Bildern strahlt der Streifen in den Grund. Die Aufhellung des
//!   Grunds in einem Ring 6–30 px neben dem Streifen muss betragsmäßig unter 20 % der
//!   Aufhellung des ungewichteten Mittels bleiben (auch kein dunkler Hof). Kontrolle: das alte Verfahren Gewichtet (Kontrast hoch 4, Boxfilter,
//!   je Pixel normiert).
//! - **Kachelung:** Gewichtet (mit Pyramidenrand) und Tiefenkarte (mit globalen Kartenschritten) hängen
//!   nicht von der Kachelgröße ab, auch wenn die Fenster das Bild nicht überdecken.
//! - **Fortschritt:** Tiefenkarte rechnet zwei Kacheldurchgänge; der gemeldete Fortschritt steigt
//!   bis zum Ende, ohne zurückzuspringen.
#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Testcode (CONTRIBUTING.md erlaubt unwrap in Tests).
mod fokusreihe;

use fokus_stapler::{
    fusion_gewichtet, fusion_tiefenkarte, pyramide::Ebene, Ausgabe, Bild, Optionen, Tonwert,
};
use fokusreihe::gauss;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "stapler-methoden-ab-{}-{}",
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

fn basis() -> Optionen {
    Optionen {
        speicher_mb: 512,
        threads: 2,
        eingabe_linear: true,
        ausrichten: false,
        ausgabe: Ausgabe {
            tonwert: Tonwert::Linear16,
            belichtung_ev: 0.0,
        },
        ..Optionen::default()
    }
}

/// Deterministisches Rauschen in [−1, 1).
fn rauschen(x: usize, y: usize, k: usize) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (k as u64 + 1).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
}

/// Grauwert-Quellen (Luminanz = Wert) als Ebenen ablegen.
fn ablegen(t: &Temp, w: usize, h: usize, quellen: &[Vec<f32>]) -> Vec<Ebene> {
    quellen
        .iter()
        .enumerate()
        .map(|(k, q)| {
            Ebene::schreiben(
                &t.0.join(format!("q-{k}.f32")),
                &Bild {
                    breite: w,
                    hoehe: h,
                    rgb: q.iter().map(|v| [*v; 3]).collect(),
                },
            )
            .unwrap()
        })
        .collect()
}

fn lum(b: &Bild) -> Vec<f32> {
    b.rgb
        .iter()
        .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
        .collect()
}

/// Schärfemaß wie die Engine: Boxmittel (Halbbreite r) des quadrierten Laplace.
fn schaerfe(l: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let lap: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let v = |xx: usize, yy: usize| l[yy * w + xx];
            let d = 4.0 * v(x, y)
                - v(x.saturating_sub(1), y)
                - v((x + 1).min(w - 1), y)
                - v(x, y.saturating_sub(1))
                - v(x, (y + 1).min(h - 1));
            d * d
        })
        .collect();
    boxmittel(&lap, w, h, r)
}

fn boxmittel(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut aus = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            let (mut s, mut n) = (0.0_f64, 0.0);
            for yy in y.saturating_sub(r)..(y + r + 1).min(h) {
                for xx in x.saturating_sub(r)..(x + r + 1).min(w) {
                    s += v[yy * w + xx] as f64;
                    n += 1.0;
                }
            }
            aus[y * w + x] = (s / n) as f32;
        }
    }
    aus
}

/// Rohkarte (Index der schärfsten Quelle) und Zuverlässigkeit beste − schwächste.
fn rohkarte(quellen: &[Vec<f32>], w: usize, h: usize, r: usize) -> (Vec<f32>, Vec<f32>) {
    let s: Vec<Vec<f32>> = quellen.iter().map(|q| schaerfe(q, w, h, r)).collect();
    (0..w * h)
        .map(|i| {
            let (mut best, mut min) = (0, f32::INFINITY);
            for k in 0..s.len() {
                if s[k][i] > s[best][i] {
                    best = k;
                }
                min = min.min(s[k][i]);
            }
            (best as f32, s[best][i] - min)
        })
        .unzip()
}

/// Alte Tiefenkarte: zuverlässigkeitsgewichteter Boxfilter der Rohkarte.
fn alte_karte(roh: &[f32], zuv: &[f32], w: usize, h: usize, g: usize) -> Vec<f32> {
    let p: Vec<f32> = roh.iter().zip(zuv).map(|(d, c)| d * c).collect();
    let z = boxmittel(&p, w, h, g);
    let n = boxmittel(zuv, w, h, g);
    (0..w * h)
        .map(|i| if n[i] > 1e-30 { z[i] / n[i] } else { roh[i] })
        .collect()
}

const N: usize = 8;

/// Linke Hälfte Textur in Tiefe 2, rechte Hälfte flacher Grund mit unabhängigem
/// Rauschen je Bild (wie dunkler Grund an echten Reihen).
fn loch_reihe(w: usize, h: usize) -> Vec<Vec<f32>> {
    let textur: Vec<f32> = (0..w * h)
        .map(|i| 0.35 + 0.15 * rauschen(i % w, i / w, 99))
        .collect();
    (0..N)
        .map(|k| {
            let unscharf = gauss(&textur, w, h, 0.8 * k.abs_diff(2) as f32);
            (0..w * h)
                .map(|i| {
                    if i % w < w / 3 {
                        unscharf[i]
                    } else {
                        0.05 + 0.002 * rauschen(i % w, i / w, k)
                    }
                })
                .collect()
        })
        .collect()
}

fn loch_trifft(index: &[f32], w: usize, h: usize) -> Result<f64, String> {
    let (mut gut, mut alle) = (0, 0);
    for y in 0..h {
        for x in w / 3 + 12..w {
            alle += 1;
            if (index[y * w + x] - 2.0).abs() <= 0.5 {
                gut += 1;
            }
        }
    }
    let anteil = gut as f64 / alle as f64;
    if anteil >= 0.95 {
        Ok(anteil)
    } else {
        Err(format!("nur {:.1} % des Grunds in Tiefe 2", 100.0 * anteil))
    }
}

#[test]
fn b_fuellt_texturlosen_grund_mit_der_tiefe_der_umgebung() {
    let (w, h) = (240, 96);
    let quellen = loch_reihe(w, h);
    let t = Temp::new();
    let q = ablegen(&t, w, h, &quellen);
    let e = fusion_tiefenkarte::fusion(&q, &basis(), &AtomicBool::new(false)).unwrap();
    let anteil = loch_trifft(&e.tiefe.index, w, h).unwrap();
    eprintln!("B: {:.1} % des Grunds in Tiefe 2", 100.0 * anteil);
    // Negativkontrolle: Rohkarte und alte Tiefenkarte treffen im Rauschen zufällig.
    let (roh, zuv) = rohkarte(&quellen, w, h, 8);
    assert!(loch_trifft(&roh, w, h).is_err());
    let fehler = loch_trifft(&alte_karte(&roh, &zuv, w, h, 4), w, h).unwrap_err();
    eprintln!("altes B: {fehler}");
}

/// Zwei Texturen: links Tiefe 1, rechts Tiefe 6.
fn sprung_reihe(w: usize, h: usize) -> Vec<Vec<f32>> {
    let textur: Vec<f32> = (0..w * h)
        .map(|i| 0.35 + 0.15 * rauschen(i % w, i / w, 77))
        .collect();
    (0..N)
        .map(|k| {
            let links = gauss(&textur, w, h, 0.8 * k.abs_diff(1) as f32);
            let rechts = gauss(&textur, w, h, 0.8 * k.abs_diff(6) as f32);
            (0..w * h)
                .map(|i| if i % w < w / 2 { links[i] } else { rechts[i] })
                .collect()
        })
        .collect()
}

fn ohne_zwischentiefen(index: &[f32]) -> Result<(), String> {
    let zwischen = index.iter().filter(|d| **d > 1.5 && **d < 5.5).count();
    if zwischen == 0 {
        Ok(())
    } else {
        Err(format!("{zwischen} Pixel mit Zwischentiefe"))
    }
}

#[test]
fn b_erzeugt_am_tiefensprung_keine_zwischentiefen() {
    let (w, h) = (160, 64);
    let quellen = sprung_reihe(w, h);
    let t = Temp::new();
    let q = ablegen(&t, w, h, &quellen);
    let e = fusion_tiefenkarte::fusion(&q, &basis(), &AtomicBool::new(false)).unwrap();
    ohne_zwischentiefen(&e.tiefe.index).unwrap();
    // Abseits des Sprungs trifft die Karte (Kriterium ist nicht leer erfüllbar).
    for y in 0..h {
        for (x, wahr) in [(20, 1.0), (w - 20, 6.0)] {
            let d = e.tiefe.index[y * w + x];
            assert!((d - wahr).abs() <= 0.5, "x {x} y {y}: {d}");
        }
    }
    // Negativkontrolle: alte Tiefenkarte (Boxfilter) erzeugt einen Saum aus Zwischentiefen.
    let (roh, zuv) = rohkarte(&quellen, w, h, 8);
    let fehler = ohne_zwischentiefen(&alte_karte(&roh, &zuv, w, h, 4)).unwrap_err();
    eprintln!("altes B: {fehler}");
}

/// Heller texturierter Streifen (Zeilen 56–72) in Tiefe 1 auf dunklem Grund;
/// Unschärfe σ = 2,5 px je Bild Abstand.
fn schleier_reihe(w: usize, h: usize) -> (Vec<Vec<f32>>, Vec<bool>) {
    let streifen: Vec<bool> = (0..w * h).map(|i| (56..72).contains(&(i / w))).collect();
    let szene: Vec<f32> = (0..w * h)
        .map(|i| {
            if streifen[i] {
                0.5 + 0.1 * rauschen(i % w, i / w, 55)
            } else {
                0.02
            }
        })
        .collect();
    let quellen = (0..N)
        .map(|k| {
            let u = gauss(&szene, w, h, 2.5 * k.abs_diff(1) as f32);
            u.iter()
                .enumerate()
                .map(|(i, v)| v + 0.002 * rauschen(i % w, i / w, k))
                .collect()
        })
        .collect();
    (quellen, streifen)
}

/// Mittlere Grundhelligkeit im Ring 6–30 px ober- und unterhalb des Streifens.
fn ring(l: &[f32], w: usize) -> f64 {
    let zeilen: Vec<usize> = (26..50).chain(78..102).collect();
    let mut s = 0.0;
    for y in &zeilen {
        for x in 16..w - 16 {
            s += l[y * w + x] as f64;
        }
    }
    s / (zeilen.len() * (w - 32)) as f64
}

fn schleier_klein(l: &[f32], mittel: &[f32], w: usize) -> Result<f64, String> {
    let anteil = (ring(l, w) - 0.02) / (ring(mittel, w) - 0.02);
    if anteil.abs() < 0.2 {
        Ok(anteil)
    } else {
        Err(format!(
            "Grund um {:.0} % des Mittels verändert",
            100.0 * anteil
        ))
    }
}

#[test]
fn a_legt_keinen_schleier_in_den_grund() {
    let (w, h) = (192, 128);
    let (quellen, streifen) = schleier_reihe(w, h);
    let mittel: Vec<f32> = (0..w * h)
        .map(|i| quellen.iter().map(|q| q[i]).sum::<f32>() / N as f32)
        .collect();
    let t = Temp::new();
    let q = ablegen(&t, w, h, &quellen);
    let a = lum(&fusion_gewichtet::fusion(&q, &basis(), &AtomicBool::new(false)).unwrap());
    let anteil = schleier_klein(&a, &mittel, w).unwrap();
    eprintln!("A: Grund um {:.1} % des Mittels verändert", 100.0 * anteil);
    // Der Streifen selbst bleibt so scharf wie in seiner scharfen Quelle.
    let feld = |l: &[f32]| -> f64 {
        let s = schaerfe(l, w, h, 0);
        let (summe, n) = (0..w * h)
            .filter(|i| {
                streifen[*i] && (60..68).contains(&(i / w)) && (16..w - 16).contains(&(i % w))
            })
            .fold((0.0, 0), |(s0, n), i| (s0 + s[i] as f64, n + 1));
        summe / n as f64
    };
    let verhaeltnis = feld(&a) / feld(&quellen[1]);
    assert!(verhaeltnis > 0.9, "Streifen nur {verhaeltnis:.2} so scharf");
    // Negativkontrolle: altes Verfahren Gewichtet (Kontrast⁴, Boxfilter, je Pixel normiert).
    let gewichte: Vec<Vec<f32>> = quellen
        .iter()
        .map(|q| {
            let g: Vec<f32> = schaerfe(q, w, h, 8)
                .iter()
                .map(|s| (s + 1e-10).powi(2))
                .collect();
            boxmittel(&g, w, h, 4)
        })
        .collect();
    let alt: Vec<f32> = (0..w * h)
        .map(|i| {
            let sw: f32 = gewichte.iter().map(|g| g[i]).sum();
            (0..N).map(|k| gewichte[k][i] * quellen[k][i]).sum::<f32>() / sw
        })
        .collect();
    let fehler = schleier_klein(&alt, &mittel, w).unwrap_err();
    eprintln!("altes A: {fehler}");
}

#[test]
fn kachelgroesse_veraendert_gewichtet_und_tiefenkarte_nicht_trotz_pyramidenrand() {
    let (w, h) = (704, 320);
    let quellen = sprung_reihe(w, h);
    let t = Temp::new();
    let q = ablegen(&t, w, h, &quellen[..4]);
    let f = AtomicBool::new(false);
    let gross = Optionen {
        kachel_kante: 4096,
        ..basis()
    };
    let klein = Optionen {
        kachel_kante: 8,
        threads: 3,
        ..basis()
    };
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
    assert_eq!(b1.tiefe.index, b2.tiefe.index);
}

/// Tiefenkarte rechnet zwei Kacheldurchgänge; der Fortschritt soll dabei nicht zurückspringen.
#[derive(Default)]
struct Mitschrift(std::sync::Mutex<Vec<(u64, u64)>>);
impl fokus_stapler::Fortschritt for Mitschrift {
    fn stufe(&self, _: fokus_stapler::Stufe, erledigt: u64, gesamt: u64) {
        self.0.lock().unwrap().push((erledigt, gesamt));
    }
    fn abgebrochen(&self) -> bool {
        false
    }
}

fn steigt_bis_voll(werte: &[(u64, u64)]) -> Result<(), String> {
    let voll = werte.last().is_some_and(|(e, g)| e == g);
    let steigt = werte
        .windows(2)
        .all(|p| p[1].0 >= p[0].0 && p[1].1 == p[0].1);
    if voll && steigt {
        Ok(())
    } else {
        Err(format!("Fortschritt {werte:?}"))
    }
}

#[test]
fn b_meldet_fortschritt_ohne_ruecksprung() {
    let (w, h) = (160, 64);
    let quellen = sprung_reihe(w, h);
    let t = Temp::new();
    let q = ablegen(&t, w, h, &quellen[..3]);
    let o = Optionen {
        kachel_kante: 32,
        ..basis()
    };
    let m = Mitschrift::default();
    fusion_tiefenkarte::fusion(&q, &o, &m).unwrap();
    let werte = m.0.into_inner().unwrap();
    assert!(werte.len() > 2, "{werte:?}");
    steigt_bis_voll(&werte).unwrap();
    // Negativkontrolle: zwei Durchgänge, die je von vorn zählen, fallen durch.
    assert!(steigt_bis_voll(&[(1, 2), (2, 2), (1, 2), (2, 2)]).is_err());
}
