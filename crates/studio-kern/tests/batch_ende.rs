//! Stapelverarbeitung Ende zu Ende: zwei synthetische Reihen mit Methode Pyramide und eine
//! kaputte Reihe; Ergebnis in der Sitzung, Bild im Ziel, Quellen unberührt, Abbruch.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen berechnet.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use studio_kern::{
    batch::{Abarbeitung, Status, Teilung, Warteschlange, Ziel},
    sitzung::{Einstellungen, Format, Sitzung},
    Methode,
};

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "batch-ende-{}-{}",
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

const B: usize = 96;
const H: usize = 72;

fn textur(x: usize, y: usize) -> f32 {
    let (bx, by) = ((x / 2) as u32, (y / 2) as u32);
    let h = bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663);
    (h.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0
}

/// Fokusreihe mit `n` Bildern: Bild k hat den k-ten Spaltenstreifen scharf, Rest flau.
fn reihe(ordner: &Path, n: usize) -> Vec<PathBuf> {
    fs::create_dir_all(ordner).unwrap();
    (0..n)
        .map(|k| {
            let img = image::RgbImage::from_fn(B as u32, H as u32, |x, y| {
                let v = if x as usize * n / B == k {
                    textur(x as usize, y as usize)
                } else {
                    0.5
                };
                let g = (30.0 + 190.0 * v).round() as u8;
                image::Rgb([g, g, g])
            });
            let p = ordner.join(format!("fokus-{}.png", k + 1));
            img.save(&p).unwrap();
            p
        })
        .collect()
}

/// Ordner mit Dateien, die nach Bild aussehen, aber keine sind.
fn kaputt(ordner: &Path) {
    fs::create_dir_all(ordner).unwrap();
    for k in 1..=3 {
        fs::write(ordner.join(format!("kaputt-{k}.png")), b"kein PNG").unwrap();
    }
}

fn einstellungen() -> Einstellungen {
    let mut e = Einstellungen::default();
    e.regler.methode = Methode::Pyramide;
    e.format = Format::Png16;
    e
}

fn inhalt(dateien: &[PathBuf]) -> Vec<Vec<u8>> {
    dateien.iter().map(|p| fs::read(p).unwrap()).collect()
}

#[test]
fn zwei_reihen_fertig_eine_kaputt() {
    let t = Temp::neu();
    let eins = reihe(&t.0.join("eins"), 4);
    kaputt(&t.0.join("kaputt"));
    let zwei = reihe(&t.0.join("zwei"), 3);
    let vorher = (inhalt(&eins), inhalt(&zwei));
    let ziel = t.0.join("ziel");

    let mut w = Warteschlange::neu(einstellungen());
    w.ziel = Ziel::Ordner(ziel.clone());
    for o in ["eins", "kaputt", "zwei"] {
        assert_eq!(w.ordner_hinzufuegen(&t.0.join(o), Teilung::Keine), 1);
    }
    let mut meldungen = Vec::new();
    w.abarbeiten(&AtomicBool::new(false), |i, s| {
        meldungen.push((i, s.clone()));
    });

    let Status::Fertig { datei, nummer, .. } = &w.reihen[0].status else {
        panic!("{:?}", w.reihen[0].status)
    };
    assert_eq!(*nummer, 1);
    assert_eq!(*datei, ziel.join("eins_pyramide-8-4.png"));
    let bild = image::open(datei).unwrap();
    assert!(matches!(bild, image::DynamicImage::ImageRgb16(_)));
    let Status::Fehler(text) = &w.reihen[1].status else {
        panic!("{:?}", w.reihen[1].status)
    };
    assert!(text.len() > 3, "{text}");
    assert!(
        matches!(&w.reihen[2].status, Status::Fertig { datei, .. } if *datei == ziel.join("zwei_pyramide-8-4.png")),
        "Fehler einer Reihe hält die Schlange nicht an: {:?}",
        w.reihen[2].status
    );
    // Jede Reihe meldet Start und Ende, in Reihenfolge.
    let enden: Vec<usize> = meldungen
        .iter()
        .filter(|(_, s)| s.beendet())
        .map(|(i, _)| *i)
        .collect();
    assert_eq!(enden, vec![0, 1, 2]);
    assert!((w.gesamt(&[0, 1, 2]) - 1.0).abs() < 1e-6);

    // Ergebnis steht in der Sitzung der Reihe; deren eigene Einstellungen bleiben.
    let s = Sitzung::oeffnen(&t.0.join("eins")).unwrap();
    assert_eq!(s.ergebnisse.len(), 1);
    assert_eq!(
        s.ergebnisse[0].einstellungen.regler.methode,
        Methode::Pyramide
    );
    assert_eq!(s.ergebnisse[0].einstellungen.format, Format::Png16);
    assert_eq!(s.einstellungen, Einstellungen::default());
    assert!(s.ergebnisse[0].bild.is_file());
    // Quellbilder unverändert.
    assert_eq!((inhalt(&eins), inhalt(&zwei)), vorher);

    // Neuer Start: nur nicht fertige Reihen; die kaputte scheitert wieder.
    assert_eq!(w.offene(), vec![1]);
    // Alle zurück auf „wartet“: zweiter Lauf überschreibt nichts, Name mit Zähler.
    for r in &mut w.reihen {
        r.status = Status::Wartet;
    }
    w.abarbeiten(&AtomicBool::new(false), |_, _| {});
    assert!(
        matches!(&w.reihen[0].status, Status::Fertig { datei, nummer: 2, .. } if *datei == ziel.join("eins_pyramide-8-4-2.png")),
        "{:?}",
        w.reihen[0].status
    );
    assert!(ziel.join("eins_pyramide-8-4.png").is_file());
}

