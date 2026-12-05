//! Sitzung: Öffnen, Sortieren, Abgleich, Speichern/Laden-Rundreise, Aufnahmezeit.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use studio_kern::{
    sitzung::{Ergebnis, Sitzung},
    KernFehler, Methode,
};

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "kern-sitzung-{}-{}",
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

/// Kleines Rauschbild als PNG/JPEG/TIFF (Format aus der Endung).
fn bild(pfad: &Path) {
    let img = image::RgbImage::from_fn(32, 24, |x, y| {
        let v = u8::try_from((x * 73 + y * 151 + x * y * 7) % 256).unwrap();
        image::Rgb([v, v / 2, 255 - v])
    });
    img.save(pfad).unwrap();
}

fn namen(s: &Sitzung) -> Vec<String> {
    s.quellen
        .iter()
        .map(|q| q.pfad.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn ergebnis_fuer(s: &Sitzung) -> Ergebnis {
    let ordner = s.arbeitsordner.join("ergebnisse/001");
    Ergebnis {
        nummer: 1,
        einstellungen: s.einstellungen.clone(),
        quellen: s.aktive(),
        bild: ordner.join("stapel.tiff"),
        vorschau: ordner.join("vorschau.png"),
        tiefenkarte: None,
        ordner,
        dauer_s: 1.5,
        erstellt: 1_700_000_000,
        favorit: true,
        retuschiert: false,
        hinweise: Vec::new(),
    }
}

#[test]
fn oeffnen_sortiert_natuerlich_und_filtert() {
    let t = Temp::neu();
    for n in [
        "bild-10.png",
        "bild-2.png",
        "bild-1.png",
        "Bild-3.JPG",
        ".versteckt.png",
    ] {
        bild(&t.0.join(n));
    }
    fs::write(t.0.join("notiz.txt"), "kein Bild").unwrap();
    fs::create_dir(t.0.join("unterordner.png")).unwrap();
    let s = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(
        namen(&s),
        ["bild-1.png", "bild-2.png", "Bild-3.JPG", "bild-10.png"]
    );
    assert!(s.quellen.iter().all(|q| q.aktiv && q.schaerfe.is_none()));
    assert!(s.quellen.iter().all(|q| q.zeit.is_some()));
    assert_eq!(s.ordner, t.0);
    assert_eq!(s.arbeitsordner, t.0.join(".fokusstapel-studio"));
    assert_eq!(s.einstellungen.regler.methode, Methode::Pyramide);
    assert_eq!(s.ergebnisse, []);
}

#[test]
fn rundreise_abgleich_und_quellen_unveraendert() {
    let t = Temp::neu();
    for n in ["a1.png", "a2.png", "a3.png", "a10.png"] {
        bild(&t.0.join(n));
    }
    let vorher: Vec<_> = ["a1.png", "a2.png", "a3.png", "a10.png"]
        .iter()
        .map(|n| fs::read(t.0.join(n)).unwrap())
        .collect();

    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    s.quellen[1].aktiv = false;
    s.quellen[2].schaerfe = Some(0.25);
    s.einstellungen.regler.radius = 12;
    s.einstellungen.belichtung_ev = -0.5;
    s.ergebnisse.push(ergebnis_fuer(&s));
    s.speichern().unwrap();

    // Atomar: nur die fertige Datei, keine temporären Reste.
    let dateien: Vec<_> = fs::read_dir(&s.arbeitsordner)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(dateien, ["sitzung.json"]);

    // Unverändert wieder öffnen: exakt dieselbe Sitzung.
    let gleich = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(gleich, s);

    // Quellbilder byte-gleich.
    for (n, b) in ["a1.png", "a2.png", "a3.png", "a10.png"]
        .iter()
        .zip(&vorher)
    {
        assert_eq!(&fs::read(t.0.join(n)).unwrap(), b, "{n} verändert");
    }

    // Abgleich: a1 verschwindet, a5 kommt dazu.
    fs::remove_file(t.0.join("a1.png")).unwrap();
    bild(&t.0.join("a5.png"));
    let neu = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(namen(&neu), ["a2.png", "a3.png", "a5.png", "a10.png"]);
    let aktiv: Vec<_> = neu.quellen.iter().map(|q| q.aktiv).collect();
    assert_eq!(aktiv, [false, true, true, true]);
    assert_eq!(neu.quellen[1].schaerfe, Some(0.25));
    assert_eq!(neu.quellen[2].schaerfe, None);
    assert_eq!(neu.einstellungen, s.einstellungen);
    assert_eq!(neu.ergebnisse, s.ergebnisse);
    assert_eq!(neu.naechste_nummer(), 2);
}

#[test]
fn verschobener_ordner_behaelt_haken_und_ergebnisse() {
    let t = Temp::neu();
    let alt = t.0.join("alt");
    fs::create_dir(&alt).unwrap();
    for n in ["x1.tif", "x2.tif"] {
        bild(&alt.join(n));
    }
    let mut s = Sitzung::oeffnen(&alt).unwrap();
    s.quellen[0].aktiv = false;
    s.ergebnisse.push(ergebnis_fuer(&s));
    s.speichern().unwrap();

    let neu_ort = t.0.join("neu");
    fs::rename(&alt, &neu_ort).unwrap();
    let n = Sitzung::oeffnen(&neu_ort).unwrap();
    assert_eq!(n.ordner, neu_ort);
    assert!(!n.quellen[0].aktiv);
    assert!(n.quellen[1].aktiv);
    let e = &n.ergebnisse[0];
    assert_eq!(e.ordner, neu_ort.join(".fokusstapel-studio/ergebnisse/001"));
    assert_eq!(e.bild, e.ordner.join("stapel.tiff"));
    assert_eq!(e.quellen, [neu_ort.join("x2.tif")]);
}

#[test]
fn fehlende_und_leere_ordner_melden_fehler() {
    let t = Temp::neu();
    assert!(matches!(
        Sitzung::oeffnen(&t.0.join("gibt-es-nicht")),
        Err(KernFehler::Eingabe(_))
    ));
    assert!(matches!(
        Sitzung::oeffnen(&t.0),
        Err(KernFehler::Eingabe(_))
    ));
    fs::write(t.0.join("liesmich.txt"), "x").unwrap();
    assert!(matches!(
        Sitzung::oeffnen(&t.0),
        Err(KernFehler::Eingabe(_))
    ));
    assert!(matches!(
        Sitzung::oeffnen(&t.0.join("liesmich.txt")),
        Err(KernFehler::Eingabe(_))
    ));
    assert!(matches!(
        Sitzung::aus_dateien(&[]),
        Err(KernFehler::Eingabe(_))
    ));
    assert!(matches!(
        Sitzung::aus_dateien(&[t.0.join("liesmich.txt")]),
        Err(KernFehler::Eingabe(_))
    ));
}

#[test]
fn dateiliste_und_einzelner_ordner() {
    let t = Temp::neu();
    for n in ["c12.png", "c3.jpeg", "c7.png"] {
        bild(&t.0.join(n));
    }
    fs::write(t.0.join("d.txt"), "x").unwrap();
    let s = Sitzung::aus_dateien(&[
        t.0.join("c12.png"),
        t.0.join("d.txt"),
        t.0.join("c3.jpeg"),
        t.0.join("c3.jpeg"),
    ])
    .unwrap();
    assert_eq!(namen(&s), ["c3.jpeg", "c12.png"]);
    assert_eq!(s.ordner, t.0);
    let ordner = Sitzung::aus_dateien(std::slice::from_ref(&t.0)).unwrap();
    assert_eq!(namen(&ordner), ["c3.jpeg", "c7.png", "c12.png"]);
}

#[test]
fn beschaedigte_sitzung_wird_gesichert_und_neu_begonnen() {
    let t = Temp::neu();
    bild(&t.0.join("q1.png"));
    bild(&t.0.join("q2.png"));
    let a = t.0.join(".fokusstapel-studio");
    fs::create_dir(&a).unwrap();
    fs::write(a.join("sitzung.json"), "{ kaputt").unwrap();
    let s = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(s.quellen.len(), 2);
    let sicherungen = fs::read_dir(&a)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("sitzung.defekt-")
        })
        .count();
    assert_eq!(sicherungen, 1);
}

