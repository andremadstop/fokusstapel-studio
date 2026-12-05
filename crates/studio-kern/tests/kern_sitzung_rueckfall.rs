//! Schreibgeschützter Quellordner: Sitzung landet im Rückfall-Arbeitsordner unter
//! `$XDG_DATA_HOME`. Eigene Testdatei mit genau einem Test, weil der Test die
//! Umgebungsvariable setzt und kein anderer Test im selben Prozess parallel liest.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
use studio_kern::sitzung::{rueckfall_ordner, Sitzung};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        // Rechte zurück, sonst lässt sich der Testordner nicht löschen.
        for p in [self.0.join("quelle"), self.0.clone()] {
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn schreibgeschuetzter_ordner_nutzt_rueckfall_und_rundreise_klappt() {
    let wurzel = std::env::temp_dir().join(format!("kern-rueckfall-{}", std::process::id()));
    fs::create_dir_all(&wurzel).unwrap();
    let t = Temp(wurzel.canonicalize().unwrap());
    let quelle = t.0.join("quelle");
    let daten = t.0.join("daten");
    fs::create_dir(&quelle).unwrap();
    fs::create_dir(&daten).unwrap();
    for n in ["f1.png", "f2.png", "f3.png"] {
        image::RgbImage::from_pixel(16, 16, image::Rgb([90, 120, 30]))
            .save(quelle.join(n))
            .unwrap();
    }
    fs::set_permissions(&quelle, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(quelle.join("probe"), "x").is_ok() {
        // Als root greifen Dateirechte nicht; dann ist der Rückfall hier nicht prüfbar.
        eprintln!("Ordner trotz 0555 schreibbar (root?): Rückfalltest übersprungen");
        return;
    }
    // Einziger Test dieses Prozesses, siehe Dateikopf.
    std::env::set_var("XDG_DATA_HOME", &daten);

    let mut s = Sitzung::oeffnen(&quelle).unwrap();
    let erwartet = rueckfall_ordner(&quelle).unwrap();
    assert!(erwartet.starts_with(daten.join("fokusstapel-studio/sitzungen")));
    let hash = erwartet.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(hash.len(), 16);
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(s.arbeitsordner, erwartet);
    assert!(!quelle.join(".fokusstapel-studio").exists());

    s.quellen[2].aktiv = false;
    s.einstellungen.regler.glaettung = 7;
    s.speichern().unwrap();
    assert!(erwartet.join("sitzung.json").is_file());

    let wieder = Sitzung::oeffnen(&quelle).unwrap();
    assert_eq!(wieder, s);
    assert!(!wieder.quellen[2].aktiv);
    assert_eq!(wieder.einstellungen.regler.glaettung, 7);
    let im_quellordner: Vec<_> = fs::read_dir(&quelle)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(im_quellordner.len(), 3, "{im_quellordner:?}");
}
