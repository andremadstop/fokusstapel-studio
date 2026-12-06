//! Rendern im Hintergrund: ein Lauf je Knopfdruck, Fortschritt abfragbar, abbrechbar.
//!
//! Ein [`Lauf`] kopiert die Sitzung, legt `ergebnisse/<nnn>/` im Arbeitsordner an und
//! rechnet in einem eigenen Thread mit `fokus_stapler::stapeln`. Die Regler gehen nur über
//! `fokus_stapler::methoden_parameter::optionen` an die Engine; Ausrichten und Belichtung setzt der
//! Kern vorher in der Basis (siehe [`grundbelichtung_ev`]). Ein abgebrochener oder mit Fehler
//! beendeter Lauf räumt seinen eigenen Ergebnisordner wieder weg (dort liegen sonst
//! Arbeitskopien in voller Größe); die Fehlermeldung geht an die Oberfläche. Ebenso ein
//! fertiger Lauf, dessen [`Lauf`] schon fallen gelassen war, denn sein Ergebnis kommt in
//! keine Sitzung mehr. Was ein beendeter Prozess hinterlässt, findet [`verwaiste_ordner`].
use crate::{
    sitzung::{Einstellungen, Ergebnis, Sitzung, ERGEBNISORDNER},
    KernFehler,
};
use fokus_stapler::{Fortschritt, Optionen, Reihe, StaplerFehler, Stufe};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::Instant,
};

/// Arbeitsschritt, wie ihn die Oberfläche anzeigt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schritt {
    Laden,
    Ausrichten,
    Schaerfe,
    Verschmelzen,
    Schreiben,
}

/// Momentaufnahme des Fortschritts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    pub schritt: Schritt,
    /// 0..1 über den ganzen Lauf.
    pub anteil: f32,
}

/// Lange Kante von `vorschau.png` im Ergebnisordner.
pub const VORSCHAU_KANTE: u32 = 1024;

/// Dateiname der Vorschau im Ergebnisordner.
pub const VORSCHAU: &str = "vorschau.png";

/// Gewichte der Schritte am Gesamtfortschritt, in Laufreihenfolge (Summe 1).
const GEWICHTE: [(Schritt, f32); 5] = [
    (Schritt::Laden, 0.30),
    (Schritt::Ausrichten, 0.10),
    (Schritt::Schaerfe, 0.25),
    (Schritt::Verschmelzen, 0.30),
    (Schritt::Schreiben, 0.05),
];

/// Bildet eine Engine-Stufe auf Schritt und Gesamtanteil ab.
fn abbilden(stufe: Stufe, erledigt: u64, gesamt: u64) -> Stand {
    let schritt = match stufe {
        Stufe::Entwickeln => Schritt::Laden,
        Stufe::Ausrichten => Schritt::Ausrichten,
        Stufe::Schaerfe => Schritt::Schaerfe,
        Stufe::FusionPyramide
        | Stufe::FusionTiefe
        | Stufe::FusionGewichtet
        | Stufe::FusionTiefenkarte => Schritt::Verschmelzen,
        Stufe::Schreiben => Schritt::Schreiben,
    };
    // Anteil innerhalb der Stufe; Zähler sind klein genug für f64 ohne Verlust.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let innen = if gesamt == 0 {
        0.0
    } else {
        (erledigt.min(gesamt) as f64 / gesamt as f64) as f32
    };
    let mut vorher = 0.0;
    for (s, g) in GEWICHTE {
        if s == schritt {
            return Stand {
                schritt,
                anteil: (vorher + g * innen).clamp(0.0, 1.0),
            };
        }
        vorher += g;
    }
    Stand {
        schritt,
        anteil: vorher.clamp(0.0, 1.0),
    }
}

/// Fortschrittsmelder für die Engine: schreibt den Stand, sammelt Hinweise, liest den
/// Abbruchwunsch.
struct Melder {
    abbruch: Arc<AtomicBool>,
    stand: Arc<Mutex<Stand>>,
    hinweise: Mutex<Vec<String>>,
}

