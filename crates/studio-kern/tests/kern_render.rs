//! Rendern: alle drei Methoden Ende zu Ende auf einer synthetischen Fokusreihe,
//! Belichtung, Hinweise, Löschen, Abbruch, Prüfungen.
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
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use studio_kern::{
    render::{verwaiste_ordner, Lauf, Schritt},
    sitzung::{Ergebnis, Sitzung},
    vorschau::schaerfe_von,
    vorschau::Miniatur,
    KernFehler, Methode,
};

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "kern-render-{}-{}",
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

const B: usize = 160;
const H: usize = 120;

fn textur(x: usize, y: usize) -> f32 {
    let (bx, by) = ((x / 2) as u32, (y / 2) as u32);
    let h = bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663);
    (h.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0
}

fn weich(feld: &[f32], b: usize, h: usize, r: usize) -> Vec<f32> {
    let mut zw = vec![0.0; feld.len()];
    for y in 0..h {
        for x in 0..b {
            let (von, bis) = (x.saturating_sub(r), (x + r).min(b - 1));
            zw[y * b + x] =
                feld[y * b + von..=y * b + bis].iter().sum::<f32>() / (bis - von + 1) as f32;
        }
    }
    let mut aus = vec![0.0; feld.len()];
    for y in 0..h {
        for x in 0..b {
            let (von, bis) = (y.saturating_sub(r), (y + r).min(h - 1));
            aus[y * b + x] =
                (von..=bis).map(|yy| zw[yy * b + x]).sum::<f32>() / (bis - von + 1) as f32;
        }
    }
    aus
}

/// Fokusreihe mit `n` Bildern: Bild k hat den k-ten Spaltenstreifen scharf, Rest weich.
fn reihe(ordner: &Path, n: usize) -> Vec<PathBuf> {
    reihe_mit_groesse(ordner, n, B, H)
}

fn reihe_mit_groesse(ordner: &Path, n: usize, breite: usize, hoehe: usize) -> Vec<PathBuf> {
    let roh: Vec<f32> = (0..breite * hoehe)
        .map(|i| textur(i % breite, i / breite))
        .collect();
    let unscharf = weich(&roh, breite, hoehe, 4);
    (0..n)
        .map(|k| {
            let img = image::RgbImage::from_fn(breite as u32, hoehe as u32, |x, y| {
                let i = y as usize * breite + x as usize;
                let streifen = x as usize * n / breite;
                let v = if streifen == k { roh[i] } else { unscharf[i] };
                let g = (30.0 + 190.0 * v).round() as u8;
                image::Rgb([g, (f32::from(g) * 0.9) as u8, (f32::from(g) * 0.8) as u8])
            });
            let p = ordner.join(format!("fokus-{}.tif", k + 1));
            img.save(&p).unwrap();
            p
        })
        .collect()
}

