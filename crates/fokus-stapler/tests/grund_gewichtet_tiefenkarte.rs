//! Regressionstests zum Grund (glatter Hintergrund) der Verfahren Gewichtet und Tiefenkarte.
//!
//! - **Vignettierter Grund mit unterschiedlichem Maßstab:** Nachgestellt wird die starke
//!   Fokusatmung von Reihe 3. Jede Aufnahme entsteht auf einem Sensor mit
//!   Vignettierung und weißem Rauschen und wird dann mit ihrem eigenen Maßstab (1,0 bis
//!   1,4, bilinear) in den gemeinsamen Rahmen hochskaliert, wie es die Ausrichtung tut.
//!   Die erste Aufnahme zeigt am Rahmenrand den vignettierten Sensorrand und volles
//!   Feinrauschen, die letzte die hellere Sensormitte mit durch die Interpolation
//!   geglättetem Rauschen. Im glatten Grund gewinnt deshalb die dunkelste Aufnahme die
//!   Schärfewahl. Kriterium wie bei Methode Pyramide: Im glatten Grund liegt das Ergebnis
//!   höchstens 3 % neben dem Quellmittel, das Motiv bleibt so scharf wie in seiner
//!   scharfen Quelle.
//!   Gerechnet auf 1536 × 1024 px (6 × 4 Zellen des Grundfelds; die echten Reihen haben
//!   24 × 16). Auf 768 × 512 (3 × 2 Zellen) bleiben Gewichtet −2,5 % und Tiefenkarte −1,8 %: Mit nur
//!   zwei Zellen in der Höhe setzt das Feld die quadratisch abfallende Vignettierung
//!   dort linear zum Rand fort.
//! - **Gegenprobe im Code:** Dieselbe Szene im Rahmen 768 × 496. Unter 512 px Kante ist
//!   das Grundfeld nach seiner eigenen Regel neutral (`fusion_gewichtet::Grundfeld`), Gewichtet und Tiefenkarte
//!   rechnen also wie vor dem Grundfeld und müssen am Grundkriterium scheitern. Fällt
//!   das Grundfeld weg oder wirkt es nicht mehr, bestehen beide Hälften nicht mehr
//!   gleichzeitig.
//! - **Nachtmotiv mit Belichtungsrampe:** Gewichtet behält Helligkeit und Schärfe des Motivs
//!   (nur die Form wird angeglichen), und sein Grund liegt dort, wo ihn die Gewichtung
//!   nach belichtungsabhängigem Rauschen rechnerisch hinlegt. Tiefenkarte bringt den Grund ans
//!   Quellmittel (volle Angleichung im Dunkeln); Gegenprobe im Code wie oben.
//! - **Lichter bei Tiefenkarte:** Die Lichter einer dunkler belichteten Aufnahme werden nicht auf
//!   die mittlere Belichtung angehoben (Lichterschutz).
//! - **Neutral und Kachelung:** Gleich helle Quellen bleiben unverändert, die Kachelgröße
//!   ändert das Ergebnis mit aktivem Feld nicht.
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
            "stapler-grund-ab-{}-{}",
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

