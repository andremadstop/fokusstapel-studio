//! Teilen einer Bildliste nach Zeitabstand und Bildzahl, Grenzfälle, Warteschlange anlegen.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime},
};
use studio_kern::{
    batch::{aufteilen, freier_pfad, teilen, Aufteilung, Quelle, Status, Teilung, Warteschlange},
    sitzung::{Einstellungen, Quellbild},
};

fn q(name: &str, zeit: Option<i64>) -> Quellbild {
    Quellbild {
        pfad: PathBuf::from(format!("/synthetisch/{name}.tif")),
        aktiv: true,
        schaerfe: None,
        zeit,
    }
}

fn namen(r: &[Vec<PathBuf>]) -> Vec<Vec<String>> {
    r.iter()
        .map(|t| {
            t.iter()
                .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
                .collect()
        })
        .collect()
}

#[test]
fn leere_liste_ergibt_keine_reihe() {
    for t in [
        Teilung::Keine,
        Teilung::Zeit { sekunden: 5 },
        Teilung::Anzahl { n: 3 },
    ] {
        assert!(teilen(&[], t).is_empty(), "{t:?}");
    }
    // Nur abgehakte Bilder: ebenfalls leer.
    let mut a = q("a", Some(1));
    a.aktiv = false;
    assert_eq!(teilen(&[a], Teilung::Keine), Vec::<Vec<PathBuf>>::new());
}

#[test]
fn zeit_teilt_bei_abstand_ueber_der_schwelle() {
    let l = [
        q("a", Some(100)),
        q("b", Some(102)),
        q("c", Some(107)), // Abstand 5 = Schwelle: bleibt
        q("d", Some(113)), // Abstand 6 > 5: neue Reihe
        q("e", Some(113)),
        q("f", Some(200)),
    ];
    let a = aufteilen(&l, Teilung::Zeit { sekunden: 5 });
    assert_eq!(namen(&a.reihen), vec![vec!["a", "b", "c"], vec!["d", "e"]]);
    // „f“ steht allein: keine Reihe, sondern übersprungen.
    assert_eq!(namen(&[a.einzeln]), vec![vec!["f"]]);
    // Schwelle 0: jede echte Zeitdifferenz teilt, gleiche Zeiten nicht.
    let a = aufteilen(&l, Teilung::Zeit { sekunden: 0 });
    assert_eq!(namen(&a.reihen), vec![vec!["d", "e"]]);
    assert_eq!(namen(&[a.einzeln]), vec![vec!["a", "b", "c", "f"]]);
}

#[test]
fn geteilte_reihen_haben_mindestens_zwei_bilder() {
    // Testbild zwischen zwei Serien.
    let l = [
        q("a1", Some(0)),
        q("a2", Some(1)),
        q("test", Some(60)),
        q("b1", Some(120)),
        q("b2", Some(121)),
    ];
    let a = aufteilen(&l, Teilung::Zeit { sekunden: 10 });
    assert_eq!(namen(&a.reihen), vec![vec!["a1", "a2"], vec!["b1", "b2"]]);
    assert_eq!(namen(&[a.einzeln]), vec![vec!["test"]]);
    // Alles einzeln: Teilen ist nicht begründbar, eine Reihe.
    let l = [q("x", Some(0)), q("y", Some(100)), q("z", Some(200))];
    let a = aufteilen(&l, Teilung::Zeit { sekunden: 10 });
    assert_eq!(namen(&a.reihen), vec![vec!["x", "y", "z"]]);
    assert_eq!(a.einzeln, Vec::<PathBuf>::new());
    // Ein einziges Bild: eine Reihe (scheitert erst beim Rechnen mit klarer Meldung).
    let a = aufteilen(&l[..1], Teilung::Zeit { sekunden: 10 });
    assert_eq!(namen(&a.reihen), vec![vec!["x"]]);
    // Für alle Teilungen und Längen: jede Reihe aus echtem Teilen hat ≥ 2 Bilder.
    for laenge in 2_u8..12 {
        let l: Vec<_> = (0..laenge)
            .map(|i| q(&format!("b{i}"), Some(i64::from(i) * i64::from(i))))
            .collect();
        for t in [
            Teilung::Anzahl { n: 2 },
            Teilung::Anzahl { n: 3 },
            Teilung::Anzahl { n: 5 },
            Teilung::Zeit { sekunden: 3 },
            Teilung::Zeit { sekunden: 8 },
        ] {
            let Aufteilung { reihen, einzeln } = aufteilen(&l, t);
            assert!(
                reihen.iter().all(|r| r.len() >= 2),
                "{laenge} {t:?} {reihen:?}"
            );
            let gezaehlt: usize = reihen.iter().map(Vec::len).sum::<usize>() + einzeln.len();
            assert_eq!(gezaehlt, usize::from(laenge), "kein Bild geht verloren");
        }
    }
}