/// EXIF-APP1-Block mit `DateTimeOriginal` und `OffsetTimeOriginal` (Big-Endian-TIFF).
fn exif_app1(datum: &str, versatz: &str) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(b"MM\0\x2a\0\0\0\x08");
    // IFD0 bei 8: ein Eintrag, Zeiger auf EXIF-IFD bei 26.
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&0x8769u16.to_be_bytes());
    t.extend_from_slice(&4u16.to_be_bytes());
    t.extend_from_slice(&1u32.to_be_bytes());
    t.extend_from_slice(&26u32.to_be_bytes());
    t.extend_from_slice(&0u32.to_be_bytes());
    assert_eq!(t.len(), 26);
    // EXIF-IFD bei 26: zwei Einträge, Werte ab 26 + 2 + 24 + 4 = 56.
    t.extend_from_slice(&2u16.to_be_bytes());
    for (tag, laenge, ort) in [(0x9003u16, 20u32, 56u32), (0x9011, 7, 76)] {
        t.extend_from_slice(&tag.to_be_bytes());
        t.extend_from_slice(&2u16.to_be_bytes());
        t.extend_from_slice(&laenge.to_be_bytes());
        t.extend_from_slice(&ort.to_be_bytes());
    }
    t.extend_from_slice(&0u32.to_be_bytes());
    assert_eq!(t.len(), 56);
    t.extend_from_slice(datum.as_bytes());
    t.push(0);
    t.extend_from_slice(versatz.as_bytes());
    t.push(0);
    let mut app1 = vec![0xFF, 0xE1];
    let laenge = u16::try_from(t.len() + 8).unwrap();
    app1.extend_from_slice(&laenge.to_be_bytes());
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&t);
    app1
}