/// Werkseinstellung Gewichtet 16/10 bzw. Tiefenkarte 8/4 auf linearen Eingaben.
fn optionen(radius: usize, glaettung: usize) -> Optionen {
    let mut o = Optionen {
        speicher_mb: 1024,
        threads: 2,
        eingabe_linear: true,
        ausrichten: false,
        ausgabe: Ausgabe {
            tonwert: Tonwert::Linear16,
            belichtung_ev: 0.0,
        },
        ..Optionen::default()
    };
    o.parameter.fenster_radius = radius;
    o.parameter.glaettung = glaettung;
    o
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

const W: usize = 768;
/// Höhe mit aktivem Grundfeld (≥ 2 Zellen von 256 px).
const H: usize = 512;
/// Höhe der Gegenprobe: unter 2 · 256 px ist das Grundfeld neutral.
const H_NEUTRAL: usize = 496;
const N: usize = 8;
/// Aufnahme, in der das Motiv scharf ist.
const SCHARF: usize = 4;
const GRUND: f32 = 0.05;
/// Halbe Kante des Motivs (texturiertes Quadrat in der Bildmitte).
const MOTIV_HALB: usize = 80;

/// Bildmaß einer Testreihe.
#[derive(Clone, Copy)]
struct Mass {
    w: usize,
    h: usize,
}
const VOLL: Mass = Mass { w: W, h: H };
/// Vignettentest: 6 × 4 Zellen; die echten Reihen (6256 × 4172) haben 24 × 16.
const GROSS: Mass = Mass { w: 2 * W, h: 2 * H };
const NEUTRAL: Mass = Mass { w: W, h: H_NEUTRAL };

impl Mass {
    fn n(self) -> usize {
        self.w * self.h
    }
    /// Motiv: [x0, x1, y0, y1].
    fn motiv(self) -> [usize; 4] {
        [
            self.w / 2 - MOTIV_HALB,
            self.w / 2 + MOTIV_HALB,
            self.h / 2 - MOTIV_HALB,
            self.h / 2 + MOTIV_HALB,
        ]
    }
    fn im_motiv(self, x: usize, y: usize) -> bool {
        let m = self.motiv();
        (m[0]..m[1]).contains(&x) && (m[2]..m[3]).contains(&y)
    }
    /// Glatter Grund: vier Ecken und oben Mitte, je 64 × 64 px, weit weg vom Motiv.
    fn flecken(self) -> [(usize, usize); 5] {
        let (w, h) = (self.w, self.h);
        [
            (32, 32),
            (w - 96, 32),
            (32, h - 96),
            (w - 96, h - 96),
            (w / 2 - 32, 32),
        ]
    }
}

/// Maßstab der Aufnahme `k` beim Einpassen in den Rahmen: 1,0 (erste) bis 1,4
/// (letzte), wie bei Reihe 3 (Fokusatmung −30 %, bis 1,4-fach hochskaliert).
fn massstab(k: usize) -> f32 {
    1.0 + 0.4 * k as f32 / (N - 1) as f32
}

/// Bilinear abgetastetes Sensorbild (Rand fortgesetzt).
fn bilinear(src: &[f32], m: Mass, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (m.w - 1) as f32);
    let y = y.clamp(0.0, (m.h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(m.w - 1), (y0 + 1).min(m.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let z = |xx: usize, yy: usize| src[yy * m.w + xx];
    let oben = z(x0, y0) + fx * (z(x1, y0) - z(x0, y0));
    let unten = z(x0, y1) + fx * (z(x1, y1) - z(x0, y1));
    oben + fy * (unten - oben)
}

/// Quellen (Luminanz): Szene im Rahmen, je Aufnahme unscharf nach Abstand zur scharfen
/// Aufnahme. Vignettierung (Ecke des Sensors auf 60 %) und weißes Rauschen entstehen
/// auf dem Sensor; die Aufnahme `k` zeigt im Rahmen den um [`massstab`] vergrößerten
/// Sensor, bilinear abgetastet. Die erste Aufnahme ist im Rahmeneck also auf 60 %, die
/// letzte auf 80 % (bei Reihe 3 ist die letzte dort 16–55 % heller als die
/// erste), und ihr Rauschen ist durch die Interpolation geglättet.
fn reihe(m: Mass) -> Vec<Vec<f32>> {
    let szene: Vec<f32> = (0..m.n())
        .map(|i| {
            let (x, y) = (i % m.w, i / m.w);
            if m.im_motiv(x, y) {
                0.35 + 0.15 * rauschen(x, y, 99)
            } else {
                GRUND
            }
        })
        .collect();
    let (cx, cy) = (m.w as f32 / 2.0, m.h as f32 / 2.0);
    (0..N)
        .map(|k| {
            let unscharf = gauss(&szene, m.w, m.h, 1.5 * k.abs_diff(SCHARF) as f32);
            let sensorrauschen: Vec<f32> = (0..m.n())
                .map(|i| 0.006 * rauschen(i % m.w, i / m.w, k))
                .collect();
            let s = massstab(k);
            (0..m.n())
                .map(|i| {
                    // Rahmenpixel → Sensorkoordinaten (Pixelmitten).
                    let sx = cx + (((i % m.w) as f32 + 0.5) - cx) / s;
                    let sy = cy + (((i / m.w) as f32 + 0.5) - cy) / s;
                    let dx = sx / m.w as f32 - 0.5;
                    let dy = sy / m.h as f32 - 0.5;
                    let vignette = 1.0 - 0.4 * (dx * dx + dy * dy) / 0.5;
                    let r = bilinear(&sensorrauschen, m, sx - 0.5, sy - 0.5);
                    vignette * unscharf[i] + r
                })
                .collect()
        })
        .collect()
}

fn ablegen(t: &Temp, m: Mass, quellen: &[Vec<f32>]) -> Vec<Ebene> {
    quellen
        .iter()
        .enumerate()
        .map(|(k, q)| {
            Ebene::schreiben(
                &t.0.join(format!("q-{}-{k}.f32", m.h)),
                &Bild {
                    breite: m.w,
                    hoehe: m.h,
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

fn fleckmittel(l: &[f32], m: Mass, (x0, y0): (usize, usize)) -> f64 {
    let mut s = 0.0;
    for y in y0..y0 + 64 {
        for x in x0..x0 + 64 {
            s += f64::from(l[y * m.w + x]);
        }
    }
    s / 4096.0
}

/// Größte Abweichung vom Quellmittel über die Flecken (vorzeichenbehaftet).
fn grund_abweichung(l: &[f32], m: Mass, quellen: &[Vec<f32>]) -> f64 {
    let mut schlechteste = 0.0_f64;
    let mut liste = Vec::new();
    for f in m.flecken() {
        let mittel = quellen.iter().map(|q| fleckmittel(q, m, f)).sum::<f64>() / N as f64;
        let abw = fleckmittel(l, m, f) / mittel - 1.0;
        liste.push(format!("{:+.1}", 100.0 * abw));
        if abw.abs() > schlechteste.abs() {
            schlechteste = abw;
        }
    }
    eprintln!("  Flecken (%): {}", liste.join(" "));
    schlechteste
}

/// Wie [`grund_abweichung`], Fehler ab 3 %.
fn grund_am_quellmittel(l: &[f32], m: Mass, quellen: &[Vec<f32>]) -> Result<f64, String> {
    let schlechteste = grund_abweichung(l, m, quellen);
    if schlechteste.abs() <= 0.03 {
        Ok(schlechteste)
    } else {
        Err(format!(
            "Grund {:+.1} % gegen das Quellmittel",
            100.0 * schlechteste
        ))
    }
}

/// Schärfemaß wie die Engine: Boxmittel (Halbbreite r) des quadrierten Laplace.
fn schaerfe(l: &[f32], m: Mass, r: usize) -> Vec<f32> {
    let (w, h) = (m.w, m.h);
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
    // Separables Boxmittel.
    let mut zeilen = vec![0.0_f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (a, e) = (x.saturating_sub(r), (x + r + 1).min(w));
            zeilen[y * w + x] = lap[y * w + a..y * w + e].iter().sum::<f32>() / (e - a) as f32;
        }
    }
    let mut aus = vec![0.0_f32; w * h];
    for y in 0..h {
        let (a, e) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            aus[y * w + x] = (a..e).map(|yy| zeilen[yy * w + x]).sum::<f32>() / (e - a) as f32;
        }
    }
    aus
}

/// Mittelwert über das Innere des Motivs (16 px Abstand zum Rand).
fn im_motivinneren(l: &[f32], m: Mass) -> f64 {
    let mo = m.motiv();
    let (mut summe, mut n) = (0.0, 0.0);
    for y in mo[2] + 16..mo[3] - 16 {
        for x in mo[0] + 16..mo[1] - 16 {
            summe += f64::from(l[y * m.w + x]);
            n += 1.0;
        }
    }
    summe / n
}

/// Mittleres Schärfemaß (Fenster 0) im Inneren des Motivs.
fn motivschaerfe(l: &[f32], m: Mass) -> f64 {
    im_motivinneren(&schaerfe(l, m, 0), m)
}

/// Gewichtet 16/10 und Tiefenkarte 8/4 auf der Reihe, Luminanz.
fn a_und_b(t: &Temp, m: Mass, quellen: &[Vec<f32>]) -> (Vec<f32>, Vec<f32>) {
    let q = ablegen(t, m, quellen);
    let f = AtomicBool::new(false);
    (
        lum(&fusion_gewichtet::fusion(&q, &optionen(16, 10), &f).unwrap()),
        lum(&fusion_tiefenkarte::fusion(&q, &optionen(8, 4), &f)
            .unwrap()
            .bild),
    )
}

#[test]
fn gewichtet_und_tiefenkarte_geben_den_vignettierten_grund_am_quellmittel_wieder() {
    let t = Temp::new();
    let quellen = reihe(GROSS);
    let scharf = motivschaerfe(&quellen[SCHARF], GROSS);
    let (a, b) = a_und_b(&t, GROSS, &quellen);
    for (name, l) in [("A", &a), ("B", &b)] {
        let abw = grund_am_quellmittel(l, GROSS, &quellen)
            .unwrap_or_else(|e| panic!("{name} mit Grundfeld: {e}"));
        let verhaeltnis = motivschaerfe(l, GROSS) / scharf;
        eprintln!(
            "{name}: Grund {:+.2} %, Motiv {verhaeltnis:.3} so scharf",
            100.0 * abw
        );
        assert!(
            verhaeltnis > 0.9,
            "{name}: Motiv nur {verhaeltnis:.3} so scharf"
        );
    }

    // Gegenprobe im Code: dieselbe Szene in 768 × 496, Grundfeld neutral. Ohne
    // Grundfeld gewinnt die vignettierte Aufnahme 1 den Grund ((wie bei einem früheren Stand)).
    let quellen = reihe(NEUTRAL);
    let (a, b) = a_und_b(&t, NEUTRAL, &quellen);
    for (name, l) in [("A", &a), ("B", &b)] {
        let fehler = grund_am_quellmittel(l, NEUTRAL, &quellen)
            .expect_err("ohne Grundfeld muss der Grund durchfallen");
        eprintln!("{name} ohne Grundfeld ({W} × {H_NEUTRAL}): {fehler}");
    }
}

#[test]
fn grundfeld_ist_bei_gleich_hellen_quellen_neutral() {
    // Ohne Vignettierung und Belichtungsunterschied ändert das Grundfeld fast nichts:
    // Jede Quelle hat auf 256 px dieselbe Grundhelligkeit, die Faktoren liegen bei 1.
    // Dann muss der Grund (wie vor dem Grundfeld) dem Quellmittel folgen, und ein
    // Bild aus lauter gleichen Quellen bleibt bis auf Rundung die Quelle.
    let quelle: Vec<f32> = (0..VOLL.n())
        .map(|i| {
            let (x, y) = (i % W, i / W);
            if VOLL.im_motiv(x, y) {
                0.35 + 0.15 * rauschen(x, y, 7)
            } else {
                GRUND + 0.004 * rauschen(x, y, 8)
            }
        })
        .collect();
    let quellen = vec![quelle.clone(); 3];
    let t = Temp::new();
    let q = ablegen(&t, VOLL, &quellen);
    let f = AtomicBool::new(false);
    for b in [
        fusion_gewichtet::fusion(&q, &optionen(16, 10), &f).unwrap(),
        fusion_tiefenkarte::fusion(&q, &optionen(8, 4), &f)
            .unwrap()
            .bild,
    ] {
        let abweichung = lum(&b)
            .iter()
            .zip(&quelle)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(abweichung < 1e-5, "{abweichung}");
    }
}

#[test]
fn grundfeld_haengt_nicht_von_der_kachelgroesse_ab() {
    // Das Feld wird einmal für das ganze Bild bestimmt und je Pixel im Rahmen
    // angewendet; kleine Kacheln (mehrere Zellen je Kachel und Kacheln über
    // Zellgrenzen) ändern das Ergebnis deshalb nicht.
    let quellen = reihe(VOLL);
    let t = Temp::new();
    let q = ablegen(&t, VOLL, &quellen[..3]);
    let f = AtomicBool::new(false);
    let max_diff = |a: &Bild, b: &Bild| {
        a.rgb
            .iter()
            .flatten()
            .zip(b.rgb.iter().flatten())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0_f32, f32::max)
    };
    for (r, g) in [(16, 10), (8, 4)] {
        let gross = Optionen {
            kachel_kante: 4096,
            ..optionen(r, g)
        };
        let klein = Optionen {
            kachel_kante: 40,
            threads: 3,
            ..optionen(r, g)
        };
        let (eins, zwei) = if r == 16 {
            (
                fusion_gewichtet::fusion(&q, &gross, &f).unwrap(),
                fusion_gewichtet::fusion(&q, &klein, &f).unwrap(),
            )
        } else {
            (
                fusion_tiefenkarte::fusion(&q, &gross, &f).unwrap().bild,
                fusion_tiefenkarte::fusion(&q, &klein, &f).unwrap().bild,
            )
        };
        let d = max_diff(&eins, &zwei);
        assert!(d < 1e-5, "Radius {r}: {d}");
    }
}

/// Belichtung der Aufnahme `k` im Nachtmotiv: Rampe 0,9 bis 1,1 (Reihe 1: Quelle 1
/// −9 %, Quelle 18 +10 %).
fn belichtung(k: usize) -> f32 {
    0.9 + 0.2 * k as f32 / (N - 1) as f32
}

/// Nachtmotiv wie Reihe 1: heller texturierter Block auf fast schwarzem Grund, scharf in
/// Aufnahme 6 von 8, Belichtung nach [`belichtung`], starke Unschärfe (3 px je Bild
/// Abstand) trägt Licht über die Zellgrenzen des Grundfelds. Das Rauschen wird mit
/// belichtet (Amplitude proportional zur Belichtung).
fn nachtreihe(m: Mass) -> Vec<Vec<f32>> {
    let szene: Vec<f32> = (0..m.n())
        .map(|i| {
            let (x, y) = (i % m.w, i / m.w);
            if m.im_motiv(x, y) {
                0.5 + 0.15 * rauschen(x, y, 41)
            } else {
                0.01
            }
        })
        .collect();
    (0..N)
        .map(|k| {
            let u = gauss(&szene, m.w, m.h, 3.0 * k.abs_diff(6) as f32);
            u.iter()
                .enumerate()
                .map(|(i, v)| belichtung(k) * (v + 0.001 * rauschen(i % m.w, i / m.w, k + 20)))
                .collect()
        })
        .collect()
}

/// Das Motiv behält Helligkeit (±3 %) und Schärfe (≥ 95 %) seiner scharfen Quelle.
fn motiv_wie_quelle(l: &[f32], scharf: &[f32]) -> Result<(f64, f64), String> {
    let hell = im_motivinneren(l, VOLL) / im_motivinneren(scharf, VOLL);
    let detail = motivschaerfe(l, VOLL) / motivschaerfe(scharf, VOLL);
    if (hell - 1.0).abs() <= 0.03 && detail >= 0.95 {
        Ok((hell, detail))
    } else {
        Err(format!("Motiv Helligkeit {hell:.3}, Schärfe {detail:.3}"))
    }
}

#[test]
fn gewichtet_behaelt_die_belichtung_des_motivs_tiefenkarte_gleicht_den_grund_voll_an() {
    // Gewichtet gleicht nur die Form der Grundhelligkeit an (Vignettierung): Das Motiv behält
    // Helligkeit und Schärfe seiner scharfen Quelle. Mit voller Angleichung bekam das
    // Motiv aus der hellen Aufnahme 6 die mittlere Belichtung (Gewichtet verlor an Reihe 2
    // 6 % Schärfe). Tiefenkarte gleicht voll an, weil es den Grund aus einer einzigen Aufnahme
    // füllt (hier aus Aufnahme 6, der Tiefe des Motivs): Der Grund liegt am
    // Quellmittel, das Motiv ist die auf die mittlere Belichtung gebrachte scharfe
    // Quelle, ebenso scharf.
    let t = Temp::new();
    let quellen = nachtreihe(VOLL);
    let e: Vec<f64> = (0..N).map(|k| f64::from(belichtung(k))).collect();
    let mittel = e.iter().sum::<f64>() / N as f64;
    let angeglichen: Vec<f32> = quellen[6]
        .iter()
        .map(|v| v * (mittel / e[6]) as f32)
        .collect();
    let (a, b) = a_und_b(&t, VOLL, &quellen);
    let scharf = quellen[6].clone();

    let (hell, detail) = motiv_wie_quelle(&a, &scharf).unwrap();
    // Grund von Gewichtet: Das Rauschen wächst hier mit der Belichtung e, das Schärfemaß im
    // Grund mit e², das Gewicht (Schärfemaß hoch 4) mit e⁸. Im glatten Grund liefert Gewichtet
    // deshalb Σe⁹/Σe⁸ statt des Mittels, rechnerisch +3,22 % (an einem früheren Stand gemessen:
    // +3,23 %). Das ist eine Eigenschaft der Gewichtung, nicht des Grundfelds;
    // geprüft wird, dass das Ergebnis höchstens 0,5 Prozentpunkte davon abweicht
    // (gemessen +3,43 %).
    let erwartet = e.iter().map(|v| v.powi(9)).sum::<f64>()
        / e.iter().map(|v| v.powi(8)).sum::<f64>()
        / mittel
        - 1.0;
    let grund_a = grund_abweichung(&a, VOLL, &quellen);
    eprintln!(
        "A: Motiv Helligkeit {hell:.3}, Schärfe {detail:.3}, Grund {:+.2} % (rechnerisch {:+.2} %)",
        100.0 * grund_a,
        100.0 * erwartet
    );
    assert!(
        (grund_a - erwartet).abs() < 0.005,
        "A: Grund {:+.2} %, rechnerisch {:+.2} %",
        100.0 * grund_a,
        100.0 * erwartet
    );

    let grund_b = grund_am_quellmittel(&b, VOLL, &quellen).unwrap();
    // Mit dem Lichterschutz gleicht Tiefenkarte die Belichtung nur
    // im Dunkeln voll an; das helle Motiv (0,5) behält Helligkeit und Kontrast seiner
    // Quelle bis auf einen kleinen festen Versatz (siehe `fusion_gewichtet::Lichterschutz`).
    // Vorher: Motiv wie die angeglichene Quelle (1,001 gegen sie).
    let (hell, detail) = motiv_wie_quelle(&b, &scharf).unwrap();
    eprintln!(
        "B: Motiv Helligkeit {hell:.3}, Schärfe {detail:.3} (gegen die scharfe Quelle), Grund {:+.2} %",
        100.0 * grund_b
    );

    // Gegenprobe im Code: in 768 × 496 ist das Grundfeld neutral, Tiefenkarte füllt den
    // Grund aus der unangeglichenen, 7 % zu hellen Aufnahme 6 und fällt durch.
    let quellen = nachtreihe(NEUTRAL);
    let (_, b) = a_und_b(&t, NEUTRAL, &quellen);
    let fehler = grund_am_quellmittel(&b, NEUTRAL, &quellen)
        .expect_err("B ohne Grundfeld muss am Grund durchfallen");
    eprintln!("B ohne Grundfeld ({W} × {H_NEUTRAL}): {fehler}");

    // Schwellenprobe (prüft nur die Schwelle, keinen Code): Die voll angeglichene
    // scharfe Quelle, so sah das Motiv von Gewichtet bei voller Angleichung aus, fällt durch
    // die Motivprüfung.
    let fehler = motiv_wie_quelle(&angeglichen, &scharf).unwrap_err();
    eprintln!("Schwellenprobe voll angeglichen: {fehler}");
}

/// Nachtmotiv mit Lichtern: wie [`nachtreihe`], aber der Block ist fast weiß (1,0 ± 5 %)
/// und in der dunkelsten Aufnahme 0 (Belichtung 0,9) scharf.
fn lichterreihe(m: Mass) -> Vec<Vec<f32>> {
    let szene: Vec<f32> = (0..m.n())
        .map(|i| {
            let (x, y) = (i % m.w, i / m.w);
            if m.im_motiv(x, y) {
                1.0 + 0.05 * rauschen(x, y, 43)
            } else {
                0.01
            }
        })
        .collect();
    (0..N)
        .map(|k| {
            let u = gauss(&szene, m.w, m.h, 3.0 * k as f32);
            u.iter()
                .enumerate()
                .map(|(i, v)| belichtung(k) * (v + 0.001 * rauschen(i % m.w, i / m.w, k + 60)))
                .collect()
        })
        .collect()
}

#[test]
fn b_hebt_die_lichter_dunkler_aufnahmen_nicht_an() {
    // Lichterschutz: Tiefenkarte gleicht die
    // Belichtung nur im dunklen Grund voll an. Die Lichter des Motivs stammen hier aus
    // der dunkelsten Aufnahme (Belichtung 0,9); voll angeglichen würden sie um
    // 1/0,9 = +11 % angehoben (an Reihe 1 und 2 stiegen die Lichter ≥ 98 % dadurch um bis zu
    // 39 %). Erwartet: Das Motiv behält die Helligkeit seiner scharfen Quelle (±2 %),
    // der Grund liegt weiter am Quellmittel (±3 %). Gegenprobe ohne Lichterschutz
    // (einmalig von Hand, `.mit_lichterschutz` in `fusion_tiefenkarte` entfernt): Motiv
    // Lichter 1,110 der scharfen Quelle, Test scheitert.
    let t = Temp::new();
    let quellen = lichterreihe(VOLL);
    let q = ablegen(&t, VOLL, &quellen);
    let f = AtomicBool::new(false);
    let b = lum(&fusion_tiefenkarte::fusion(&q, &optionen(8, 4), &f)
        .unwrap()
        .bild);
    let hell = im_motivinneren(&b, VOLL) / im_motivinneren(&quellen[0], VOLL);
    let grund = grund_am_quellmittel(&b, VOLL, &quellen).unwrap();
    eprintln!(
        "B: Lichter {hell:.3} der scharfen Quelle, Grund {:+.2} %",
        100.0 * grund
    );
    assert!(
        (hell - 1.0).abs() <= 0.02,
        "B hebt die Lichter an: {hell:.3} der scharfen Quelle"
    );
}