#[test]
fn gleiche_zeiten_bleiben_eine_reihe() {
    let l: Vec<_> = (0..6).map(|i| q(&format!("b{i}"), Some(42))).collect();
    let r = teilen(&l, Teilung::Zeit { sekunden: 0 });
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].len(), 6);
}

#[test]
fn rueckwaerts_springende_zeit_teilt_nicht() {
    let l = [
        q("a", Some(100)),
        q("b", Some(10)),
        q("c", Some(12)),
        q("d", Some(13)),
    ];
    let r = teilen(&l, Teilung::Zeit { sekunden: 1 });
    assert_eq!(namen(&r), vec![vec!["a", "b"], vec!["c", "d"]]);
}

#[test]
fn fehlende_zeit_ohne_datei_ergibt_eine_reihe() {
    // Datei gibt es nicht, also auch keine Dateizeit: keine Grenze begründbar.
    let l = [q("a", Some(0)), q("fehlt", None), q("c", Some(10_000))];
    let r = teilen(&l, Teilung::Zeit { sekunden: 1 });
    assert_eq!(namen(&r), vec![vec!["a", "fehlt", "c"]]);
}

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "batch-teilen-{}-{}",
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

/// Datei mit gesetzter Änderungszeit (Sekunden seit 1970); kein EXIF.
fn datei_mit_zeit(ordner: &std::path::Path, name: &str, sekunden: u64) -> PathBuf {
    let p = ordner.join(name);
    fs::write(&p, b"kein Bild").unwrap();
    let f = fs::File::options().write(true).open(&p).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(sekunden))
        .unwrap();
    p
}

#[test]
fn fehlende_zeit_nimmt_die_dateizeit() {
    let t = Temp::neu();
    let l: Vec<Quellbild> = [("a.tif", 1_000), ("b.tif", 1_002), ("c.tif", 1_100)]
        .into_iter()
        .map(|(name, zeit)| datei_mit_zeit(&t.0, name, zeit))
        .map(|pfad| Quellbild {
            pfad,
            aktiv: true,
            schaerfe: None,
            zeit: None,
        })
        .collect();
    let a = aufteilen(&l, Teilung::Zeit { sekunden: 10 });
    assert_eq!(namen(&a.reihen), vec![vec!["a", "b"]]);
    assert_eq!(namen(&[a.einzeln]), vec![vec!["c"]]);
}

#[test]
fn anzahl_teilt_in_feste_stuecke() {
    let l: Vec<_> = (0..7).map(|i| q(&format!("b{i}"), None)).collect();
    let r = teilen(&l, Teilung::Anzahl { n: 3 });
    assert_eq!(
        r.iter().map(Vec::len).collect::<Vec<_>>(),
        vec![3, 4],
        "ein Rest von einem Bild kommt zur vorigen Reihe"
    );
    assert_eq!(namen(&r)[1], vec!["b3", "b4", "b5", "b6"]);
    // Rest von zwei Bildern bleibt eine eigene Reihe.
    let r = teilen(&l, Teilung::Anzahl { n: 5 });
    assert_eq!(r.iter().map(Vec::len).collect::<Vec<_>>(), vec![5, 2]);
    assert_eq!(teilen(&l, Teilung::Anzahl { n: 7 }).len(), 1);
    assert_eq!(teilen(&l, Teilung::Anzahl { n: 100 }).len(), 1);
    assert_eq!(
        teilen(&l, Teilung::Anzahl { n: 0 }).len(),
        1,
        "0 teilt nicht"
    );
    assert_eq!(
        teilen(&l, Teilung::Anzahl { n: 1 }).len(),
        1,
        "1 teilt nicht (Reihen aus einem Bild lassen sich nicht stapeln)"
    );
}

#[test]
fn abgehakte_bilder_fallen_beim_teilen_weg() {
    let mut l: Vec<_> = (0..4).map(|i| q(&format!("b{i}"), None)).collect();
    l[1].aktiv = false;
    let r = teilen(&l, Teilung::Anzahl { n: 2 });
    assert_eq!(namen(&r), vec![vec!["b0", "b2", "b3"]]);
}

