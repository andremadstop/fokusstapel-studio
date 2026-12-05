//! Wechsel zwischen lokalem und Rückfall-Arbeitsordner: Ergebnisse bleiben auffindbar.
//!
//! Eigene Testdatei mit genau einem Test, weil der Test `XDG_DATA_HOME` setzt und kein
//! anderer Test im selben Prozess parallel liest.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use studio_kern::sitzung::{rueckfall_ordner, Ergebnis, Sitzung};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        // Rechte zurück, sonst lässt sich der Testordner nicht löschen.
        for p in [
            self.0.join("quelle/.fokusstapel-studio"),
            self.0.join("quelle"),
        ] {
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rechte(p: &Path, modus: u32) {
    fs::set_permissions(p, fs::Permissions::from_mode(modus)).unwrap();
}

/// Ergebnis mit echter Bilddatei im Arbeitsordner der Sitzung.
fn ergebnis(s: &Sitzung, nummer: u32) -> Ergebnis {
    let ordner = s.arbeitsordner.join(format!("ergebnisse/{nummer:03}"));
    fs::create_dir_all(&ordner).unwrap();
    fs::write(ordner.join("stapel.tiff"), b"stellvertreter").unwrap();
    fs::write(ordner.join("vorschau.png"), b"stellvertreter").unwrap();
    Ergebnis {
        nummer,
        einstellungen: s.einstellungen.clone(),
        quellen: s.aktive(),
        bild: ordner.join("stapel.tiff"),
        vorschau: ordner.join("vorschau.png"),
        tiefenkarte: None,
        ordner,
        dauer_s: 2.0,
        erstellt: 1_700_000_000,
        favorit: false,
        retuschiert: false,
        hinweise: Vec::new(),
    }
}

fn alle_dateien_da(s: &Sitzung) {
    for e in &s.ergebnisse {
        assert!(
            e.bild.is_file(),
            "Ergebnis {} fehlt: {}",
            e.nummer,
            e.bild.display()
        );
        assert!(e.vorschau.is_file(), "Vorschau {} fehlt", e.nummer);
    }
}

#[test]
fn wechsel_lokal_rueckfall_lokal_behaelt_ergebnisse() {
    let wurzel = std::env::temp_dir().join(format!("kern-wechsel-{}", std::process::id()));
    fs::create_dir_all(&wurzel).unwrap();
    let t = Temp(wurzel.canonicalize().unwrap());
    let quelle = t.0.join("quelle");
    let daten = t.0.join("daten");
    fs::create_dir(&quelle).unwrap();
    fs::create_dir(&daten).unwrap();
    for n in ["w1.png", "w2.png", "w3.png"] {
        image::RgbImage::from_pixel(16, 16, image::Rgb([20, 60, 200]))
            .save(quelle.join(n))
            .unwrap();
    }
    // Einziger Test dieses Prozesses, siehe Dateikopf.
    std::env::set_var("XDG_DATA_HOME", &daten);
    let lokal = quelle.join(".fokusstapel-studio");
    let rueckfall = rueckfall_ordner(&quelle).unwrap();

    // 1. Schreibbar: Sitzung und Ergebnis 1 lokal.
    let mut s = Sitzung::oeffnen(&quelle).unwrap();
    assert_eq!(s.arbeitsordner, lokal);
    s.ergebnisse.push(ergebnis(&s, 1));
    s.speichern().unwrap();
    // Lokale Datei deutlich älter machen, damit die Reihenfolge nicht an der Uhr hängt.
    fs::File::options()
        .write(true)
        .open(lokal.join("sitzung.json"))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_600_000_000))
        .unwrap();

    // 2. Schreibgeschützt (wie ein ro-Mount): Arbeitsordner wird der Rückfallordner,
    //    Ergebnis 1 zeigt weiter auf die lokale Datei.
    rechte(&lokal, 0o555);
    rechte(&quelle, 0o555);
    if fs::write(lokal.join("probe"), "x").is_ok() {
        // Als root greifen Dateirechte nicht; dann ist der Wechsel hier nicht prüfbar.
        eprintln!("Ordner trotz 0555 schreibbar (root?): Wechseltest übersprungen");
        return;
    }
    let mut ro = Sitzung::oeffnen(&quelle).unwrap();
    assert_eq!(ro.arbeitsordner, rueckfall);
    assert_eq!(ro.ergebnisse, s.ergebnisse);
    alle_dateien_da(&ro);
    assert_eq!(ro.naechste_nummer(), 2);
    ro.ergebnisse.push(ergebnis(&ro, 2));
    ro.speichern().unwrap();
    let ro_wieder = Sitzung::oeffnen(&quelle).unwrap();
    assert_eq!(ro_wieder, ro);
    alle_dateien_da(&ro_wieder);

    // 3. Wieder schreibbar: Die jüngere Sitzung im Rückfallordner gilt, beide Ergebnisse
    //    zeigen auf vorhandene Dateien, nichts wird auf den lokalen Ordner umgebogen.
    rechte(&quelle, 0o755);
    rechte(&lokal, 0o755);
    let rw = Sitzung::oeffnen(&quelle).unwrap();
    assert_eq!(rw.ergebnisse.len(), 2);
    alle_dateien_da(&rw);
    assert_eq!(rw.ergebnisse, ro.ergebnisse);
    assert_eq!(
        rw.arbeitsordner, rueckfall,
        "Sitzung bleibt, wo sie zuletzt lag"
    );
    rw.speichern().unwrap();
    alle_dateien_da(&Sitzung::oeffnen(&quelle).unwrap());
}
