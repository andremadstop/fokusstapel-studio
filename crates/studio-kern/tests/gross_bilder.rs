//! Große Bilder (45-MP-Kamera, 8256 × 5504 px, 16-Bit-TIFF) in Miniatur, Vollbild und
//! Schärfewert. Vorher scheiterte `miniatur` an der Standardgrenze des `image`-Crates
//! (512 MiB je Dekodierung; das TIFF belegt 272 MB als Puffer, dazu Zwischenpuffer).
//!
//! Ein einziger Test: Die Datei setzt `XDG_CACHE_HOME` auf einen Testordner, damit der
//! echte Miniaturen-Cache des Benutzers sauber bleibt, und das große Bild entsteht nur
//! einmal (272 MB unter `TMPDIR`, danach gelöscht).
#![expect(
    clippy::unwrap_used,
    reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab"
)]
#![expect(
    clippy::cast_possible_truncation,
    reason = "Synthetisches Testbild mit kleinen, bekannten Ganzzahlen"
)]

use std::{fs, path::PathBuf};
use studio_kern::vorschau::{miniatur, schaerfe, vollbild};

const BREITE: u32 = 8256;
const HOEHE: u32 = 5504;

struct Aufraeumen(PathBuf);
impl Drop for Aufraeumen {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Muster mit harten Kanten (Schachbrett 256 px) und Verlauf, 16 Bit je Kanal.
fn pixel(x: u32, y: u32) -> image::Rgb<u16> {
    let feld = ((x / 256) + (y / 256)).is_multiple_of(2);
    let v = if feld { 52_000 } else { 9_000 };
    image::Rgb([v, (x * 7) as u16, (y * 11) as u16])
}

#[test]
fn tiff_mit_45_mp_und_16_bit_in_miniatur_vollbild_und_schaerfe() {
    let wurzel = std::env::temp_dir().join(format!("kern-gross-{}", std::process::id()));
    let _weg = Aufraeumen(wurzel.clone());
    fs::create_dir_all(wurzel.join("cache")).unwrap();
    // Vor allen Bildzugriffen gesetzt; einziger Test dieser Datei.
    std::env::set_var("XDG_CACHE_HOME", wurzel.join("cache"));
    let pfad = wurzel.join("gross-16bit.tiff");
    image::ImageBuffer::from_fn(BREITE, HOEHE, pixel)
        .save(&pfad)
        .unwrap();
    assert!(
        fs::metadata(&pfad).unwrap().len() > 512 << 19,
        "272 MB erwartet"
    );

    let m = miniatur(&pfad, 256).unwrap_or_else(|f| panic!("Miniatur: {f}"));
    assert_eq!((m.breite, m.hoehe), (256, 171));
    // Inhalt kommt an: Schachbrett ergibt helle und dunkle Rotwerte.
    let rot: Vec<u8> = m.rgba.chunks(4).map(|p| p[0]).collect();
    assert!(rot.iter().any(|&r| r > 150) && rot.iter().any(|&r| r < 100));

    let v = vollbild(&pfad).unwrap_or_else(|f| panic!("Vollbild: {f}"));
    assert_eq!((v.breite, v.hoehe), (BREITE, HOEHE));
    let i = (10 * BREITE as usize + 10) * 4;
    // 16 → 8 Bit gerundet: 52 000 / 257 ≈ 202 (Feld 0/0 ist hell).
    assert_eq!(v.rgba[i], 202, "Pixel 10/10");
    drop(v);

    let s = schaerfe(&pfad).unwrap_or_else(|f| panic!("Schärfe: {f}"));
    assert!(s > 0.0, "harte Schachbrettkanten zählen als scharf: {s}");
}