#[test]
fn warteschlange_benennt_geteilte_reihen() {
    let t = Temp::neu();
    let dateien: Vec<PathBuf> = (0..5)
        .map(|i| datei_mit_zeit(&t.0, &format!("f{i}.tif"), 10 * i))
        .collect();
    let mut w = Warteschlange::neu(Einstellungen::default());
    assert_eq!(w.dateien_hinzufuegen(&dateien, Teilung::Anzahl { n: 2 }), 2);
    let erwartet = t.0.file_name().unwrap().to_string_lossy().into_owned();
    let namen: Vec<_> = w.reihen.iter().map(|r| r.name.clone()).collect();
    assert_eq!(
        namen,
        vec![format!("{erwartet}-01"), format!("{erwartet}-02")]
    );
    assert!(w.reihen.iter().all(|r| r.status == Status::Wartet));
    assert_eq!(w.reihen[1].quelle, Quelle::Dateien(dateien[2..].to_vec()));
    // Ungeteilt: eine Reihe mit allen Dateien.
    assert_eq!(w.dateien_hinzufuegen(&dateien, Teilung::Keine), 1);
    assert_eq!(w.reihen[2].name, erwartet);
    assert_eq!(w.dateien_hinzufuegen(&[], Teilung::Keine), 0);
    // Ordner ohne Teilung: unverändert als Ordner, auch wenn er (noch) fehlt.
    let fehlt = t.0.join("gibt-es-nicht");
    assert_eq!(
        w.ordner_hinzufuegen(&fehlt, Teilung::Zeit { sekunden: 1 }),
        1
    );
    assert_eq!(w.reihen[3].quelle, Quelle::Ordner(fehlt));
    assert_eq!(w.offene(), vec![0, 1, 2, 3]);
    assert_eq!(w.uebersprungen, Vec::<PathBuf>::new());
    assert!(w.gesamt(&w.offene()).abs() < 1e-6);
    assert!((w.gesamt(&[]) - 1.0).abs() < 1e-6);
}

#[test]
fn freier_pfad_zaehlt_hoch_und_ueberschreibt_nie() {
    let t = Temp::neu();
    assert_eq!(
        freier_pfad(&t.0, "x_pyramide-8-4.tiff"),
        t.0.join("x_pyramide-8-4.tiff")
    );
    fs::write(t.0.join("x_pyramide-8-4.tiff"), b"alt").unwrap();
    assert_eq!(
        freier_pfad(&t.0, "x_pyramide-8-4.tiff"),
        t.0.join("x_pyramide-8-4-2.tiff")
    );
    fs::write(t.0.join("x_pyramide-8-4-2.tiff"), b"alt").unwrap();
    assert_eq!(
        freier_pfad(&t.0, "x_pyramide-8-4.tiff"),
        t.0.join("x_pyramide-8-4-3.tiff")
    );
    assert_eq!(freier_pfad(&t.0, "ohne"), t.0.join("ohne"));
}

#[test]
fn ordner_mit_testbild_laesst_das_testbild_draussen() {
    let t = Temp::neu();
    let serie = t.0.join("serie");
    fs::create_dir_all(&serie).unwrap();
    let bilder: Vec<PathBuf> = (0..4)
        .map(|i| datei_mit_zeit(&serie, &format!("s{i}.tif"), 1_000 + i))
        .collect();
    let test = datei_mit_zeit(&serie, "z-test.tif", 5_000);
    let mut w = Warteschlange::neu(Einstellungen::default());
    // Eine Reihe bleibt übrig; trotzdem nicht der ganze Ordner, sonst wäre das Testbild
    // wieder dabei.
    assert_eq!(
        w.ordner_hinzufuegen(&serie, Teilung::Zeit { sekunden: 10 }),
        1
    );
    assert_eq!(w.reihen[0].name, "serie");
    assert_eq!(w.reihen[0].quelle, Quelle::Dateien(bilder));
    assert_eq!(w.uebersprungen, vec![test]);
    // Ohne allein stehende Aufnahme und ohne Grenze: der Ordner selbst.
    assert_eq!(w.ordner_hinzufuegen(&serie, Teilung::Anzahl { n: 50 }), 1);
    assert_eq!(w.reihen[1].quelle, Quelle::Ordner(serie));
    assert_eq!(w.uebersprungen.len(), 1);
}
