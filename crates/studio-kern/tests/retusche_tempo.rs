//! Zeitmessung für Rückgängig/Wiederholen langer Striche auf einem großen Bild.
//!
//! Läuft nur auf Anforderung und im Release-Build, weil ein 24-MP-Bild im Debug-Build
//! Minuten braucht:
//! `cargo test --release -p studio-kern --test retusche_tempo -- --ignored --nocapture`
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Punktkoordinaten aus einem kleinen Zähler.
#![allow(clippy::cast_precision_loss)]

use std::{sync::Arc, time::Instant};
use studio_kern::retusche::{Bild16, Pinsel, Quelle, Retusche};

const B: usize = 6000;
const H: usize = 4000;

/// Diagonaler Strich mit 600 Punkten über das ganze Bild, live gemalt.
fn langer_strich(r: &mut Retusche, q: Quelle, versatz: f32) -> f64 {
    let pinsel = Pinsel {
        groesse: 200.0,
        haerte: 0.5,
    };
    let punkt = |i: usize| {
        let t = i as f32 / 599.0;
        [
            100.0 + t * (B as f32 - 200.0),
            versatz + t * (H as f32 - 400.0),
        ]
    };
    let start = Instant::now();
    r.strich_beginnen(q, pinsel, punkt(0)).unwrap();
    for i in 1..600 {
        r.strich_weiter(punkt(i));
    }
    r.strich_beenden();
    start.elapsed().as_secs_f64()
}

fn messen(name: &str, f: impl FnOnce()) -> f64 {
    let start = Instant::now();
    f();
    let s = start.elapsed().as_secs_f64();
    println!("{name}: {s:.3} s");
    s
}

#[test]
#[ignore = "Zeitmessung, nur im Release-Build sinnvoll (siehe Modulkopf)"]
fn rueckgaengig_und_wiederholen_langer_striche() {
    // Ergebnis-Quellen legen beim Einlegen eine Momentaufnahme ab: eigener Temp-Ordner.
    let unter = std::env::temp_dir().join(format!("retusche-tempo-{}", std::process::id()));
    std::fs::create_dir_all(&unter).unwrap();
    let mut r = Retusche::neu(&unter, Bild16::neu(B, H, [1000, 2000, 3000]));
    let q1 = Quelle::Ergebnis { nummer: 1 };
    let q2 = Quelle::Ergebnis { nummer: 2 };
    r.quelle_einlegen(q1, Arc::new(Bild16::neu(B, H, [60000, 100, 100])))
        .unwrap();
    r.quelle_einlegen(q2, Arc::new(Bild16::neu(B, H, [100, 60000, 100])))
        .unwrap();

    let live = langer_strich(&mut r, q1, 200.0);
    println!("Strich 1 live gemalt: {live:.3} s");
    let r1 = messen("Rückgängig Strich 1 (allein)", || {
        r.rueckgaengig().unwrap();
    });
    let w1 = messen("Wiederholen Strich 1", || {
        r.wiederholen().unwrap();
    });
    let vor_strich_2 = (r.bild().clone(), r.maske().to_vec());
    let live = langer_strich(&mut r, q2, 260.0);
    println!("Strich 2 live gemalt (überlappt Strich 1): {live:.3} s");
    let r2 = messen("Rückgängig Strich 2 (überlappend)", || {
        r.rueckgaengig().unwrap();
    });
    assert!(r.bild() == &vor_strich_2.0, "Rückgängig bitgenau");
    assert!(r.maske() == vor_strich_2.1.as_slice(), "Maske bitgenau");
    let w2 = messen("Wiederholen Strich 2", || {
        r.wiederholen().unwrap();
    });
    // Nach dem Öffnen ist der Quellen-Zwischenspeicher leer: Das erste Rückgängig liest
    // jede beteiligte Quelle von der Platte. So lange dauert das je Quelle.
    let pfad = unter
        .join(studio_kern::retusche::QUELLEN)
        .join(q1.dateiname());
    messen("Quelle von der Platte lesen (24 MP, 16 Bit)", || {
        let b = Bild16::laden(&pfad).unwrap();
        assert_eq!((b.breite, b.hoehe), (B, H));
    });
    let _ = std::fs::remove_dir_all(&unter);
    for (name, s) in [
        ("Rückgängig allein", r1),
        ("Wiederholen", w1),
        ("Rückgängig überlappend", r2),
        ("Wiederholen 2", w2),
    ] {
        assert!(s < 2.0, "{name}: {s:.3} s");
    }
}

/// Eine Strecke mit großem, weichem Pinsel (wie ein Bild beim Malen eingepasst): Dauer je
/// Strecke im Median über zehn Bewegungen um 117 × 47 Bildpixel.
#[test]
#[ignore = "Zeitmessung, nur im Release-Build sinnvoll (siehe Modulkopf)"]
fn grosser_pinsel_je_strecke() {
    let unter = std::env::temp_dir().join(format!("retusche-tempo-gross-{}", std::process::id()));
    std::fs::create_dir_all(&unter).unwrap();
    let mut r = Retusche::neu(&unter, Bild16::neu(B, H, [1000, 2000, 3000]));
    let q = Quelle::Ergebnis { nummer: 1 };
    r.quelle_einlegen(q, Arc::new(Bild16::neu(B, H, [60000, 100, 100])))
        .unwrap();
    for groesse in [300.0, 750.0, 1500.0, 3000.0, 4000.0] {
        let pinsel = Pinsel {
            groesse,
            haerte: 0.5,
        };
        let start = [2000.0, 1800.0];
        r.strich_beginnen(q, pinsel, start).unwrap();
        let mut zeiten: Vec<f64> = (1..=10)
            .map(|i| {
                let t = Instant::now();
                r.strich_weiter([start[0] + i as f32 * 117.0, start[1] + i as f32 * 47.0]);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        r.strich_beenden();
        zeiten.sort_by(f64::total_cmp);
        println!(
            "Pinsel {groesse:.0} px: Strecke Median {:.1} ms, längste {:.1} ms",
            zeiten[5], zeiten[9]
        );
    }
    let _ = std::fs::remove_dir_all(&unter);
}
