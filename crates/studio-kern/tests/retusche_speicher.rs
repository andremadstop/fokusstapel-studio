//! Speicher der Retusche über 50 Schritte, gemessen am Prozessspeicher (`VmRSS`).
//!
//! Eigene Testdatei mit genau einem Test, damit kein anderer Test im selben Prozess
//! gleichzeitig Speicher belegt. Nur unter Linux (`/proc/self/status`).
#![cfg(target_os = "linux")]
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Synthetische Muster und Strichkoordinaten aus kleinen Ganzzahlen.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::{fs, sync::Arc};
use studio_kern::retusche::{Bild16, Quelle, Retusche, Strich};

const KANTE: usize = 2048;

/// Belegter Arbeitsspeicher des Prozesses in Byte.
fn rss() -> usize {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let zeile = status
        .lines()
        .find(|z| z.starts_with("VmRSS:"))
        .unwrap()
        .to_owned();
    let kb: usize = zeile
        .split_whitespace()
        .nth(1)
        .and_then(|z| z.parse().ok())
        .unwrap();
    kb * 1024
}

fn muster(saat: u32) -> Bild16 {
    let mut rgb = Vec::with_capacity(KANTE * KANTE * 3);
    for i in 0..KANTE * KANTE * 3 {
        rgb.push(((i as u32).wrapping_mul(2_654_435_761) ^ saat.wrapping_mul(7919)) as u16);
    }
    Bild16 {
        breite: KANTE,
        hoehe: KANTE,
        rgb,
    }
}

fn strich(i: usize) -> Strich {
    let x = 100.0 + (i * 37 % 1800) as f32;
    let y = 100.0 + (i * 53 % 1800) as f32;
    Strich {
        quelle: if i.is_multiple_of(2) {
            Quelle::Ergebnis { nummer: 2 }
        } else {
            Quelle::Ergebnis { nummer: 3 }
        },
        groesse: 40.0 + (i % 5) as f32 * 30.0,
        haerte: 0.5,
        punkte: vec![[x, y], [x + 120.0, y + 40.0], [x + 60.0, y + 150.0]],
    }
}

#[test]
fn fuenfzig_schritte_ohne_bildkopien_im_prozessspeicher() {
    let ordner = std::env::temp_dir().join(format!("retusche-speicher-{}", std::process::id()));
    fs::create_dir_all(&ordner).unwrap();
    let mut r = Retusche::neu(&ordner, muster(1));
    r.quelle_einlegen(Quelle::Ergebnis { nummer: 2 }, Arc::new(muster(2)))
        .unwrap();
    r.quelle_einlegen(Quelle::Ergebnis { nummer: 3 }, Arc::new(muster(3)))
        .unwrap();
    let vollbild = r.bild().bytes();
    // Einmal malen und zurücknehmen, damit Threads und Puffer schon einmal angelegt sind.
    r.strich(&strich(0)).unwrap();
    r.rueckgaengig().unwrap();
    r.wiederholen().unwrap();
    r.rueckgaengig().unwrap();

    let vorher = rss();
    for i in 0..50 {
        r.strich(&strich(i)).unwrap();
    }
    for _ in 0..50 {
        r.rueckgaengig().unwrap();
    }
    for _ in 0..50 {
        r.wiederholen().unwrap();
    }
    let nachher = rss();
    let zuwachs = nachher.saturating_sub(vorher);
    println!(
        "50 Striche, 50× Rückgängig, 50× Wiederholen: Zuwachs {} KiB, ein Vollbild {} KiB",
        zuwachs / 1024,
        vollbild / 1024
    );
    assert_eq!(r.striche().len(), 50);

    // Gegenprobe: Hält man Bildkopien, sieht dieselbe Messung sie.
    let kopien: Vec<Bild16> = (0..10).map(|_| r.bild().clone()).collect();
    let mit_kopien = rss().saturating_sub(nachher);
    println!(
        "Gegenprobe mit {} Vollbildkopien: Zuwachs {} KiB",
        kopien.len(),
        mit_kopien / 1024
    );
    assert!(
        mit_kopien >= 9 * vollbild,
        "Messung sieht Bildkopien nicht: {mit_kopien} Byte"
    );
    drop(kopien);
    let _ = fs::remove_dir_all(&ordner);

    // Mit einer Vollbildkopie je Schritt wären es 50 Vollbilder (hier 1,2 GiB).
    assert!(
        zuwachs < 2 * vollbild,
        "Zuwachs {zuwachs} Byte, ein Vollbild {vollbild} Byte"
    );
}