#[test]
fn ziel_arbeitsordner_und_geteilter_ordner() {
    let t = Temp::neu();
    let quelle = t.0.join("serie");
    reihe(&quelle, 4);
    let mut w = Warteschlange::neu(einstellungen());
    assert_eq!(w.ordner_hinzufuegen(&quelle, Teilung::Anzahl { n: 2 }), 2);
    w.abarbeiten(&AtomicBool::new(false), |_, _| {});
    for (i, r) in w.reihen.iter().enumerate() {
        let Status::Fertig { datei, .. } = &r.status else {
            panic!("{:?}", r.status)
        };
        assert_eq!(
            datei.file_name().unwrap().to_string_lossy(),
            format!("serie-0{}_pyramide-8-4.png", i + 1)
        );
        // Neben die Quelle in den Arbeitsordner, nicht in den Quellordner selbst.
        assert!(
            datei.starts_with(quelle.join(".fokusstapel-studio")),
            "{datei:?}"
        );
    }
}

#[test]
fn abbruch_beendet_die_schlange_und_laesst_den_rest_warten() {
    let t = Temp::neu();
    for o in ["a", "b", "c"] {
        reihe(&t.0.join(o), 4);
    }
    let mut w = Warteschlange::neu(einstellungen());
    w.ziel = Ziel::Ordner(t.0.join("ziel"));
    for o in ["a", "b", "c"] {
        w.ordner_hinzufuegen(&t.0.join(o), Teilung::Keine);
    }
    // Abbruch vor dem Start: nichts läuft an.
    w.abarbeiten(&AtomicBool::new(true), |_, _| panic!("darf nicht melden"));
    assert!(w.reihen.iter().all(|r| r.status == Status::Wartet));

    // Abbruch, während die erste Reihe läuft: gesetzt bei ihrer ersten Meldung, also
    // bevor ihr Renderlauf startet. Der Lauf sieht den Abbruch bei der ersten Abfrage
    // (Lauf::abbrechen → KernFehler::Abgebrochen) und räumt seinen Ordner weg.
    let abbruch = AtomicBool::new(false);
    w.abarbeiten(&abbruch, |i, st| {
        assert_eq!(i, 0, "nach dem Abbruch startet keine weitere Reihe");
        if matches!(st, Status::Laeuft { .. }) {
            abbruch.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(w.reihen[0].status, Status::Abgebrochen);
    assert_eq!(w.reihen[1].status, Status::Wartet);
    assert_eq!(w.reihen[2].status, Status::Wartet);
    let s = Sitzung::oeffnen(&t.0.join("a")).unwrap();
    assert_eq!(s.ergebnisse.len(), 0);
    let ergebnisse = s.arbeitsordner.join("ergebnisse");
    assert!(
        !ergebnisse.exists() || fs::read_dir(&ergebnisse).unwrap().next().is_none(),
        "abgebrochener Lauf hinterlässt keinen Ergebnisordner"
    );
    assert!(!t.0.join("ziel/a_pyramide-8-4.png").exists());
    assert_eq!(w.offene(), vec![0, 1, 2]);

    // Dasselbe im Hintergrund (Zeitpunkt des Abbruchs hier nicht festgelegt).
    for r in &mut w.reihen {
        r.status = Status::Wartet;
    }
    let a = Abarbeitung::starten(&w).unwrap();
    assert_eq!(a.auswahl(), &[0, 1, 2]);
    a.abbrechen();
    assert!(a.bricht_ab());
    let start = Instant::now();
    while !a.fertig() {
        assert!(start.elapsed() < Duration::from_secs(120), "hängt");
        std::thread::sleep(Duration::from_millis(5));
    }
    let st = a.warten();
    assert_eq!(st.len(), 3);
    // Höchstens die erste Reihe ist angelaufen (und dann abgebrochen oder schon fertig).
    assert!(
        matches!(
            st[0],
            Status::Abgebrochen | Status::Wartet | Status::Fertig { .. }
        ),
        "{:?}",
        st[0]
    );
    assert_eq!(st[1..], [Status::Wartet, Status::Wartet]);
    assert!(!t.0.join("ziel/b_pyramide-8-4.png").exists());
}

#[test]
fn abarbeitung_im_hintergrund_meldet_fortschritt() {
    let t = Temp::neu();
    reihe(&t.0.join("a"), 3);
    let mut w = Warteschlange::neu(einstellungen());
    w.ziel = Ziel::Ordner(t.0.join("ziel"));
    w.ordner_hinzufuegen(&t.0.join("a"), Teilung::Keine);
    w.ordner_hinzufuegen(&t.0.join("fehlt"), Teilung::Keine);
    let a = Abarbeitung::starten(&w).unwrap();
    let start = Instant::now();
    let mut letzter = 0.0;
    while !a.fertig() {
        let g = a.gesamt();
        assert!(g >= letzter - 1e-6 && g <= 1.0, "{g} nach {letzter}");
        letzter = g;
        assert!(start.elapsed() < Duration::from_secs(300), "hängt");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!((a.gesamt() - 1.0).abs() < 1e-6);
    let st = a.warten();
    assert!(matches!(st[0], Status::Fertig { .. }), "{:?}", st[0]);
    assert!(
        matches!(&st[1], Status::Fehler(t) if t.contains("fehlt")),
        "{:?}",
        st[1]
    );
    // Die Abarbeitung rechnet auf einer Kopie; `w` selbst bleibt unverändert.
    assert_eq!(w.offene(), vec![0, 1]);
    let leer = Warteschlange::neu(einstellungen());
    assert!(Abarbeitung::starten(&leer).is_err());
}

/// Einstellungen aus dem Fenster, die während des Rechnens gespeichert werden, überlebt
/// das Eintragen des Ergebnisses (Sitzung wird vor dem Speichern frisch geladen).
#[test]
fn aenderung_waehrend_des_rechnens_geht_nicht_verloren() {
    let t = Temp::neu();
    let a = t.0.join("a");
    reihe(&a, 3);
    let mut w = Warteschlange::neu(einstellungen());
    w.ziel = Ziel::Ordner(t.0.join("ziel"));
    w.ordner_hinzufuegen(&a, Teilung::Keine);
    let mut meldung = 0;
    w.abarbeiten(&AtomicBool::new(false), |_, st| {
        meldung += 1;
        // Meldung 1 kommt vor dem Öffnen der Sitzung, Meldung 2 aus dem Renderlauf.
        if meldung == 2 {
            assert!(matches!(st, Status::Laeuft { .. }), "{st:?}");
            let mut s = Sitzung::oeffnen(&a).unwrap();
            s.einstellungen.regler.radius = 17;
            s.quellen[1].aktiv = false;
            s.speichern().unwrap();
        }
    });
    let Status::Fertig {
        nummer,
        arbeitsordner,
        ergebnis,
        ..
    } = &w.reihen[0].status
    else {
        panic!("{:?}", w.reihen[0].status)
    };
    let s = Sitzung::oeffnen(&a).unwrap();
    assert_eq!(
        s.einstellungen.regler.radius, 17,
        "Änderung aus dem Fenster"
    );
    assert!(!s.quellen[1].aktiv);
    assert_eq!(s.ergebnisse.len(), 1);
    assert_eq!(s.ergebnisse[0].nummer, *nummer);
    assert_eq!(**ergebnis, s.ergebnisse[0]);
    assert_eq!(*arbeitsordner, s.arbeitsordner);
    // Gerechnet wurde mit allen drei Bildern (Stand beim Start der Reihe).
    assert_eq!(ergebnis.quellen.len(), 3);
}

#[cfg(unix)]
fn schreibrecht(ordner: &Path, schreiben: bool) {
    use std::os::unix::fs::PermissionsExt;
    let modus = if schreiben { 0o755 } else { 0o555 };
    fs::set_permissions(ordner, fs::Permissions::from_mode(modus)).unwrap();
}

/// Ziel ohne Schreibrecht: scheitert vor dem Rechnen, nichts in der Sitzung; nach dem
/// Korrigieren entsteht genau ein Ergebnis (Nummer 1, keine Dublette).
#[cfg(unix)]
#[test]
fn ziel_ohne_schreibrecht_scheitert_vor_dem_rechnen() {
    let t = Temp::neu();
    let a = t.0.join("a");
    reihe(&a, 3);
    let ziel = t.0.join("ziel");
    fs::create_dir_all(&ziel).unwrap();
    schreibrecht(&ziel, false);
    if fs::write(ziel.join("probe"), b"").is_ok() {
        // Mit Root-Rechten greift das Schreibrecht nicht; dann ist hier nichts zu prüfen.
        schreibrecht(&ziel, true);
        return;
    }
    let mut w = Warteschlange::neu(einstellungen());
    w.ziel = Ziel::Ordner(ziel.clone());
    w.ordner_hinzufuegen(&a, Teilung::Keine);
    let mut gerechnet = false;
    w.abarbeiten(&AtomicBool::new(false), |_, st| {
        gerechnet |= matches!(st, Status::Laeuft { anteil, .. } if *anteil > 0.0);
    });
    assert!(
        matches!(&w.reihen[0].status, Status::Fehler(t) if t.contains("nicht beschreibbar")),
        "{:?}",
        w.reihen[0].status
    );
    assert!(!gerechnet, "Schreibrecht wird vor dem Rechnen geprüft");
    let s = Sitzung::oeffnen(&a).unwrap();
    assert_eq!(s.ergebnisse.len(), 0);
    assert!(!s.arbeitsordner.join("ergebnisse/001").exists());

    schreibrecht(&ziel, true);
    w.abarbeiten(&AtomicBool::new(false), |_, _| {});
    assert!(
        matches!(&w.reihen[0].status, Status::Fertig { nummer: 1, .. }),
        "{:?}",
        w.reihen[0].status
    );
    assert_eq!(Sitzung::oeffnen(&a).unwrap().ergebnisse.len(), 1);
}

/// Export scheitert nach dem Rechnen (Ziel verliert das Schreibrecht): Der frische
/// Ergebnisordner kommt wieder weg, die Sitzung bekommt nichts, ein neuer Versuch
/// legt kein zweites Ergebnis an.
#[cfg(unix)]
#[test]
fn gescheiterter_export_hinterlaesst_kein_ergebnis() {
    let t = Temp::neu();
    let a = t.0.join("a");
    reihe(&a, 3);
    let ziel = t.0.join("ziel");
    let mut w = Warteschlange::neu(einstellungen());
    w.ziel = Ziel::Ordner(ziel.clone());
    w.ordner_hinzufuegen(&a, Teilung::Keine);
    let mut meldung = 0;
    w.abarbeiten(&AtomicBool::new(false), |_, _| {
        meldung += 1;
        if meldung == 2 {
            // Schreibprobe ist bestanden, der Renderlauf läuft.
            schreibrecht(&ziel, false);
        }
    });
    schreibrecht(&ziel, true);
    if matches!(w.reihen[0].status, Status::Fertig { .. }) {
        // Mit Root-Rechten greift das Schreibrecht nicht; dann ist hier nichts zu prüfen.
        return;
    }
    assert!(
        matches!(w.reihen[0].status, Status::Fehler(_)),
        "{:?}",
        w.reihen[0].status
    );
    let s = Sitzung::oeffnen(&a).unwrap();
    assert_eq!(s.ergebnisse.len(), 0);
    assert!(!s.arbeitsordner.join("ergebnisse/001").exists());
    w.abarbeiten(&AtomicBool::new(false), |_, _| {});
    assert!(
        matches!(&w.reihen[0].status, Status::Fertig { nummer: 1, .. }),
        "{:?}",
        w.reihen[0].status
    );
    assert_eq!(Sitzung::oeffnen(&a).unwrap().ergebnisse.len(), 1);
}

/// Geteilte Reihe mit Rest von einem Bild: keine Reihe aus einem Bild, alles fertig.
#[test]
fn anzahl_mit_rest_eins_rechnet_alle_reihen() {
    let t = Temp::neu();
    let a = t.0.join("serie");
    reihe(&a, 3);
    let mut w = Warteschlange::neu(einstellungen());
    w.ziel = Ziel::Ordner(t.0.join("ziel"));
    assert_eq!(w.ordner_hinzufuegen(&a, Teilung::Anzahl { n: 2 }), 1);
    w.abarbeiten(&AtomicBool::new(false), |_, _| {});
    assert!(
        matches!(&w.reihen[0].status, Status::Fertig { ergebnis, .. } if ergebnis.quellen.len() == 3),
        "{:?}",
        w.reihen[0].status
    );
    // Eine Ordnerreihe mit nur einem Bild scheitert mit Klartext ohne Fenster-Wortlaut.
    let einzeln = t.0.join("einzeln");
    reihe(&einzeln, 1);
    w.ordner_hinzufuegen(&einzeln, Teilung::Keine);
    w.abarbeiten(&AtomicBool::new(false), |_, _| {});
    let Status::Fehler(text) = &w.reihen[1].status else {
        panic!("{:?}", w.reihen[1].status)
    };
    assert!(text.contains("mindestens zwei"), "{text}");
    assert!(!text.contains("anhaken"), "{text}");
}