/// Wartet nicht blockierend auf das Ergebnis und prüft dabei, dass der Anteil nie sinkt.
fn abwarten(lauf: &mut Lauf) -> Result<Ergebnis, KernFehler> {
    let start = Instant::now();
    let mut letzter = 0.0;
    loop {
        let s = lauf.stand();
        assert!(
            s.anteil >= letzter && s.anteil <= 1.0,
            "Anteil {}",
            s.anteil
        );
        letzter = s.anteil;
        if let Some(e) = lauf.ergebnis() {
            return e;
        }
        assert!(start.elapsed() < Duration::from_secs(300), "Rendern hängt");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn als_miniatur(p: &Path) -> Miniatur {
    let b = image::open(p).unwrap().into_rgba8();
    Miniatur {
        breite: b.width(),
        hoehe: b.height(),
        rgba: b.into_raw(),
    }
}

#[test]
fn methode_pyramide_ende_zu_ende() {
    let t = Temp::neu();
    let quellen = reihe(&t.0, 5);
    // Ein zusätzliches, abgehaktes Bild darf nicht mitgerechnet werden.
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(s.quellen.len(), 5);
    s.quellen[4].aktiv = false;
    s.einstellungen.regler.methode = Methode::Pyramide;
    let aktiv = s.aktive();
    assert_eq!(aktiv, quellen[..4]);
    // Verwaister Ordner eines früheren Laufs: neue Nummer, nichts überschrieben.
    fs::create_dir_all(s.arbeitsordner.join("ergebnisse/001")).unwrap();

    let mut lauf = Lauf::starten(&s).unwrap();
    assert_eq!(lauf.nummer(), 2);
    let e = abwarten(&mut lauf).unwrap();
    assert!(lauf.ergebnis().is_none(), "Ergebnis nur einmal");
    let stand = lauf.stand();
    assert_eq!(stand.schritt, Schritt::Schreiben);
    assert!((stand.anteil - 1.0).abs() < 1e-6);

    assert_eq!(e.nummer, 2);
    assert_eq!(e.ordner, s.arbeitsordner.join("ergebnisse/002"));
    assert_eq!(e.ordner, lauf.ordner());
    assert_eq!(e.bild, e.ordner.join("stapel.tiff"));
    assert_eq!(e.vorschau, e.ordner.join("vorschau.png"));
    assert_eq!(e.quellen, aktiv);
    assert_eq!(e.einstellungen, s.einstellungen);
    assert_eq!(
        e.tiefenkarte, None,
        "Methode Pyramide legt keine tiefe16.tiff ab"
    );
    assert!(e.dauer_s > 0.0);
    assert!(e.erstellt > 1_700_000_000);
    assert!(!e.favorit && !e.retuschiert);
    assert!(e.ordner.join("stapel.json").is_file());

    let bild = image::open(&e.bild).unwrap();
    assert!(matches!(bild, image::DynamicImage::ImageRgb16(_)));
    let vorschau = image::open(&e.vorschau).unwrap();
    assert!(matches!(vorschau, image::DynamicImage::ImageRgb8(_)));
    assert_eq!(
        (vorschau.width(), vorschau.height()),
        (bild.width(), bild.height())
    );
    assert!(bild.width().max(bild.height()) <= 1024);
    let sidecar: serde_json::Value =
        serde_json::from_slice(&fs::read(e.ordner.join("stapel.json")).unwrap()).unwrap();
    assert_eq!(sidecar["quellen"].as_array().unwrap().len(), 4);

    // Das Stapelbild ist schärfer als jedes einzelne Quellbild (jedes hat nur einen Streifen).
    let ergebnis_schaerfe = schaerfe_von(&als_miniatur(&e.vorschau));
    let quell_schaerfe: Vec<f32> = aktiv
        .iter()
        .map(|p| schaerfe_von(&als_miniatur(p)))
        .collect();
    eprintln!("Schärfe Ergebnis {ergebnis_schaerfe}, Quellen {quell_schaerfe:?}");
    let beste = quell_schaerfe.iter().copied().fold(0.0, f32::max);
    assert!(
        ergebnis_schaerfe > beste + 0.3,
        "{ergebnis_schaerfe} vs {beste}"
    );

    // In die Sitzung übernommen, bekommt der nächste Lauf die nächste Nummer.
    s.ergebnisse.push(e);
    let mut zweiter = Lauf::starten(&s).unwrap();
    assert_eq!(zweiter.nummer(), 3);
    let e2 = abwarten(&mut zweiter).unwrap();
    assert_eq!(e2.ordner, s.arbeitsordner.join("ergebnisse/003"));
}

#[test]
fn abbruch_und_fallenlassen_raeumen_auf() {
    let t = Temp::neu();
    reihe(&t.0, 3);
    let s = Sitzung::oeffnen(&t.0).unwrap();

    let mut lauf = Lauf::starten(&s).unwrap();
    let ordner = lauf.ordner().to_path_buf();
    lauf.abbrechen();
    assert!(matches!(abwarten(&mut lauf), Err(KernFehler::Abgebrochen)));
    assert!(
        !ordner.exists(),
        "abgebrochener Lauf räumt seinen Ordner weg"
    );
    assert!(lauf.ergebnis().is_none());

    // Fallenlassen bricht ab, ohne zu blockieren; der Thread räumt danach selbst auf.
    let lauf = Lauf::starten(&s).unwrap();
    let ordner = lauf.ordner().to_path_buf();
    let start = Instant::now();
    drop(lauf);
    assert!(start.elapsed() < Duration::from_secs(1), "Drop blockiert");
    let start = Instant::now();
    while ordner.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "Ordner bleibt liegen"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    // Quellbilder sind unberührt.
    assert_eq!(Sitzung::oeffnen(&t.0).unwrap().quellen.len(), 3);

    // Fertig, aber nie abgeholt: Fallenlassen räumt den Ordner sofort weg.
    let lauf = Lauf::starten(&s).unwrap();
    let ordner = lauf.ordner().to_path_buf();
    let start = Instant::now();
    while !(lauf.stand().schritt == Schritt::Schreiben && lauf.stand().anteil >= 1.0) {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "Lauf wird nicht fertig"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    // Der Thread sendet direkt nach dieser Meldung.
    std::thread::sleep(Duration::from_millis(300));
    assert!(ordner.join("stapel.tiff").is_file());
    drop(lauf);
    let start = Instant::now();
    while ordner.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "fertiges, nicht abgeholtes Ergebnis bleibt liegen"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ungueltige_auftraege_scheitern_sofort_ohne_spuren() {
    let t = Temp::neu();
    reihe(&t.0, 2);
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    let ergebnisse = s.arbeitsordner.join("ergebnisse");

    s.quellen[1].aktiv = false;
    assert!(matches!(Lauf::starten(&s), Err(KernFehler::Eingabe(_))));
    s.quellen[1].aktiv = true;

    s.einstellungen.regler.radius = 0;
    assert!(Lauf::starten(&s).is_err());
    s.einstellungen.regler.radius = 8;

    s.einstellungen.belichtung_ev = f32::NAN;
    assert!(Lauf::starten(&s).is_err());
    s.einstellungen.belichtung_ev = 0.0;
    assert!(!ergebnisse.exists(), "ungültige Aufträge legen nichts an");

    // Belichtung: Grundbelichtung (hier 0 EV für TIFF) plus Korrektur über der Grenze.
    s.einstellungen.belichtung_ev = 21.0;
    assert!(matches!(Lauf::starten(&s), Err(KernFehler::Eingabe(_))));
    s.einstellungen.belichtung_ev = 0.0;
    assert!(!ergebnisse.exists(), "ungültige Aufträge legen nichts an");
}

/// Rechnet die Reihe mit Methode `m` und prüft, dass das Ergebnis schärfer ist als jedes
/// Quellbild.
fn methode_ende_zu_ende(m: Methode) -> (Temp, Ergebnis) {
    let t = Temp::neu();
    let quellen = reihe(&t.0, 4);
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    s.einstellungen.regler.methode = m;
    s.einstellungen.regler.radius = 4;
    s.einstellungen.regler.glaettung = 2;
    let mut lauf = Lauf::starten(&s).unwrap();
    let e = abwarten(&mut lauf).unwrap_or_else(|f| panic!("Methode {m:?}: {f}"));
    assert_eq!(e.einstellungen.regler.methode, m);
    assert_eq!(e.quellen, quellen);
    assert!(e.bild.is_file() && e.vorschau.is_file());
    let bild = image::open(&e.bild).unwrap();
    assert!(matches!(bild, image::DynamicImage::ImageRgb16(_)));
    let ergebnis_schaerfe = schaerfe_von(&als_miniatur(&e.vorschau));
    let beste = quellen
        .iter()
        .map(|p| schaerfe_von(&als_miniatur(p)))
        .fold(0.0, f32::max);
    eprintln!("Methode {m:?}: Schärfe Ergebnis {ergebnis_schaerfe}, beste Quelle {beste}");
    assert!(
        ergebnis_schaerfe > beste + 0.3,
        "Methode {m:?}: {ergebnis_schaerfe} vs {beste}"
    );
    (t, e)
}

#[test]
fn methode_gewichtet_ende_zu_ende() {
    let (_t, e) = methode_ende_zu_ende(Methode::Gewichtet);
    assert_eq!(
        e.tiefenkarte, None,
        "Methode Gewichtet legt keine Tiefenkarte ab"
    );
}

#[test]
fn methode_tiefenkarte_ende_zu_ende_mit_tiefenkarte() {
    let (_t, e) = methode_ende_zu_ende(Methode::Tiefenkarte);
    let tiefe = e.ordner.join("tiefe16.tiff");
    assert_eq!(
        e.tiefenkarte.as_deref(),
        Some(tiefe.as_path()),
        "Methode Tiefenkarte legt immer tiefe16.tiff ab"
    );
    let karte = image::open(&tiefe).unwrap();
    assert!(matches!(karte, image::DynamicImage::ImageLuma16(_)));
}

/// Mittlere sRGB-Helligkeit 0..1 über alle Kanäle.
fn mittel(p: &Path) -> f64 {
    let b = image::open(p).unwrap().into_rgb32f();
    b.pixels().flat_map(|px| px.0).map(f64::from).sum::<f64>() / (b.len() as f64)
}

/// Ein JPEG-Stapel ist so hell wie seine Quellen (Grundbelichtung 0 EV für anzeigebezogene
/// Eingaben); eine Korrektur von +1 EV macht ihn deutlich heller (Gegenprobe).
#[test]
fn belichtung_jpeg_bleibt_so_hell_wie_die_quellen() {
    let t = Temp::neu();
    let tiffs = reihe(&t.0, 4);
    let mut jpegs = Vec::new();
    for p in &tiffs {
        let j = p.with_extension("jpg");
        image::open(p).unwrap().save(&j).unwrap();
        fs::remove_file(p).unwrap();
        jpegs.push(j);
    }
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(s.aktive(), jpegs);
    s.einstellungen.ausrichten = false;
    let quelle = jpegs.iter().map(|p| mittel(p)).sum::<f64>() / jpegs.len() as f64;

    let mut lauf = Lauf::starten(&s).unwrap();
    let e = abwarten(&mut lauf).unwrap();
    let ergebnis = mittel(&e.bild);
    let abweichung = (ergebnis - quelle) / quelle;
    eprintln!(
        "JPEG-Reihe: Quellen {quelle:.4}, Ergebnis {ergebnis:.4}, Abweichung {:+.2} %",
        abweichung * 100.0
    );
    assert!(abweichung.abs() < 0.02, "Abweichung {abweichung}");

    s.ergebnisse.push(e);
    s.einstellungen.belichtung_ev = 1.0;
    let mut heller = Lauf::starten(&s).unwrap();
    let e = abwarten(&mut heller).unwrap();
    let hell = mittel(&e.bild);
    eprintln!("JPEG-Reihe +1 EV: Ergebnis {hell:.4}");
    // +1 EV linear ≈ ×1,37 in sRGB bei Mitteltönen; deutlich über der Toleranz oben.
    assert!(hell > quelle * 1.2, "{hell} vs {quelle}");
}

/// Ohne Ausrichten behält das Ergebnis die Quellmaße. Mit Ausrichten wird beschnitten
/// (Gegenprobe, dass der Schalter wirklich bei der Engine ankommt).
///
/// Engine-Hinweise kommen über den Kern bei einem gewöhnlichen Lauf nicht vor (die Engine
/// meldet sie nur mit Kameraprofil, bei den Diagnoseverfahren Tiefe und Kombination oder wenn das Aufräumen
/// scheitert); das Sammeln prüft der Modultest `melder_faellt_nicht_zurueck`.
#[test]
fn ohne_ausrichten_behaelt_quellmasse() {
    let t = Temp::neu();
    reihe_verschoben(&t.0, 3);
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    s.einstellungen.ausrichten = false;
    let mut lauf = Lauf::starten(&s).unwrap();
    let e = abwarten(&mut lauf).unwrap();
    let bild = image::open(&e.bild).unwrap();
    assert_eq!((bild.width(), bild.height()), (B as u32, H as u32));
    assert!(e.hinweise.is_empty(), "{:?}", e.hinweise);

    s.ergebnisse.push(e);
    s.einstellungen.ausrichten = true;
    let mut lauf = Lauf::starten(&s).unwrap();
    let e = abwarten(&mut lauf).unwrap();
    let bild = image::open(&e.bild).unwrap();
    eprintln!("mit Ausrichten: {}×{}", bild.width(), bild.height());
    assert!(
        bild.width() < B as u32 || bild.height() < H as u32,
        "verschobene Reihe wird beim Ausrichten beschnitten"
    );
}

/// Wie [`reihe`], aber jedes Bild um `k` Pixel nach rechts verschoben (Rand wiederholt).
fn reihe_verschoben(ordner: &Path, n: usize) -> Vec<PathBuf> {
    let pfade = reihe(ordner, n);
    for (k, p) in pfade.iter().enumerate() {
        let alt = image::open(p).unwrap().into_rgb8();
        let neu = image::RgbImage::from_fn(alt.width(), alt.height(), |x, y| {
            *alt.get_pixel(x.saturating_sub(2 * k as u32), y)
        });
        neu.save(p).unwrap();
    }
    pfade
}

#[test]
fn ergebnis_loeschen_nur_im_ergebnisordner() {
    let t = Temp::neu();
    let quellen = reihe(&t.0, 2);
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    let mut lauf = Lauf::starten(&s).unwrap();
    let e = abwarten(&mut lauf).unwrap();
    let ordner = e.ordner.clone();
    s.ergebnisse.push(e.clone());
    // Ein aus der Liste genommener, aber noch belegter Ordner zählt bei der Nummer mit.
    fs::create_dir_all(s.arbeitsordner.join("ergebnisse/007")).unwrap();
    assert_eq!(s.naechste_nummer(), 8);

    // Abgelehnt: Ordner außerhalb des Arbeitsordners (hier der Quellordner selbst).
    let mut fremd = e.clone();
    fremd.nummer = 50;
    fremd.ordner = t.0.clone();
    s.ergebnisse.push(fremd);
    assert!(s.ergebnis_loeschen(50).is_err());
    // Abgelehnt: Name und Elternordner passen, liegt aber außerhalb des Arbeitsordners.
    let draussen = t.0.join("anderswo/ergebnisse/053");
    fs::create_dir_all(&draussen).unwrap();
    let mut aussen = e.clone();
    aussen.nummer = 53;
    aussen.ordner = draussen.clone();
    s.ergebnisse.push(aussen);
    assert!(s.ergebnis_loeschen(53).is_err());
    assert!(draussen.is_dir(), "Ordner außerhalb bleibt stehen");
    // Abgelehnt: Name passt nicht zur Nummer.
    let mut falsch = e.clone();
    falsch.nummer = 51;
    s.ergebnisse.push(falsch);
    assert!(s.ergebnis_loeschen(51).is_err());
    // Abgelehnt: symbolischer Link auf den Quellordner, auch wenn Name und Lage passen.
    let link = s.arbeitsordner.join("ergebnisse/052");
    std::os::unix::fs::symlink(&t.0, &link).unwrap();
    let mut verlinkt = e.clone();
    verlinkt.nummer = 52;
    verlinkt.ordner = link.clone();
    s.ergebnisse.push(verlinkt);
    assert!(s.ergebnis_loeschen(52).is_err());
    assert_eq!(s.ergebnisse.len(), 5, "abgelehnte Einträge bleiben stehen");
    for q in &quellen {
        assert!(q.is_file(), "Quellbild unberührt");
    }
    assert!(link.symlink_metadata().is_ok());

    // Erlaubt: der echte Ergebnisordner.
    s.ergebnis_loeschen(e.nummer).unwrap();
    assert!(!ordner.exists());
    assert!(s.ergebnisse.iter().all(|x| x.nummer != e.nummer));
    // Fehlt der Ordner schon, verschwindet nur der Eintrag.
    let mut weg = e.clone();
    weg.nummer = 60;
    weg.ordner = s.arbeitsordner.join("ergebnisse/060");
    s.ergebnisse.push(weg);
    s.ergebnis_loeschen(60).unwrap();
    assert!(s.ergebnis_loeschen(60).is_err(), "unbekannte Nummer");
    for q in &quellen {
        assert!(q.is_file(), "Quellbild unberührt");
    }
}

/// Die Nummer eines gelöschten höchsten Ergebnisses wird nicht neu vergeben, auch nicht
/// nach erneutem Öffnen: Momentaufnahmen anderer Ergebnisse in der Retusche erkennen ihre
/// Quelle nur an der Nummer.
#[test]
fn geloeschte_hoechste_nummer_wird_nicht_neu_vergeben() {
    let t = Temp::neu();
    reihe(&t.0, 2);
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    let mut lauf = Lauf::starten(&s).unwrap();
    let e = abwarten(&mut lauf).unwrap();
    assert_eq!(e.nummer, 1);
    s.ergebnisse.push(e.clone());
    let mut drei = e.clone();
    drei.nummer = 3;
    drei.ordner = s.arbeitsordner.join("ergebnisse/003");
    fs::create_dir_all(&drei.ordner).unwrap();
    s.ergebnisse.push(drei);
    assert_eq!(s.naechste_nummer(), 4);
    s.ergebnis_loeschen(3).unwrap();
    assert_eq!(s.naechste_nummer(), 4);
    s.speichern().unwrap();
    let wieder = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(wieder.naechste_nummer(), 4);
    let mut lauf = Lauf::starten(&wieder).unwrap();
    assert_eq!(abwarten(&mut lauf).unwrap().nummer, 4);
}

/// Ein anderer Prozess (Kommandozeile `stapeln`) trägt ein Ergebnis in dieselbe Sitzung
/// ein, während das Fenster sie offen hat. Speichert das Fenster danach seinen Stand,
/// bleibt das fremde Ergebnis erhalten und gilt nicht als verwaist; ein im Fenster
/// gelöschtes Ergebnis kommt dabei nicht zurück.
#[test]
fn speichern_behaelt_ergebnisse_eines_anderen_prozesses() {
    let t = Temp::neu();
    reihe(&t.0, 2);
    let mut fenster = Sitzung::oeffnen(&t.0).unwrap();
    let mut lauf = Lauf::starten(&fenster).unwrap();
    let eigenes = abwarten(&mut lauf).unwrap();
    fenster.ergebnisse.push(eigenes.clone());
    fenster.speichern().unwrap();

    let mut andere = Sitzung::oeffnen(&t.0).unwrap();
    let mut lauf = Lauf::starten(&andere).unwrap();
    let fremd = abwarten(&mut lauf).unwrap();
    andere.ergebnisse.push(fremd.clone());
    andere.speichern().unwrap();

    assert!(
        verwaiste_ordner(&fenster).is_empty(),
        "fremdes Ergebnis ist nicht verwaist"
    );
    fenster.ergebnis_loeschen(eigenes.nummer).unwrap();
    fenster.speichern().unwrap();
    let neu = Sitzung::oeffnen(&t.0).unwrap();
    let nummern: Vec<u32> = neu.ergebnisse.iter().map(|e| e.nummer).collect();
    assert_eq!(nummern, vec![fremd.nummer]);
}

#[test]
fn abbruch_mitten_im_lauf_raeumt_arbeitskopien_weg() {
    let t = Temp::neu();
    // Groß genug, dass der Lauf nach dem Anlegen von `.arbeit` noch eine Weile rechnet.
    reihe_mit_groesse(&t.0, 8, 1200, 900);
    let s = Sitzung::oeffnen(&t.0).unwrap();
    let mut lauf = Lauf::starten(&s).unwrap();
    let ordner = lauf.ordner().to_path_buf();
    let arbeit = ordner.join(".arbeit");
    let start = Instant::now();
    while !arbeit.exists() {
        if let Some(e) = lauf.ergebnis() {
            panic!(
                "Lauf vor `.arbeit` beendet ({:?}): Reihe vergrößern",
                e.map(|_| ())
            );
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "`.arbeit` erscheint nie"
        );
        std::thread::yield_now();
    }
    // Erst wenn Arbeitskopien in voller Größe (`original-*.f32`) liegen: Der Abbruch trifft
    // die Engine mitten im Lauf, nicht in der Eingangsprüfung.
    let arbeitskopie = || {
        fs::read_dir(&arbeit).is_ok_and(|mut d| {
            d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().starts_with("original-")))
        })
    };
    while !arbeitskopie() {
        if let Some(e) = lauf.ergebnis() {
            panic!(
                "Lauf vor der ersten Arbeitskopie beendet ({:?}): Reihe vergrößern",
                e.map(|_| ())
            );
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "keine Arbeitskopie"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let stand = lauf.stand();
    lauf.abbrechen();
    match abwarten(&mut lauf) {
        Err(KernFehler::Abgebrochen) => {}
        Ok(_) => panic!("Lauf fertig, bevor der Abbruch ankam: Reihe vergrößern"),
        Err(e) => panic!("falscher Fehler beim Abbruch: {e}"),
    }
    eprintln!("Abbruch bei {stand:?}");
    assert!(!ordner.exists(), "Ergebnisordner samt `.arbeit` weggeräumt");
    assert_eq!(verwaiste_ordner(&s), Vec::<PathBuf>::new());
}

#[test]
fn verwaiste_ordner_werden_gemeldet_nicht_geloescht() {
    let t = Temp::neu();
    reihe(&t.0, 2);
    let mut s = Sitzung::oeffnen(&t.0).unwrap();
    assert_eq!(
        verwaiste_ordner(&s),
        Vec::<PathBuf>::new(),
        "ohne ergebnisse/ nichts"
    );
    let basis = s.arbeitsordner.join("ergebnisse");
    for n in ["001", "002", "010", "notiz", "003"] {
        fs::create_dir_all(basis.join(n)).unwrap();
    }
    fs::write(basis.join("004"), "keine Ordner").unwrap();
    s.ergebnisse.push(Ergebnis {
        nummer: 2,
        einstellungen: s.einstellungen.clone(),
        quellen: s.aktive(),
        ordner: basis.join("002"),
        bild: basis.join("002/stapel.tiff"),
        vorschau: basis.join("002/vorschau.png"),
        tiefenkarte: None,
        dauer_s: 1.0,
        erstellt: 1_700_000_000,
        favorit: false,
        retuschiert: false,
        hinweise: Vec::new(),
    });
    assert_eq!(
        verwaiste_ordner(&s),
        [basis.join("001"), basis.join("003"), basis.join("010")]
    );
    assert!(basis.join("001").is_dir(), "nur gemeldet, nicht gelöscht");
}