#[test]
fn aufnahmezeit_aus_exif_sonst_dateizeit() {
    let t = Temp::neu();
    // TIFF von der Engine geschrieben (unabhängiger Schreiber), EXIF-Datum ohne Versatz = UTC.
    let b = fokus_stapler::Bild {
        breite: 8,
        hoehe: 8,
        rgb: vec![[0.2, 0.3, 0.4]; 64],
    };
    let exif = fokus_stapler::Exif {
        date_time_original: Some("2026:12:04 10:00:00".into()),
        ..fokus_stapler::Exif::default()
    };
    fokus_stapler::schreiben(
        &t.0.join("m1.tiff"),
        &b,
        &exif,
        &fokus_stapler::Ausgabe::default(),
    )
    .unwrap();

    // JPEG mit eingesetztem APP1-Block und Zeitversatz +01:00.
    bild(&t.0.join("roh.jpg"));
    let jpeg = fs::read(t.0.join("roh.jpg")).unwrap();
    let mut mit_exif = jpeg[..2].to_vec();
    mit_exif.extend(exif_app1("2025:06:01 09:30:00", "+01:00"));
    mit_exif.extend_from_slice(&jpeg[2..]);
    fs::write(t.0.join("m2.jpg"), mit_exif).unwrap();
    fs::remove_file(t.0.join("roh.jpg")).unwrap();

    // PNG ohne EXIF: Dateizeit (Negativkontrolle für den EXIF-Weg).
    bild(&t.0.join("m3.png"));
    let zeit = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::File::options()
        .write(true)
        .open(t.0.join("m3.png"))
        .unwrap()
        .set_modified(zeit)
        .unwrap();

    let s = Sitzung::oeffnen(&t.0).unwrap();
    let zeiten: Vec<_> = s.quellen.iter().map(|q| q.zeit).collect();
    assert_eq!(
        zeiten,
        [
            Some(1_796_378_400),
            Some(1_748_766_600),
            Some(1_600_000_000)
        ]
    );
    // Das JPEG ist dekodierbar geblieben (EXIF-Block korrekt eingesetzt).
    image::open(t.0.join("m2.jpg")).unwrap();
}