impl Melder {
    fn setzen(&self, neu: Stand) {
        if let Ok(mut s) = self.stand.lock() {
            // Anteil steigt nur; parallele Meldungen dürfen ihn nicht zurücksetzen.
            if neu.anteil >= s.anteil {
                *s = neu;
            }
        }
    }
}

impl Fortschritt for Melder {
    fn stufe(&self, stufe: Stufe, erledigt: u64, gesamt: u64) {
        self.setzen(abbilden(stufe, erledigt, gesamt));
    }
    fn abgebrochen(&self) -> bool {
        self.abbruch.load(Ordering::Relaxed)
    }
    fn hinweis(&self, text: &str) {
        let mut h = self
            .hinweise
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !h.iter().any(|t| t == text) {
            h.push(text.to_owned());
        }
    }
}

impl Melder {
    /// Gesammelte Hinweise, ohne Dopplungen.
    fn hinweise(&self) -> Vec<String> {
        self.hinweise
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// Automatische Grundbelichtung in EV für diese Quellbilder (siehe
/// [`Einstellungen::belichtung_ev`]): RAW (auch gemischt mit anderen) erhält den
/// Engine-Standard für lineare RAW-Entwicklung, anzeigebezogene Bilder (JPEG, PNG, TIFF) 0.
#[must_use]
pub fn grundbelichtung_ev(quellen: &[PathBuf]) -> f32 {
    if quellen.iter().any(|p| fokus_stapler::reihe::ist_roh(p)) {
        fokus_stapler::Ausgabe::default().belichtung_ev
    } else {
        0.0
    }
}

/// Engine-Optionen für einen Lauf: Ausrichten und Belichtung (Grundbelichtung +
/// Korrektur) in die Basis, dann die Regler über `methoden_parameter::optionen`.
fn optionen_fuer(e: &Einstellungen, quellen: &[PathBuf]) -> Result<Optionen, KernFehler> {
    e.regler.pruefen()?;
    if !e.belichtung_ev.is_finite() {
        return Err(KernFehler::Eingabe(
            "Belichtung muss eine endliche Zahl sein".into(),
        ));
    }
    let belichtung_ev = grundbelichtung_ev(quellen) + e.belichtung_ev;
    if !(-20.0..=20.0).contains(&belichtung_ev) {
        return Err(KernFehler::Eingabe(format!(
            "Belichtung {belichtung_ev:+.1} EV (Grundbelichtung plus Korrektur) liegt außerhalb von −20 bis +20 EV"
        )));
    }
    let basis = Optionen {
        ausgabe: fokus_stapler::Ausgabe {
            tonwert: fokus_stapler::Tonwert::Srgb16,
            belichtung_ev,
        },
        ausrichten: e.ausrichten,
        ..Optionen::default()
    };
    let optionen = fokus_stapler::methoden_parameter::optionen(&basis, &e.regler)?;
    optionen.pruefen()?;
    Ok(optionen)
}

/// Ein laufender Render-Auftrag. Fallenlassen bricht ab.
pub struct Lauf {
    abbruch: Arc<AtomicBool>,
    stand: Arc<Mutex<Stand>>,
    /// Gesetzt, sobald der Lauf fallen gelassen ist; schützt das Senden des Ergebnisses.
    verlassen: Arc<Mutex<bool>>,
    empfaenger: Option<mpsc::Receiver<Result<Ergebnis, KernFehler>>>,
    faden: Option<JoinHandle<()>>,
    nummer: u32,
    ordner: PathBuf,
}

impl Lauf {
    /// Startet das Rendern der aktiven Quellbilder mit den Einstellungen der Sitzung.
    /// Die Sitzung wird kopiert; das Ergebnis trägt die nächste freie Nummer.
    ///
    /// Alle Prüfungen laufen vor dem Anlegen des Ergebnisordners; ungültige Einstellungen
    /// scheitern also sofort und hinterlassen nichts. Die Nummer ist größer als jede in
    /// der Liste und jeder belegte Ordner (siehe [`Sitzung::naechste_nummer`]).
    ///
    /// # Errors
    /// Weniger als zwei aktive Bilder oder ungültige Einstellungen.
    pub fn starten(sitzung: &Sitzung) -> Result<Self, KernFehler> {
        let quellen = sitzung.aktive();
        if quellen.len() < 2 {
            return Err(KernFehler::Eingabe(
                "Zum Rendern mindestens zwei Quellbilder anhaken".into(),
            ));
        }
        let einstellungen = sitzung.einstellungen.clone();
        let optionen = optionen_fuer(&einstellungen, &quellen)?;

        let (nummer, ordner) = ordner_belegen(&sitzung.arbeitsordner, sitzung.naechste_nummer())?;
        let abbruch = Arc::new(AtomicBool::new(false));
        let stand = Arc::new(Mutex::new(Stand {
            schritt: Schritt::Laden,
            anteil: 0.0,
        }));
        let (sender, empfaenger) = mpsc::channel();
        let verlassen = Arc::new(Mutex::new(false));
        let verlassen_faden = Arc::clone(&verlassen);
        let mut melder = Melder {
            abbruch: Arc::clone(&abbruch),
            stand: Arc::clone(&stand),
            hinweise: Mutex::new(Vec::new()),
        };
        let reihe = Reihe {
            bilder: quellen.clone(),
            startschritt: None,
            inkrement: None,
            profil: None,
        };
        let ziel = ordner.clone();
        let faden = std::thread::Builder::new()
            .name(format!("rendern-{nummer:03}"))
            .spawn(move || {
                let start = Instant::now();
                let ergebnis = rechnen(&reihe, &optionen, &mut melder, &ziel).map(|bild| {
                    let tiefe = ziel.join("tiefe16.tiff");
                    Ergebnis {
                        nummer,
                        einstellungen,
                        quellen,
                        vorschau: ziel.join(VORSCHAU),
                        tiefenkarte: tiefe.is_file().then_some(tiefe),
                        ordner: ziel.clone(),
                        bild,
                        dauer_s: start.elapsed().as_secs_f64(),
                        erstellt: crate::sitzung::jetzt(),
                        favorit: false,
                        retuschiert: false,
                        hinweise: melder.hinweise(),
                    }
                });
                if ergebnis.is_ok() {
                    melder.setzen(Stand {
                        schritt: Schritt::Schreiben,
                        anteil: 1.0,
                    });
                } else {
                    // Eigener, eben angelegter Ordner; Quellbilder liegen nie darin. Scheitert
                    // das Löschen, meldet `verwaiste_ordner` den Rest.
                    let _ = fs::remove_dir_all(&ziel);
                }
                // Ist der Lauf schon fallen gelassen, will niemand das Ergebnis mehr: Es käme
                // in keine Sitzung und läge unsichtbar herum, also weg damit. Gesendet wird
                // unter der Sperre `verlassen`: Entweder sieht `Drop` die Nachricht noch im
                // Kanal, oder dieser Thread sieht, dass der Lauf verlassen ist.
                let weg = verlassen_faden
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let fertig = ergebnis.is_ok();
                let unzustellbar =
                    *weg || matches!(sender.send(ergebnis), Err(mpsc::SendError(Ok(_))));
                if unzustellbar && fertig {
                    let _ = fs::remove_dir_all(&ziel);
                }
                drop(weg);
            })
            .inspect_err(|_| {
                // Ohne Thread bleibt der eben belegte, leere Ordner sonst verwaist.
                let _ = fs::remove_dir(&ordner);
            })?;
        Ok(Self {
            abbruch,
            stand,
            verlassen,
            empfaenger: Some(empfaenger),
            faden: Some(faden),
            nummer,
            ordner,
        })
    }

    /// Letzter gemeldeter Stand.
    #[must_use]
    pub fn stand(&self) -> Stand {
        self.stand.lock().map_or(
            Stand {
                schritt: Schritt::Laden,
                anteil: 0.0,
            },
            |s| *s,
        )
    }

    /// Bittet um Abbruch; das Ergebnis meldet dann `KernFehler::Abgebrochen`.
    pub fn abbrechen(&self) {
        self.abbruch.store(true, Ordering::Relaxed);
    }

    /// Nummer des Ergebnisses, das dieser Lauf erzeugt.
    #[must_use]
    pub fn nummer(&self) -> u32 {
        self.nummer
    }

    /// Ergebnisordner `ergebnisse/<nnn>/` dieses Laufs.
    #[must_use]
    pub fn ordner(&self) -> &Path {
        &self.ordner
    }

    /// `Some`, sobald fertig (einmalig; danach `None`). Blockiert nie.
    pub fn ergebnis(&mut self) -> Option<Result<Ergebnis, KernFehler>> {
        let antwort = match self.empfaenger.as_ref()?.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(KernFehler::Eingabe(
                "Renderlauf unerwartet beendet (interner Fehler)".into(),
            )),
        };
        self.empfaenger = None;
        if self.faden.as_ref().is_some_and(JoinHandle::is_finished) {
            if let Some(f) = self.faden.take() {
                // Der Thread hat sein Ergebnis bereits geschickt oder ist abgestürzt
                // (dann oben als Fehler gemeldet); hier gibt es nichts mehr zu holen.
                let _ = f.join();
            }
        }
        Some(antwort)
    }
}

impl Drop for Lauf {
    /// Bricht ab und blockiert nicht: Ist der Thread schon fertig, wird er eingesammelt,
    /// sonst läuft er bis zur nächsten Abbruchprüfung der Engine allein weiter und räumt
    /// seinen Ergebnisordner selbst weg.
    fn drop(&mut self) {
        self.abbrechen();
        // Fertig, aber nicht abgeholt: Das Ergebnis käme in keine Sitzung mehr.
        {
            let mut weg = self
                .verlassen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *weg = true;
            if let Some(empfaenger) = self.empfaenger.take() {
                while let Ok(antwort) = empfaenger.try_recv() {
                    if let Ok(e) = antwort {
                        let _ = fs::remove_dir_all(&e.ordner);
                    }
                }
            }
        }
        if let Some(f) = self.faden.take() {
            if f.is_finished() {
                // Ergebnis oder Absturz des Threads interessiert nach dem Fallenlassen nicht.
                let _ = f.join();
            }
        }
    }
}

/// Ergebnisordner `ergebnisse/<nnn>/` im Arbeitsordner, die zu keinem Ergebnis der Sitzung
/// gehören, aufsteigend sortiert.
///
/// So bleiben Reste nach einem Absturz oder einem beendeten Prozess sichtbar; die
/// Oberfläche kann sie anzeigen und auf Wunsch löschen. Gelöscht wird hier nichts. Ordner
/// laufender Läufe ([`Lauf::ordner`]) stehen noch in keinem Ergebnis und tauchen deshalb
/// ebenfalls auf; die Oberfläche nimmt sie aus.
#[must_use]
pub fn verwaiste_ordner(sitzung: &Sitzung) -> Vec<PathBuf> {
    let Ok(eintraege) = fs::read_dir(sitzung.arbeitsordner.join(ERGEBNISORDNER)) else {
        return Vec::new();
    };
    let mut verwaist: Vec<PathBuf> = eintraege
        .filter_map(Result::ok)
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.len() >= 3 && name.bytes().all(|b| b.is_ascii_digit())
        })
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !sitzung.ergebnisse.iter().any(|e| &e.ordner == p))
        .collect();
    // Von einem anderen Prozess eingetragene Ergebnisse sind nicht verwaist.
    if !verwaist.is_empty() {
        let fremde = sitzung.fremde_ergebnisse();
        verwaist.retain(|p| !fremde.iter().any(|e| &e.ordner == p));
    }
    verwaist.sort();
    verwaist
}

