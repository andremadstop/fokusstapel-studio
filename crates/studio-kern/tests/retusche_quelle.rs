//! Quelle der Retusche: Quellbild ausgerichtet in Ergebnisgeometrie, 16 Bit, mit den
//! Tonwerten des Ergebnisses. Ende zu Ende mit echtem Rendern synthetischer Reihen:
//! gleiche Bilder (Tonwerte, Rahmen) und eine verschobene Reihe (Transformation je Bild).
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Kurze Namen wie in den Formeln: t (Temp-Ordner), e (Ergebnis), q (Quelle),
// d (Abweichung), a/b (zwei Vergleichsbilder), x/y/k (Pixel, Bildnummer).
#![allow(clippy::many_single_char_names)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen berechnet.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use studio_kern::{
    render::Lauf,
    retusche::{ausgerichtete_quelle, Bild16, Quelle, QUELLEN},
    sitzung::{Ergebnis, Sitzung},
    Methode,
};

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "retusche-quelle-{}-{}",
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

const B: u32 = 96;
const H: u32 = 72;

fn wert(x: u32, y: u32) -> f32 {
    let h = (x / 2).wrapping_mul(73_856_093) ^ (y / 2).wrapping_mul(19_349_663);
    (h.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0
}

/// `n` gleiche Bilder (16-Bit-PNG): der gewichtete Mittelwert gleicher Bilder ist das Bild
/// selbst, also muss jede ausgerichtete Quelle mit dem Ergebnis übereinstimmen.
fn gleiche_reihe(ordner: &Path, n: usize) -> Vec<PathBuf> {
    let img = image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_fn(B, H, |x, y| {
        let v = 0.15 + 0.6 * wert(x, y);
        image::Rgb([
            (v * 65535.0) as u16,
            (v * 0.8 * 65535.0) as u16,
            (v * 0.6 * 65535.0) as u16,
        ])
    });
    (0..n)
        .map(|k| {
            let p = ordner.join(format!("bild-{}.png", k + 1));
            img.save(&p).unwrap();
            p
        })
        .collect()
}

fn rendern(ordner: &Path, ausrichten: bool, belichtung_ev: f32) -> Ergebnis {
    rendern_mit(ordner, Methode::Gewichtet, ausrichten, belichtung_ev)
}

fn rendern_mit(ordner: &Path, methode: Methode, ausrichten: bool, belichtung_ev: f32) -> Ergebnis {
    let mut s = Sitzung::oeffnen(ordner).unwrap();
    s.einstellungen.regler.methode = methode;
    s.einstellungen.ausrichten = ausrichten;
    s.einstellungen.belichtung_ev = belichtung_ev;
    let mut lauf = Lauf::starten(&s).unwrap();
    let start = Instant::now();
    loop {
        if let Some(e) = lauf.ergebnis() {
            return e.unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(300), "Rendern hängt");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn groesste_abweichung(a: &Bild16, b: &Bild16) -> u16 {
    a.rgb
        .iter()
        .zip(&b.rgb)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

fn pruefen(ausrichten: bool, belichtung_ev: f32) {
    let t = Temp::neu();
    gleiche_reihe(&t.0, 3);
    let e = rendern(&t.0, ausrichten, belichtung_ev);
    let ergebnis = Bild16::laden(&e.bild).unwrap();
    for i in 0..3 {
        let q = ausgerichtete_quelle(&e.ordner, i).unwrap();
        assert_eq!(
            (q.breite, q.hoehe),
            (ergebnis.breite, ergebnis.hoehe),
            "Quelle {i}, ausrichten = {ausrichten}"
        );
        let d = groesste_abweichung(&q, &ergebnis);
        println!("ausrichten = {ausrichten}, Quelle {i}: größte Abweichung {d}/65535");
        // Gleiche Bilder: nur Rundung im gewichteten Mittel (f32) bleibt.
        assert!(d <= 2, "Quelle {i}: Abweichung {d}");
        assert!(e
            .ordner
            .join(QUELLEN)
            .join(Quelle::Quellbild { index: i }.dateiname())
            .is_file());
    }
    // Zweiter Aufruf liest den Zwischenspeicher: dasselbe Bild.
    let a = ausgerichtete_quelle(&e.ordner, 1).unwrap();
    let b = ausgerichtete_quelle(&e.ordner, 1).unwrap();
    assert_eq!(a, b);
    // Negativkontrolle: Mit +1 EV wirken die Tonwerte des Ergebnisses, das rohe
    // Quellbild weicht dann deutlich ab; die ausgerichtete Quelle trotzdem nicht.
    let roh = Bild16::laden(&e.quellen[0]).unwrap();
    if ausrichten {
        // Ausrichten beschneidet um die Filterreserve: Die Quelle folgt dem Rahmen.
        println!(
            "Rahmen {} × {}, Quelle {} × {}",
            a.breite, a.hoehe, roh.breite, roh.hoehe
        );
        assert!(a.breite < roh.breite && a.hoehe < roh.hoehe);
        return;
    }
    assert_eq!((roh.breite, roh.hoehe), (a.breite, a.hoehe));
    let d = groesste_abweichung(&roh, &a);
    if belichtung_ev == 0.0 {
        assert!(d <= 2, "ohne Korrektur fast das Rohbild: {d}");
    } else {
        assert!(d > 5000, "Belichtung wirkt nicht: {d}");
    }
}

#[test]
fn quelle_ohne_ausrichten_passt_zum_ergebnis() {
    pruefen(false, 1.0);
}

#[test]
fn quelle_mit_ausrichten_passt_zum_ergebnis() {
    pruefen(true, 0.0);
}

#[test]
fn veraenderte_oder_fremde_quelle_ist_gesperrt() {
    let t = Temp::neu();
    let quellen = gleiche_reihe(&t.0, 2);
    let e = rendern(&t.0, false, 0.0);
    // Index außerhalb der beim Rendern aktiven Bilder.
    let f = ausgerichtete_quelle(&e.ordner, 5).unwrap_err().to_string();
    assert!(f.contains("gehört nicht"), "{f}");
    // Quellbild nach dem Rendern verändert: Prüfsumme passt nicht.
    let mut img = image::open(&quellen[1]).unwrap().into_rgb16();
    img.put_pixel(3, 3, image::Rgb([0, 0, 0]));
    img.save(&quellen[1]).unwrap();
    let f = ausgerichtete_quelle(&e.ordner, 1).unwrap_err().to_string();
    assert!(f.contains("verändert"), "{f}");
}

const VERSCHIEBUNG: usize = 3;
const VB: usize = 160;
const VH: usize = 96;

/// Weiches, aber kräftig strukturiertes Muster (Summe von Wellen), überall scharf. Weich,
/// damit Restfehler beim Verzerren um Bruchteile eines Pixels klein bleiben.
fn welle(x: f32, y: f32) -> f32 {
    let t = std::f32::consts::TAU;
    0.5 + 0.18 * (t * x / 23.0).sin() * (t * y / 17.0).cos()
        + 0.12 * (t * (x + 2.0 * y) / 31.0).sin()
        + 0.08 * (t * (3.0 * x - y) / 19.0).cos()
}

/// Dasselbe Motiv, Bild `k` um `k · VERSCHIEBUNG` Pixel nach rechts verschoben.
fn verschobene_reihe(ordner: &Path, n: usize) {
    for k in 0..n {
        let img = image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_fn(
            VB as u32,
            VH as u32,
            |x, y| {
                let v = welle(x as f32 - (k * VERSCHIEBUNG) as f32, y as f32);
                image::Rgb([
                    (v * 65535.0) as u16,
                    (v * 0.85 * 65535.0) as u16,
                    (v * 0.7 * 65535.0) as u16,
                ])
            },
        );
        img.save(ordner.join(format!("bild-{}.png", k + 1)))
            .unwrap();
    }
}

/// Mittlere Abweichung je Kanal im Inneren (Rand `rand`), `b` um `dx` Pixel versetzt.
fn mittlere_abweichung(a: &Bild16, b: &Bild16, rand: usize, dx: usize) -> f64 {
    let (mut summe, mut n) = (0u64, 0u64);
    for y in rand..a.hoehe - rand {
        for x in rand..a.breite - rand - dx {
            let (p, q) = (a.pixel(x, y), b.pixel(x + dx, y));
            for c in 0..3 {
                summe += u64::from(p[c].abs_diff(q[c]));
                n += 1;
            }
        }
    }
    summe as f64 / n as f64
}

/// Verschobene Reihe mit der Standardmethode Pyramide: Jede ausgerichtete Quelle muss im Inneren
/// mit dem Ergebnis übereinstimmen. Eine falsche Transformation (anderer Index, falsches
/// Vorzeichen) ließe Quelle k um bis zu 9 Pixel versetzt; der Maßstab dafür ist das um
/// `VERSCHIEBUNG` Pixel versetzte Ergebnis selbst.
#[test]
fn verschobene_reihe_liegt_in_ergebnisgeometrie() {
    let t = Temp::neu();
    verschobene_reihe(&t.0, 4);
    let standard = Sitzung::oeffnen(&t.0).unwrap().einstellungen.regler.methode;
    assert_eq!(standard, Methode::Pyramide, "Standardmethode");
    let e = rendern_mit(&t.0, standard, true, 0.0);
    let ergebnis = Bild16::laden(&e.bild).unwrap();
    assert!(
        ergebnis.breite < VB,
        "Ausrichten beschneidet: {} × {}",
        ergebnis.breite,
        ergebnis.hoehe
    );
    let rand = 12;
    let massstab = mittlere_abweichung(&ergebnis, &ergebnis, rand, VERSCHIEBUNG);
    println!("Maßstab (Ergebnis um {VERSCHIEBUNG} px versetzt): {massstab:.0}");
    assert!(massstab > 2000.0, "Muster zu flach: {massstab}");
    for i in 0..4 {
        let q = ausgerichtete_quelle(&e.ordner, i).unwrap();
        assert_eq!((q.breite, q.hoehe), (ergebnis.breite, ergebnis.hoehe));
        let d = mittlere_abweichung(&q, &ergebnis, rand, 0);
        println!("Quelle {i}: mittlere Abweichung {d:.0}");
        assert!(
            d < massstab / 10.0,
            "Quelle {i}: {d:.0} bei Maßstab {massstab:.0}"
        );
        // Das unausgerichtete Quellbild im selben Ausschnitt läge daneben (ab Bild 2).
        if i > 0 {
            let roh = Bild16::laden(&e.quellen[i]).unwrap();
            let d_roh = mittlere_abweichung(&roh, &Bild16::laden(&e.quellen[0]).unwrap(), rand, 0);
            assert!(
                d_roh > massstab / 2.0,
                "Reihe ist nicht verschoben: {d_roh:.0}"
            );
        }
    }
}