#[test]
fn auswahl_ueberschreibt_ordnersitzung_nicht() {
    let t = Temp::neu();
    let alle_namen: Vec<String> = (1..=10).map(|i| format!("r{i}.png")).collect();
    for n in &alle_namen {
        bild(&t.0.join(n));
    }
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    for i in [1, 3, 5, 7] {
        s.quellen[i].aktiv = false;
    }
    for (i, q) in s.quellen.iter_mut().enumerate() {
        q.schaerfe = Some(f32::from(u8::try_from(i).unwrap()) / 10.0);
    }
    s.einstellungen.regler.radius = 20;
    s.ergebnisse.push(ergebnis_fuer(&s));
    s.speichern().unwrap();

    // Drei Bilder per Drag-and-drop: eigene Sitzung, die Ordnersitzung bleibt unberührt.
    let auswahl = [t.0.join("r2.png"), t.0.join("r4.png"), t.0.join("r6.png")];
    let mut a = Sitzung::aus_dateien(&auswahl).unwrap();
    assert_eq!(a.ordner, t.0);
    assert_ne!(a.arbeitsordner, s.arbeitsordner);
    assert!(a.arbeitsordner.starts_with(&s.arbeitsordner));
    assert_eq!(namen(&a), ["r2.png", "r4.png", "r6.png"]);
    assert_eq!(a.ergebnisse, []);
    a.quellen[0].aktiv = false;
    a.einstellungen.regler.radius = 3;
    a.speichern().unwrap();

    let wieder = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(
        wieder, s,
        "Haken, Schärfe und Ergebnisse des Ordners erhalten"
    );
    let aus: Vec<_> = wieder.quellen.iter().map(|q| q.aktiv).collect();
    assert_eq!(aus.iter().filter(|a| !**a).count(), 4);

    // Dieselbe Auswahl in anderer Reihenfolge findet ihre eigene Sitzung wieder.
    let a2 = Sitzung::aus_dateien(&[auswahl[2].clone(), auswahl[0].clone(), auswahl[1].clone()])
        .unwrap();
    assert_eq!(a2, a);
    // Alle Bilder des Ordners: das ist die Ordnersitzung.
    let alle: Vec<PathBuf> = alle_namen.iter().map(|n| t.0.join(n)).collect();
    assert_eq!(Sitzung::aus_dateien(&alle).unwrap(), s);
}

#[test]
fn nicht_endliche_werte_werden_nicht_gespeichert() {
    let t = Temp::neu();
    bild(&t.0.join("n1.png"));
    bild(&t.0.join("n2.png"));
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    s.ergebnisse.push(ergebnis_fuer(&s));
    s.speichern().unwrap();
    let datei = s.arbeitsordner.join("sitzung.json");
    let vorher = fs::read(&datei).unwrap();

    let mut kaputt = s.clone();
    kaputt.einstellungen.belichtung_ev = f32::NAN;
    assert!(matches!(kaputt.speichern(), Err(KernFehler::Eingabe(_))));
    let mut kaputt = s.clone();
    kaputt.quellen[0].schaerfe = Some(f32::INFINITY);
    assert!(kaputt.speichern().is_err());
    let mut kaputt = s.clone();
    kaputt.ergebnisse[0].dauer_s = f64::NAN;
    assert!(kaputt.speichern().is_err());
    let mut kaputt = s.clone();
    kaputt.ergebnisse[0].einstellungen.belichtung_ev = f32::NEG_INFINITY;
    assert!(kaputt.speichern().is_err());

    assert_eq!(fs::read(&datei).unwrap(), vorher, "alte Datei unverändert");
    let dateien: Vec<_> = fs::read_dir(&s.arbeitsordner)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(dateien, ["sitzung.json"], "keine temporären Reste");
    assert_eq!(Sitzung::oeffnen(&t.0).unwrap(), s);
}