/// Belegt `ergebnisse/<nnn>/` atomar (`create_dir`), ab `ab` aufwärts.
fn ordner_belegen(arbeitsordner: &Path, ab: u32) -> Result<(u32, PathBuf), KernFehler> {
    let basis = arbeitsordner.join(ERGEBNISORDNER);
    fs::create_dir_all(&basis)?;
    let mut nummer = ab.max(1);
    loop {
        let ordner = basis.join(format!("{nummer:03}"));
        match fs::create_dir(&ordner) {
            Ok(()) => return Ok((nummer, ordner)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                nummer = nummer
                    .checked_add(1)
                    .ok_or_else(|| KernFehler::Eingabe("Keine freie Ergebnisnummer mehr".into()))?;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Stapelt und schreibt die Vorschau; liefert den Pfad des 16-Bit-Bildes.
fn rechnen(
    reihe: &Reihe,
    optionen: &Optionen,
    melder: &mut Melder,
    ziel: &Path,
) -> Result<PathBuf, KernFehler> {
    let ergebnis = match fokus_stapler::stapeln(reihe, optionen, melder, ziel) {
        Ok(e) => e,
        Err(StaplerFehler::Abgebrochen) => return Err(KernFehler::Abgebrochen),
        Err(e) => return Err(e.into()),
    };
    if melder.abgebrochen() {
        return Err(KernFehler::Abgebrochen);
    }
    vorschau_schreiben(&ergebnis.bild, &ziel.join(VORSCHAU))?;
    Ok(ergebnis.bild)
}

/// `vorschau.png` aus dem 16-Bit-Ergebnis: lange Kante höchstens [`VORSCHAU_KANTE`],
/// 16 → 8 Bit gerundet (das Bild ist bereits sRGB-kodiert), atomar geschrieben.
pub(crate) fn vorschau_schreiben(bild: &Path, ziel: &Path) -> Result<(), KernFehler> {
    // Einheitliche Grenzen der Engine: Das 16-Bit-Ergebnis einer 45-MP-Reihe (272 MB)
    // überschreitet die Standardgrenze des `image`-Crates.
    let nicht_lesbar =
        |e: &dyn std::fmt::Display| KernFehler::Eingabe(format!("Ergebnisbild nicht lesbar: {e}"));
    // Das TIFF der Engine: Streifen parallel entpackt, dieselben Werte; sonst allgemein.
    let gross = match fokus_stapler::reihe::tiff16_lesen(bild) {
        Some(b) => image::DynamicImage::ImageRgb16(b),
        None => fokus_stapler::reihe::bildleser(bild)
            .map_err(|e| nicht_lesbar(&e))?
            .decode()
            .map_err(|e| nicht_lesbar(&e))?,
    };
    let klein = if gross.width().max(gross.height()) > VORSCHAU_KANTE {
        gross.thumbnail(VORSCHAU_KANTE, VORSCHAU_KANTE)
    } else {
        gross
    };
    vorschau_speichern(&klein.into_rgb8(), ziel)
}

/// `vorschau.png` aus einem 16-Bit-Bild im Speicher (etwa der Retuscheebene), sonst wie
/// [`vorschau_schreiben`]. Verkleinert ohne Kopie des großen Bildes.
pub(crate) fn vorschau_aus_puffer(
    gross: &image::ImageBuffer<image::Rgb<u16>, &[u16]>,
    ziel: &Path,
) -> Result<(), KernFehler> {
    let (b, h) = gross.dimensions();
    let lang = b.max(h);
    let klein = if lang > VORSCHAU_KANTE {
        // Seitenverhältnis wie `DynamicImage::thumbnail`: lange Kante genau VORSCHAU_KANTE.
        let mass = |seite: u32| {
            u32::try_from(u64::from(seite) * u64::from(VORSCHAU_KANTE) / u64::from(lang))
                .unwrap_or(VORSCHAU_KANTE)
                .max(1)
        };
        image::imageops::thumbnail(gross, mass(b), mass(h))
    } else {
        // Klein genug: die Kopie kostet höchstens eine Vorschaugröße.
        image::ImageBuffer::from_raw(b, h, gross.as_raw().to_vec())
            .ok_or_else(|| KernFehler::Eingabe("Bilddaten unstimmig".into()))?
    };
    vorschau_speichern(&image::DynamicImage::ImageRgb16(klein).into_rgb8(), ziel)
}

/// Schreibt die fertige 8-Bit-Vorschau atomar (temporäre Datei, dann `rename`).
fn vorschau_speichern(rgb: &image::RgbImage, ziel: &Path) -> Result<(), KernFehler> {
    static ZAEHLER: AtomicU64 = AtomicU64::new(0);
    let temp = ziel.with_extension(format!(
        "png.{}-{}.tmp",
        std::process::id(),
        ZAEHLER.fetch_add(1, Ordering::Relaxed)
    ));
    let geschrieben = rgb
        .save_with_format(&temp, image::ImageFormat::Png)
        .map_err(|e| KernFehler::Eingabe(format!("Vorschau nicht schreibbar: {e}")))
        .and_then(|()| fs::rename(&temp, ziel).map_err(KernFehler::from));
    if geschrieben.is_err() {
        // Halbe Datei wegräumen; der eigentliche Fehler wird zurückgegeben.
        let _ = fs::remove_file(&temp);
    }
    geschrieben
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stufen_werden_gewichtet_und_steigen() {
        let mut letzter = 0.0;
        for (stufe, e, g) in [
            (Stufe::Entwickeln, 1, 4),
            (Stufe::Entwickeln, 4, 4),
            (Stufe::Ausrichten, 4, 4),
            (Stufe::Schaerfe, 2, 4),
            (Stufe::FusionPyramide, 10, 20),
            (Stufe::FusionPyramide, 20, 20),
            (Stufe::FusionGewichtet, 20, 20),
            (Stufe::FusionTiefenkarte, 20, 20),
            (Stufe::Schreiben, 1, 1),
        ] {
            let s = abbilden(stufe, e, g);
            assert!(s.anteil >= letzter, "{stufe:?} {e}/{g}: {}", s.anteil);
            letzter = s.anteil;
        }
        assert!((letzter - 1.0).abs() < 1e-6);
        for stufe in [
            Stufe::FusionTiefe,
            Stufe::FusionGewichtet,
            Stufe::FusionTiefenkarte,
        ] {
            assert_eq!(abbilden(stufe, 0, 1).schritt, Schritt::Verschmelzen);
        }
        assert!((abbilden(Stufe::Entwickeln, 2, 4).anteil - 0.15).abs() < 1e-6);
        assert!(abbilden(Stufe::Schaerfe, 0, 0).anteil.is_finite());
    }

    #[test]
    fn vorschau_lange_kante_1024() {
        let o = std::env::temp_dir().join(format!("kern-vorschau-1024-{}", std::process::id()));
        fs::create_dir_all(&o).unwrap_or_else(|e| panic!("{e}"));
        for ((b, h), erwartet) in [
            ((2000, 1500), (1024, 768)),
            ((1500, 3000), (512, 1024)),
            ((1024, 700), (1024, 700)),
            // 45-MP-Ergebnis (272 MB als 16-Bit-TIFF): scheiterte an der Standardgrenze
            // des `image`-Crates, bevor die Grenzen der Engine galten.
            ((8256, 5504), (1024, 683)),
        ] {
            let quelle = o.join(format!("bild-{b}x{h}.tiff"));
            let ziel = o.join(format!("vorschau-{b}x{h}.png"));
            image::ImageBuffer::<image::Rgb<u16>, _>::from_fn(b, h, |x, _| {
                image::Rgb([if x < b / 2 { 65535 } else { 0 }, 32896, 0])
            })
            .save(&quelle)
            .unwrap_or_else(|e| panic!("{e}"));
            vorschau_schreiben(&quelle, &ziel).unwrap_or_else(|e| panic!("{e}"));
            let v = image::open(&ziel).unwrap_or_else(|e| panic!("{e}"));
            assert!(matches!(v, image::DynamicImage::ImageRgb8(_)));
            assert_eq!((v.width(), v.height()), erwartet, "{b}×{h}");
            let rgb = v.into_rgb8();
            assert_eq!(rgb.get_pixel(0, 0).0, [255, 128, 0]);
            assert_eq!(rgb.get_pixel(erwartet.0 - 1, 0).0, [0, 128, 0]);
            let _ = fs::remove_file(&quelle);
        }
        let _ = fs::remove_dir_all(&o);
    }

    #[test]
    fn melder_faellt_nicht_zurueck() {
        let m = Melder {
            abbruch: Arc::new(AtomicBool::new(false)),
            stand: Arc::new(Mutex::new(Stand {
                schritt: Schritt::Laden,
                anteil: 0.0,
            })),
            hinweise: Mutex::new(Vec::new()),
        };
        m.hinweis("eins");
        m.hinweis("zwei");
        m.hinweis("eins");
        assert_eq!(m.hinweise(), ["eins", "zwei"]);
        m.stufe(Stufe::Schaerfe, 4, 4);
        m.stufe(Stufe::Entwickeln, 1, 4);
        let s = *m
            .stand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(s.schritt, Schritt::Schaerfe);
        assert!(!m.abgebrochen());
        m.abbruch.store(true, Ordering::Relaxed);
        assert!(m.abgebrochen());
    }

    #[test]
    fn grundbelichtung_nach_art_der_quellen() {
        let p = |s: &str| PathBuf::from(s);
        let raw = fokus_stapler::Ausgabe::default().belichtung_ev;
        assert!(
            (raw - 2.0).abs() < f32::EPSILON,
            "Engine-Standard geändert: {raw}"
        );
        assert!(grundbelichtung_ev(&[p("a.jpg"), p("b.TIF"), p("c.png")]).abs() < f32::EPSILON);
        assert!((grundbelichtung_ev(&[p("a.CR3"), p("b.cr3")]) - raw).abs() < f32::EPSILON);
        assert!((grundbelichtung_ev(&[p("a.jpg"), p("b.nef")]) - raw).abs() < f32::EPSILON);
    }

    #[test]
    fn optionen_tragen_ausrichten_und_belichtung() {
        let jpeg = [PathBuf::from("a.jpg"), PathBuf::from("b.jpg")];
        let roh = [PathBuf::from("a.cr3"), PathBuf::from("b.cr3")];
        let mut e = Einstellungen {
            ausrichten: false,
            belichtung_ev: 0.5,
            ..Einstellungen::default()
        };
        for methode in [
            crate::Methode::Gewichtet,
            crate::Methode::Tiefenkarte,
            crate::Methode::Pyramide,
        ] {
            e.regler.methode = methode;
            let o = optionen_fuer(&e, &jpeg).unwrap_or_else(|f| panic!("{f}"));
            assert!(!o.ausrichten, "{methode:?}");
            assert!((o.ausgabe.belichtung_ev - 0.5).abs() < 1e-6);
            let o = optionen_fuer(&e, &roh).unwrap_or_else(|f| panic!("{f}"));
            assert!((o.ausgabe.belichtung_ev - 2.5).abs() < 1e-6);
        }
        e.ausrichten = true;
        assert!(optionen_fuer(&e, &jpeg).is_ok_and(|o| o.ausrichten));
        // Grundbelichtung + Korrektur über der Engine-Grenze: sofort abgelehnt.
        e.belichtung_ev = 19.0;
        assert!(optionen_fuer(&e, &jpeg).is_ok());
        assert!(optionen_fuer(&e, &roh).is_err());
        e.belichtung_ev = f32::NAN;
        assert!(optionen_fuer(&e, &jpeg).is_err());
    }
}
