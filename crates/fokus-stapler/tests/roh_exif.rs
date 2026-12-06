//! `exif` (nur Metadaten) liefert dieselben Felder wie `befund(…).exif` (dekodiert die
//! Sensordaten). Braucht echte RAW-Dateien, darum ignoriert:
//!
//! ```text
//! FOKUS_RAW_ORDNER=/pfad/zu/raws cargo test --release -p fokus-stapler --test roh_exif -- --ignored
//! ```
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[test]
#[ignore = "braucht echte RAW-Dateien in FOKUS_RAW_ORDNER"]
fn exif_aus_metadaten_gleich_befund() {
    let ordner = std::env::var_os("FOKUS_RAW_ORDNER").expect("FOKUS_RAW_ORDNER fehlt");
    let mut geprueft = 0;
    for eintrag in std::fs::read_dir(ordner).unwrap() {
        let p = eintrag.unwrap().path();
        if !fokus_stapler::reihe::ist_roh(&p) {
            continue;
        }
        // Was `befund` abweist (kein Bayer-Muster), kann nicht gestapelt werden: übergehen.
        let voll = match fokus_stapler::befund(&p) {
            Ok(b) => b.exif,
            Err(e) => {
                eprintln!("übergangen {}: {e}", p.display());
                continue;
            }
        };
        let schnell = fokus_stapler::exif(&p).unwrap();
        assert_eq!(schnell, voll, "{}", p.display());
        geprueft += 1;
    }
    assert!(geprueft > 0, "keine RAW-Datei gefunden");
    eprintln!("{geprueft} RAW-Dateien gleich");
}
