//! Engine-Eingabe großer Bilder: Ein 16-Bit-TIFF einer 45-MP-Kamera (8256 × 5504 px)
//! wird gelesen; die einheitlichen Dekodergrenzen (`reihe::bild_grenzen`) lehnen eine
//! Kantenlänge über 65 535 px weiterhin ab (Negativkontrolle: Grenze ist nicht abgeschaltet).
#![expect(
    clippy::unwrap_used,
    reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab"
)]
#![expect(
    clippy::cast_possible_truncation,
    reason = "Synthetisches Testbild mit kleinen, bekannten Ganzzahlen"
)]

use fokus_stapler::reihe;
use std::{fs, path::PathBuf};

struct Aufraeumen(PathBuf);
impl Drop for Aufraeumen {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ordner(name: &str) -> Aufraeumen {
    let p = std::env::temp_dir().join(format!("stapler-{name}-{}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    Aufraeumen(p)
}

#[test]
fn tiff_mit_45_mp_und_16_bit_als_engine_eingabe() {
    let (b, h) = (8256_u32, 5504_u32);
    let t = ordner("gross");
    let pfad = t.0.join("gross-16bit.tiff");
    image::ImageBuffer::from_fn(b, h, |x, y| {
        image::Rgb([(x * 7) as u16, (y * 11) as u16, 40_000_u16])
    })
    .save(&pfad)
    .unwrap();

    let bild = reihe::lesen(&pfad).unwrap_or_else(|f| panic!("Engine-Eingabe: {f}"));
    assert_eq!((bild.breite, bild.hoehe), (8256, 5504));
    let p = bild.rgb[5000 * 8256 + 8000];
    let erwartet = [
        (8000.0 * 7.0) / 65535.0,
        (5000.0 * 11.0) / 65535.0,
        40_000.0 / 65535.0,
    ];
    for (k, (ist, soll)) in p.iter().zip(erwartet).enumerate() {
        assert!((ist - soll).abs() < 1e-4, "Kanal {k}: {ist} statt {soll}");
    }
}

#[test]
fn grenze_bleibt_fuer_unmoegliche_kantenlaengen() {
    let t = ordner("zu-breit");
    let pfad = t.0.join("zu-breit.png");
    // 70 000 × 1 px Grau, wenige Kilobyte: über der Kantengrenze, nicht über dem Speicher.
    image::GrayImage::new(70_000, 1).save(&pfad).unwrap();
    let fehler = reihe::lesen(&pfad).err().unwrap().to_string();
    assert!(fehler.contains("nicht gelesen"), "{fehler}");
    // Gegenprobe: ohne Grenzen liest `image` dieselbe Datei.
    let mut leser = image::ImageReader::open(&pfad)
        .unwrap()
        .with_guessed_format()
        .unwrap();
    leser.no_limits();
    assert_eq!(leser.decode().unwrap().width(), 70_000);
}
