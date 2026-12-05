//! Retusche-Pinsel in der Oberfläche: Werkzeug an/aus (B), Quelle (gewähltes Quellbild
//! oder per Rechtsklick ein anderes Ergebnis), Größe (`[` `]` oder Regler), Härte,
//! Pinselkreis, Malen mit live sichtbarem Ergebnis, Strg+Z / Strg+Umschalt+Z,
//! „Retusche verwerfen“.
//!
//! Gerechnet wird in [`studio_kern::retusche`]. Im Zeichenthread läuft nur das Malen
//! selbst; alles, was ein Bild ganz liest, schreibt oder neu rechnet, läuft im Hintergrund
//! (oder sofort, wenn [`Zustand::sofort`]):
//! - Laden der Retusche samt Umrechnung der Anzeigekacheln auf 8 Bit,
//! - Vorbereiten einer Quelle (beim ersten Gebrauch rechnet die Engine das ausgerichtete
//!   Quellbild; die Momentaufnahme eines anderen Ergebnisses wird dort geschrieben),
//! - Rückgängig und Wiederholen: Die Retusche wandert dazu in einen eigenen Thread (samt
//!   Lesen nicht zwischengespeicherter Quellen von der Platte) und kommt mit den neu
//!   umgerechneten Kacheln zurück; währenddessen ist der Pinsel gesperrt, weitere
//!   Strg+Z warten in einer Reihe,
//! - Schreiben (entprellt, vor Export und „Speichern unter“, beim Ergebniswechsel) und
//!   Verwerfen: ein einziger Schreibthread arbeitet die Aufträge der Reihe nach ab, damit
//!   ein älterer Stand nie einen neueren überschreibt. Export und „Speichern unter“ warten
//!   ohne Blockieren auf ihn (Status „Speichert …“, Knopf gesperrt) und laufen erst nach
//!   erfolgreichem Schreiben weiter; scheitert es, werden sie abgebrochen.
//!
//! Blockierend warten nur Schließen, Sitzungswechsel und Löschen eines Ergebnisses, damit
//! danach sicher niemand mehr in die Ordner schreibt.
//!
//! Auf der GPU liegt das retuschierte Bild in eigenen Kacheln; nach einem Pinselschritt
//! werden nur die berührten Kacheln neu hochgeladen.
use crate::{
    app::{Aktion, Anzeige, App},
    texte::{Sprache, T},
};
use egui::{Color32, ColorImage, Key, KeyboardShortcut, Modifiers, RichText, Sense, Vec2};
use fokus_gestaltung::{
    bild::Kachel,
    komponenten as k,
    stil::{self, abstand},
};
use fokus_texte::Stufe;
use std::{
    collections::VecDeque,
    sync::{mpsc, Arc},
    time::Instant,
};
use studio_kern::{
    export::RETUSCHE_ERGEBNIS,
    retusche::{self, Bild16, Pinsel, Quelle, Rechteck, Retusche},
};

/// Kachelkante der Anzeige in Bildpixeln.
pub const KACHEL: usize = 512;
/// Pixel an Anzeigekacheln, die nach dem Laden je Bild an die GPU gehen. Alle auf einmal
/// kosteten bei 24 MP (96 MB RGBA) einen Schritt von 48–54 ms samt Übergabe an wgpu
/// (`schritt_mit_gpu_upload_bei_24_mp` in `tests/retusche_tempo_app.rs`), bei 45 MP
/// entsprechend mehr; 4 MP sind 16 MB je Bild.
pub const HOCHLADEN_JE_BILD: usize = 4 * 1024 * 1024;
/// Ruhezeit nach dem letzten Strich, bevor die Retusche geschrieben wird.
pub const SPEICHERN_NACH_S: f64 = 1.5;
/// Pause nach einem gescheiterten Speichern bis zum nächsten Versuch.
pub const SPEICHERN_WIEDER_NACH_S: f64 = 10.0;
/// Faktor je Druck auf `[` bzw. `]`.
pub const GROESSE_SCHRITT: f32 = 1.2;
/// Standarddurchmesser des Pinsels am Bildschirm, in Punkten (logischen Pixeln).
///
/// Die Größe wird am Schirm geführt, nicht in Bildpixeln: Ein fester Wert in Bildpixeln
/// ist bei eingepasstem 24-MP-Bild winzig (60 Bildpixel ≈ 8 px am Schirm) und bei
/// 100 % riesig; 2 % der langen Kante wären eingepasst auch nur ≈ 18 px. Am Schirm
/// gemessen trifft der Pinsel bei jedem Zoom dieselbe Handbewegung. In Bildpixel
/// umgerechnet wird beim Strichbeginn ([`bildgroesse`]); der gespeicherte Strich trägt
/// wie bisher Bildpixel. Punkte statt physischer Pixel, damit der Pinselkreis auf
/// HiDPI-Schirmen im Verhältnis zur übrigen Oberfläche gleich groß bleibt.
pub const SCHIRM_STANDARD: f32 = 40.0;
/// Bereich der Pinselgröße am Schirm in Punkten.
pub const SCHIRM: std::ops::RangeInclusive<f32> = 4.0..=800.0;

pub const STRG_Z: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
pub const STRG_UMSCHALT_Z: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);

type Antwort<T> = mpsc::Receiver<Result<T, String>>;
type Job = Box<dyn FnOnce() + Send>;
/// Geladene Retusche samt fertig umgerechneten Anzeigekacheln.
type Geladen = (Retusche, Vec<ColorImage>);

/// Rückgängig oder Wiederholen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Richtung {
    Zurueck,
    Vor,
}

/// Ergebnis eines Schritts im Hintergrund: die Retusche selbst, die neu umgerechneten
/// Anzeigekacheln (Index in `Offen::kacheln`) und eine Meldung.
struct Schritt {
    retusche: Retusche,
    kacheln: Vec<(usize, ColorImage)>,
    geaendert: bool,
    meldung: Option<(Stufe, String)>,
}

/// Geöffnete Retusche des aktiven Ergebnisses samt Anzeigekacheln.
struct Offen {
    nummer: u32,
    /// `None`, solange ein Rückgängig oder Wiederholen im Hintergrund rechnet.
    retusche: Option<Retusche>,
    kacheln: Vec<Kachel>,
    bereiche: Vec<Rechteck>,
    groesse: Vec2,
    /// Seit dem letzten Bild bemalte Pixel (je Strecke und Kachelzeile des Kerns ein
    /// Rechteck, siehe [`Retusche::zuletzt_veraendert`]).
    schmutzig: Vec<Rechteck>,
    geaendert_um: f64,
    /// Laufender Schritt im Hintergrund.
    rechnet: Option<Antwort<Schritt>>,
    /// Während eines Schritts gedrückte weitere Strg+Z / Strg+Umschalt+Z.
    reihe: VecDeque<Richtung>,
    /// Erfolgreich geschriebener Stand, der beim Zurückkommen der Retusche als gespeichert
    /// markiert wird (das Schreiben endete, während sie rechnete).
    gespeichert_bis: Option<u64>,
    /// Nach dem Laden noch nicht an egui übergebene Anzeigekacheln (für die Bereiche ab
    /// `kacheln.len()`). Sie werden über mehrere Bilder verteilt hochgeladen
    /// ([`HOCHLADEN_JE_BILD`]); bis dahin zeigt die Fläche das Ergebnis ohne Pinsel.
    hochladen: VecDeque<ColorImage>,
}

/// Was der Schreibthread für ein Ergebnis tut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Schreibart {
    /// Speicherstand mit diesem Änderungszähler.
    Speichern {
        stand: u64,
    },
    Verwerfen,
}

/// Antwort des Schreibthreads.
struct Schreibantwort {
    /// `retuschiert` des Ergebnisses danach, soweit bekannt.
    retuschiert: Option<bool>,
    fehler: Option<String>,
}

struct Schreibauftrag {
    nummer: u32,
    art: Schreibart,
    rx: mpsc::Receiver<Schreibantwort>,
}

/// Zustand des Pinsels in der App.
pub struct Zustand {
    /// Werkzeug Pinsel aktiv.
    pub an: bool,
    /// Härte des Pinsels; `groesse` ist die Größe des letzten Strichs in Bildpixeln
    /// (umgerechnet aus [`Zustand::schirm`] beim Strichbeginn).
    pub pinsel: Pinsel,
    /// Pinseldurchmesser am Bildschirm in Punkten (siehe [`SCHIRM_STANDARD`]).
    pub schirm: f32,
    /// Per Rechtsklick gewähltes Ergebnis als Quelle; sonst das gewählte Quellbild.
    pub ergebnis_quelle: Option<u32>,
    /// Laden und Speichern sofort im Zeichenthread (Tests).
    pub sofort: bool,
    /// „Retusche verwerfen“ wartet auf Bestätigung.
    pub verwerfen_frage: bool,
    offen: Option<Offen>,
    laden: Option<(u32, Antwort<Geladen>)>,
    quelle: Option<(u32, Quelle, Antwort<Bild16>)>,
    /// Fehler beim Laden (`None`) oder einer Quelle, je Ergebnis.
    fehler: Option<(u32, Option<Quelle>, String)>,
    /// Aufträge im Schreibthread, älteste zuerst.
    schreiben: VecDeque<Schreibauftrag>,
    /// Eingang des Schreibthreads (beim ersten Auftrag gestartet).
    schreiber: Option<mpsc::Sender<Job>>,
    /// Export oder „Speichern unter“ wartet auf das Schreiben der Retusche dieses
    /// Ergebnisses und wird danach als Aktion erneut ausgeführt.
    folge: Option<(u32, Aktion)>,
    letzte_auswahl: Option<usize>,
    /// Zoom der Bildfläche im letzten Bild (Punkte je Bildpixel), für die Anzeige der
    /// Pinselgröße in Bildpixeln.
    zoom: Option<f32>,
    /// Vorbereitungen von Quellen, deren Retusche schon geschlossen ist. Sie schreiben noch
    /// in `<ergebnis>/retusche/quellen/`; Löschen und Verwerfen warten auf sie.
    verwaist: Vec<(u32, Antwort<Bild16>)>,
    /// Ladevorgänge, deren Ergebnis niemand mehr abholt. `Retusche::oeffnen` kann beim
    /// Nachrechnen ebenfalls Quellen in `retusche/quellen/` ablegen.
    verwaist_laden: Vec<(u32, Antwort<Geladen>)>,
}

impl Default for Zustand {
    fn default() -> Self {
        Self {
            an: false,
            pinsel: Pinsel::default(),
            schirm: SCHIRM_STANDARD,
            ergebnis_quelle: None,
            sofort: false,
            verwerfen_frage: false,
            offen: None,
            laden: None,
            quelle: None,
            fehler: None,
            schreiben: VecDeque::new(),
            schreiber: None,
            folge: None,
            letzte_auswahl: None,
            zoom: None,
            verwaist: Vec::new(),
            verwaist_laden: Vec::new(),
        }
    }
}

impl Zustand {
    /// Leerer Zustand; `sofort` wie [`crate::app::Start::sofort`].
    #[must_use]
    pub fn mit_sofort(sofort: bool) -> Self {
        Self {
            sofort,
            ..Self::default()
        }
    }
    /// Nummer des Ergebnisses, dessen Retusche geöffnet ist.
    #[must_use]
    pub fn offen_nummer(&self) -> Option<u32> {
        self.offen.as_ref().map(|o| o.nummer)
    }
    /// Geöffnete Retusche (für Anzeige und Tests); `None` auch, solange ein Rückgängig
    /// oder Wiederholen im Hintergrund rechnet.
    #[must_use]
    pub fn retusche(&self) -> Option<&Retusche> {
        self.offen.as_ref().and_then(|o| o.retusche.as_ref())
    }
    /// Ein Schritt ist zurückzunehmen (oder ein Schritt rechnet gerade; ein weiterer
    /// Druck wird dann eingereiht).
    #[must_use]
    pub fn kann_rueckgaengig(&self) -> bool {
        self.rechnet() || self.retusche().is_some_and(Retusche::kann_rueckgaengig)
    }
    /// Ein Schritt ist wiederherzustellen (oder ein Schritt rechnet gerade).
    #[must_use]
    pub fn kann_wiederholen(&self) -> bool {
        self.rechnet() || self.retusche().is_some_and(Retusche::kann_wiederholen)
    }
    /// Rückgängig oder Wiederholen rechnet im Hintergrund.
    #[must_use]
    pub fn rechnet(&self) -> bool {
        self.offen.as_ref().is_some_and(|o| o.rechnet.is_some())
    }
    /// Schreibt der Schreibthread gerade oder wartet ein Export auf ihn?
    #[must_use]
    pub fn speichert(&self) -> bool {
        !self.schreiben.is_empty() || self.folge.is_some()
    }
    /// Laden, Vorbereiten, Rechnen, Schreiben oder ein wartender Export läuft noch.
    #[must_use]
    pub fn beschaeftigt(&self) -> bool {
        self.laden.is_some()
            || self.quelle.is_some()
            || self.rechnet()
            || self.speichert()
            || !self.verwaist.is_empty()
            || !self.verwaist_laden.is_empty()
    }

    /// Schreibt der Schreibthread (noch) für Ergebnis `nummer`?
    fn schreibt_fuer(&self, nummer: u32) -> bool {
        self.schreiben.iter().any(|s| s.nummer == nummer)
    }

    /// Reiht eine Arbeit beim Schreibthread ein (bei `sofort` gleich ausgeführt).
    fn schreibauftrag(
        &mut self,
        nummer: u32,
        art: Schreibart,
        f: impl FnOnce() -> Schreibantwort + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.schreiben.push_back(Schreibauftrag { nummer, art, rx });
        if self.sofort {
            let _ = tx.send(f());
            return;
        }
        let job: Job = Box::new(move || {
            let beginn = Instant::now();
            let antwort = f();
            crate::protokoll::zeile(|| {
                format!(
                    "retusche {art:?} ergebnis {nummer}: {}",
                    crate::protokoll::ms(beginn.elapsed())
                )
            });
            let _ = tx.send(antwort);
        });
        let job = match &self.schreiber {
            Some(s) => match s.send(job) {
                Ok(()) => return,
                // Der Thread ist weg (Absturz in einem Auftrag): neu starten.
                Err(mpsc::SendError(job)) => job,
            },
            None => job,
        };
        let (stx, srx) = mpsc::channel::<Job>();
        let gestartet = std::thread::Builder::new()
            .name("retusche-schreiber".into())
            .spawn(move || {
                for j in srx {
                    j();
                }
            });
        match gestartet {
            Ok(_) => {
                // Scheitert das Senden, fällt der Auftrag weg: Die Antwort meldet dann
                // „Abbruch“, der Stand bleibt „geändert“.
                let _ = stx.send(job);
                self.schreiber = Some(stx);
            }
            // Ohne Thread schreibt der Zeichenthread selbst; besser kurz stehen als
            // Striche verlieren.
            Err(_) => job(),
        }
    }

    /// Wartet auf alle Vorbereitungen von Quellen und alle Ladevorgänge für Ergebnis
    /// `nummer` (aktive und verwaiste), damit danach niemand mehr in dessen Ordner schreibt.
    /// Ein abgewartetes Laden wird verworfen.
    fn vorbereitung_abwarten(&mut self, nummer: u32) {
        for warten in self.vorbereitungen_nehmen(nummer) {
            warten();
        }
    }

    /// Nimmt alle Vorbereitungen und Ladevorgänge für Ergebnis `nummer` heraus; jede
    /// gelieferte Funktion wartet auf einen davon (auch in einem anderen Thread).
    fn vorbereitungen_nehmen(&mut self, nummer: u32) -> Vec<Job> {
        let mut warten: Vec<Job> = Vec::new();
        if self.quelle.as_ref().is_some_and(|(n, _, _)| *n == nummer) {
            if let Some((_, _, rx)) = self.quelle.take() {
                warten.push(Box::new(move || {
                    let _ = rx.recv();
                }));
            }
        }
        let (fuer, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.verwaist)
            .into_iter()
            .partition(|(n, _)| *n == nummer);
        self.verwaist = rest;
        for (_, rx) in fuer {
            warten.push(Box::new(move || {
                let _ = rx.recv();
            }));
        }
        if self.laden.as_ref().is_some_and(|(n, _)| *n == nummer) {
            if let Some((_, rx)) = self.laden.take() {
                warten.push(Box::new(move || {
                    let _ = rx.recv();
                }));
            }
        }
        let (fuer, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.verwaist_laden)
            .into_iter()
            .partition(|(n, _)| *n == nummer);
        self.verwaist_laden = rest;
        for (_, rx) in fuer {
            warten.push(Box::new(move || {
                let _ = rx.recv();
            }));
        }
        warten
    }

    /// Fertige verwaiste Vorbereitungen vergessen (ihre Bilder gibt ein eigener Thread
    /// frei).
    fn verwaiste_aufraeumen(&mut self) {
        let sofort = self.sofort;
        self.verwaist.retain(|(_, rx)| match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => true,
            Ok(b) => {
                freigeben(sofort, b);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        self.verwaist_laden.retain(|(_, rx)| match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => true,
            Ok(b) => {
                freigeben(sofort, b);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
    }

    /// Schließt die offene Retusche und liefert einen noch laufenden Schritt. Ebene,
    /// Grundbild, Zweitpuffer und Quellen (bei 24 MP über 1 GB) gibt ein eigener Thread
    /// frei. Im Zeichenthread kostete das beim Verwerfen bis 333 ms (längstes Bild in
    /// `tests/retusche_tempo_app.rs`, Release, 24-MP-Stapel, unter Last ≈ 55).
    fn offen_schliessen(&mut self) -> Option<Antwort<Schritt>> {
        let mut o = self.offen.take()?;
        if let Some(r) = o.retusche.take() {
            freigeben(self.sofort, r);
        }
        o.rechnet.take()
    }
}

/// Gibt einen großen Wert in einem eigenen Thread frei (bei `sofort` gleich hier).
fn freigeben<T: Send + 'static>(sofort: bool, wert: T) {
    if sofort {
        drop(wert);
        return;
    }
    // Lässt sich kein Thread starten, fällt der Wert mit dem Fehler hier.
    let _ = std::thread::Builder::new()
        .name("retusche-freigabe".into())
        .spawn(move || drop(wert));
}

/// Hintergrundauftrag; bei `sofort` gleich ausgeführt.
fn auftrag<T: Send + 'static>(
    sofort: bool,
    was: &'static str,
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Antwort<T> {
    let (tx, rx) = mpsc::channel();
    if sofort {
        let _ = tx.send(f());
    } else {
        let ersatz = tx.clone();
        let gestartet = std::thread::Builder::new()
            .name("retusche".into())
            .spawn(move || {
                let beginn = Instant::now();
                let antwort = f();
                crate::protokoll::zeile(|| {
                    format!("retusche {was}: {}", crate::protokoll::ms(beginn.elapsed()))
                });
                let _ = tx.send(antwort);
            });
        if let Err(e) = gestartet {
            let _ = ersatz.send(Err(format!("Hintergrundarbeit nicht startbar: {e}")));
        }
    }
    rx
}

/// Größter Pinseldurchmesser in Bildpixeln beim Malen in der Oberfläche.
///
/// Gemalt wird im Zeichenthread, und die Arbeit je Bild wächst mit der Pinselfläche in
/// Bildpixeln (ein weicher Pinsel ändert bei jeder Bewegung die ganze vordere Hälfte
/// seines Kreises). Da die Größe am Schirm geführt wird, ergäbe weites Herauszoomen sonst
/// beliebig große Pinsel. Gemessen (Release, 24 MP synthetisch, eingepasst, 16 Kerne, Last
/// 17–30 durch andere Builds, schwankt stark) mit `cargo test --release -p studio-app
/// --test retusche_tempo_app -- --ignored grosse_pinsel`, längstes Bild ohne diese Grenze:
/// 1463 Bildpixel 40–46 ms, 2925 Bildpixel 145–183 ms, 4000 Bildpixel 253–266 ms; und mit
/// `cargo test --release -p studio-kern --test retusche_tempo -- --ignored grosser`, nur
/// Malen je Strecke (Median/längste): 1500 px 7/9 ms, 3000 px 21/27 ms, 4000 px 38/67 ms;
/// dazu kommt das Umrechnen der Anzeige. Später nachgemessen (gleicher Test mit `--test-threads=1`, Last 9–14, zwei Läufe): 1463
/// Bildpixel 10,1–10,4 ms, an der Grenze 1500 Bildpixel 9,0–10,0 ms, Malen allein je
/// Schritt (Zeitprotokoll `retusche malen`) höchstens 5,7–6,1 ms; der Abstand zu den
/// 40–46 ms oben ist nicht aufgeschlüsselt (Last, Stand des Codes). 1500 Bildpixel lassen so Spielraum für
/// Lastspitzen, sind ein Viertel der Breite eines 24-MP-Bildes und reichen für Retusche
/// weit aus. Der Kern ([`retusche::GROESSE`]) erlaubt beim Nachrechnen gespeicherter
/// Striche mehr.
pub const BILD_MAX: f32 = 1500.0;

/// Durchmesser in Bildpixeln für `schirm` Punkte am Schirm bei Zoom `z` (Punkte je
/// Bildpixel), begrenzt auf [`retusche::GROESSE`] und [`BILD_MAX`].
#[must_use]
pub fn bildgroesse(schirm: f32, z: f32) -> f32 {
    let g = if z.is_finite() && z > 0.0 {
        schirm / z
    } else {
        schirm
    };
    g.clamp(
        *retusche::GROESSE.start(),
        retusche::GROESSE.end().min(BILD_MAX),
    )
}

/// Quelle des nächsten Strichs für das aktive Ergebnis, sonst der Grund der Sperre.
///
/// # Errors
/// Klartext, warum gerade keine Quelle gilt.
pub fn quelle(app: &App) -> Result<(u32, Quelle), String> {
    let (Some(s), Some(e)) = (&app.sitzung, app.aktiv.and_then(|n| app.ergebnis(n))) else {
        return Err(app.t(T::SperreErgebnis).into());
    };
    if let Some(n) = app.retusche.ergebnis_quelle {
        if n == e.nummer {
            return Err(app.tf(T::QuelleEigene, &[("n", &n)]));
        }
        if app.ergebnis(n).is_none() {
            return Err(app.tf(T::ErgebnisWeg, &[("n", &n)]));
        }
        return Ok((e.nummer, Quelle::Ergebnis { nummer: n }));
    }
    let Some(i) = app.auswahl else {
        return Err(app.t(T::QuellbildAlsQuelle).into());
    };
    let pfad = s
        .quellen
        .get(i)
        .map(|q| &q.pfad)
        .ok_or_else(|| app.t(T::QuellbildAlsQuelle).to_owned())?;
    match e.quellen.iter().position(|p| p == pfad) {
        Some(index) => Ok((e.nummer, Quelle::Quellbild { index })),
        None => Err(app.tf(
            T::QuellbildNichtAktiv,
            &[("nr", &format!("{:03}", i + 1)), ("n", &e.nummer)],
        )),
    }
}

fn quelle_name(app: &App, q: Quelle) -> String {
    match q {
        Quelle::Ergebnis { nummer } => app.tf(T::ErgebnisN, &[("n", &nummer)]),
        Quelle::Quellbild { .. } => app.auswahl.map_or_else(
            || app.t(T::Quellbild).into(),
            |i| app.tf(T::QuelleNr, &[("nr", &format!("{:03}", i + 1))]),
        ),
    }
}

/// Text, solange Export oder „Speichern unter“ auf das Schreiben der Retusche warten
/// (Deutsch; die Oberfläche nimmt [`T::RetuscheSpeichert`] in ihrer Sprache).
pub const SPEICHERT: &str = "Retusche wird gespeichert …";

/// Warum Export und „Speichern unter“ gerade nicht gehen; `None` heißt: gehen.
#[must_use]
pub fn ausgabe_sperre(app: &App) -> Option<&'static str> {
    app.retusche
        .folge
        .is_some()
        .then(|| app.t(T::RetuscheSpeichert))
}

/// Warum der Pinsel gerade nicht malt; `None` heißt: malt.
#[must_use]
pub fn sperre(app: &App) -> Option<String> {
    let (nummer, q) = match quelle(app) {
        Ok(x) => x,
        Err(e) => return Some(e),
    };
    let z = &app.retusche;
    if z.folge.is_some() {
        return Some(app.t(T::RetuscheSpeichert).into());
    }
    if let Some((n, wo, text)) = &z.fehler {
        if *n == nummer && (wo.is_none() || *wo == Some(q)) {
            // Fehler aus dem Kern (Quelle vorbereiten, bereitlegen) stehen deutsch hier;
            // bekannte Meldungen erscheinen in der Sprache der Oberfläche, auch nach
            // einem Sprachwechsel.
            return Some(app.fremd(text));
        }
    }
    match &z.offen {
        Some(o) if o.nummer == nummer && !o.hochladen.is_empty() => {
            Some(app.t(T::RetuscheLaedt).into())
        }
        Some(o) if o.nummer == nummer => match &o.retusche {
            None => Some(app.t(T::RueckgaengigRechnet).into()),
            Some(r) if r.hat_quelle(q) => None,
            Some(_) => Some(app.t(T::QuelleVorbereitet).into()),
        },
        _ => Some(app.t(T::RetuscheLaedt).into()),
    }
}

/// Zeigt die Bildfläche gerade die geöffnete Retusche?
#[must_use]
pub fn zeigt_hier(app: &App) -> bool {
    !app.ansicht.vergleich
        && matches!(app.anzeige, Anzeige::Ergebnis(n)
            if app.retusche.offen.as_ref().is_some_and(|o| o.nummer == n && o.hochladen.is_empty()))
}

/// Pinsel an oder aus. Beim Einschalten zeigt die Fläche das aktive Ergebnis.
pub fn umschalten(app: &mut App) {
    if app.retusche.an {
        app.retusche.an = false;
        app.retusche.verwerfen_frage = false;
        return;
    }
    let Some(n) = app.aktiv.filter(|n| app.ergebnis(*n).is_some()) else {
        app.melden(Stufe::Hinweis, app.t(T::PinselErstErgebnis));
        return;
    };
    app.retusche.an = true;
    app.anzeige = Anzeige::Ergebnis(n);
    app.ansicht.vergleich = false;
}

/// Rechtsklick „Als Retuschequelle“ in der Ausgabeliste.
pub fn als_quelle(app: &mut App, nummer: u32) {
    app.retusche.ergebnis_quelle = Some(nummer);
    match quelle(app) {
        Ok(_) => app.melden(
            Stufe::Hinweis,
            app.tf(T::IstRetuschequelle, &[("n", &nummer)]),
        ),
        Err(e) => app.melden(Stufe::Hinweis, e),
    }
}

/// Tastenkürzel des Pinsels; vor den Panels aufrufen.
pub fn tastatur(ctx: &egui::Context, app: &mut App) {
    // Ein Textfeld (etwa der Dateiname beim Speichern) behält Strg+Z für sich.
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    // Strg+Z passt in egui auch bei gedrückter Umschalttaste, darum zuerst Wiederholen.
    if ctx.input_mut(|i| i.consume_shortcut(&STRG_UMSCHALT_Z)) {
        wiederholen(app);
    }
    if ctx.input_mut(|i| i.consume_shortcut(&STRG_Z)) {
        rueckgaengig(app);
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::B)) {
        umschalten(app);
    }
    if !app.retusche.an {
        return;
    }
    // Über Textereignisse, weil `[` und `]` auf deutscher Tastatur AltGr brauchen.
    let schritte: i32 = ctx.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::Text(t) if t == "[" => -1,
                egui::Event::Text(t) if t == "]" => 1,
                _ => 0,
            })
            .sum()
    });
    if schritte != 0 {
        let g = app.retusche.schirm * GROESSE_SCHRITT.powi(schritte);
        app.retusche.schirm = g.clamp(*SCHIRM.start(), *SCHIRM.end());
    }
}

/// Nimmt den letzten Strich zurück (im Hintergrund).
pub fn rueckgaengig(app: &mut App) {
    schritt(app, Richtung::Zurueck);
}

/// Stellt den zuletzt zurückgenommenen Strich wieder her (im Hintergrund).
pub fn wiederholen(app: &mut App) {
    schritt(app, Richtung::Vor);
}

fn schritt(app: &mut App, richtung: Richtung) {
    if app.retusche.folge.is_some() {
        app.melden(Stufe::Hinweis, app.t(T::RetuscheSpeichert));
        return;
    }
    let sofort = app.retusche.sofort;
    let sprache = app.sprache;
    let aktiv = app.aktiv;
    // Nur die Retusche des aktiven Ergebnisses; eine nach dem Wechsel noch offene (sie
    // wartet auf ihr Sichern) ist für den Benutzer nicht mehr zu sehen.
    let Some(o) = app
        .retusche
        .offen
        .as_mut()
        .filter(|o| Some(o.nummer) == aktiv)
    else {
        let text = match richtung {
            Richtung::Zurueck => T::NichtsZurueckPinsel,
            Richtung::Vor => T::NichtsZuWiederholen,
        };
        app.melden(Stufe::Hinweis, app.t(text));
        return;
    };
    // Rechnet schon ein Schritt oder fehlen noch Anzeigekacheln: einreihen.
    if o.retusche.is_none() || !o.hochladen.is_empty() {
        o.reihe.push_back(richtung);
        return;
    }
    schritt_starten(o, richtung, sofort, sprache);
    // Bei `sofort` liegt das Ergebnis schon vor.
    schritt_abholen(app, false);
}

/// Gibt die Retusche an einen Hintergrundthread, der den Schritt rechnet und die
/// betroffenen Anzeigekacheln umrechnet.
fn schritt_starten(o: &mut Offen, richtung: Richtung, sofort: bool, sprache: Sprache) {
    let Some(mut r) = o.retusche.take() else {
        return;
    };
    let bereiche = o.bereiche.clone();
    let was = match richtung {
        Richtung::Zurueck => "rückgängig",
        Richtung::Vor => "wiederholen",
    };
    o.rechnet = Some(auftrag(sofort, was, move || {
        let ergebnis = match richtung {
            Richtung::Zurueck => r.rueckgaengig(),
            Richtung::Vor => r.wiederholen(),
        };
        let (bereich, meldung) = match (ergebnis, richtung) {
            (Ok(Some(b)), _) => (b, None),
            (Ok(None), Richtung::Zurueck) => (
                Rechteck::LEER,
                Some((Stufe::Hinweis, T::NichtsZurueck.in_(sprache).to_owned())),
            ),
            (Ok(None), Richtung::Vor) => (
                Rechteck::LEER,
                Some((
                    Stufe::Hinweis,
                    T::NichtsZuWiederholen.in_(sprache).to_owned(),
                )),
            ),
            (Err(e), Richtung::Zurueck) => (
                Rechteck::LEER,
                Some((
                    Stufe::Warnung,
                    T::RueckgaengigNicht.f(
                        sprache,
                        &[("fehler", &crate::texte::fremdtext(sprache, &e.to_string()))],
                    ),
                )),
            ),
            (Err(e), Richtung::Vor) => (
                Rechteck::LEER,
                Some((
                    Stufe::Warnung,
                    T::WiederholenNicht.f(
                        sprache,
                        &[("fehler", &crate::texte::fremdtext(sprache, &e.to_string()))],
                    ),
                )),
            ),
        };
        let wahl: Vec<usize> = bereiche
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.geschnitten(bereich).leer())
            .map(|(i, _)| i)
            .collect();
        let bilder = kachelbilder(
            r.bild(),
            &wahl.iter().map(|i| bereiche[*i]).collect::<Vec<_>>(),
        );
        Ok(Schritt {
            kacheln: wahl.into_iter().zip(bilder).collect(),
            geaendert: !bereich.leer(),
            retusche: r,
            meldung,
        })
    }));
}

/// Holt einen fertigen Schritt ab (`blockieren`: wartet darauf) und startet den nächsten
/// eingereihten.
fn schritt_abholen(app: &mut App, blockieren: bool) {
    loop {
        let zeit = app.zeit;
        let sofort = app.retusche.sofort;
        let sprache = app.sprache;
        let Some(o) = &mut app.retusche.offen else {
            return;
        };
        let Some(rx) = &o.rechnet else { return };
        let antwort = if blockieren {
            rx.recv()
                .unwrap_or_else(|_| Err(T::Abbruch.in_(sprache).into()))
        } else {
            match rx.try_recv() {
                Ok(a) => a,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err(T::Abbruch.in_(sprache).into()),
            }
        };
        o.rechnet = None;
        match antwort {
            Ok(s) => {
                let mut r = s.retusche;
                if let Some(stand) = o.gespeichert_bis.take() {
                    r.als_gespeichert_markieren_bis(stand);
                }
                o.retusche = Some(r);
                for (i, bild) in s.kacheln {
                    if let Some(kachel) = o.kacheln.get_mut(i) {
                        kachel.textur.set(bild, egui::TextureOptions::LINEAR);
                    }
                }
                if s.geaendert {
                    o.geaendert_um = zeit;
                }
                if let Some(richtung) = o.reihe.pop_front() {
                    schritt_starten(o, richtung, sofort, sprache);
                }
                if let Some((stufe, text)) = s.meldung {
                    app.melden(stufe, text);
                }
            }
            Err(e) => {
                // Der Thread ist abgestürzt; die Retusche im Speicher ist verloren. Neu
                // laden (der letzte gespeicherte Stand gilt).
                let n = o.nummer;
                app.retusche.offen = None;
                let mut text = T::SchrittGescheitert.f(
                    sprache,
                    &[("n", &n), ("fehler", &crate::texte::fremdtext(sprache, &e))],
                );
                // Eine wartende Ausgabe liefe sonst mit dem Plattenstand ohne die
                // ungespeicherten Striche (`ausgabe_bereit` sieht keine offene Retusche mehr).
                if app.retusche.folge.as_ref().is_some_and(|(m, _)| *m == n) {
                    app.retusche.folge = None;
                    text.push_str(T::AusgabeAbgebrochen.in_(sprache));
                }
                app.melden(Stufe::Halt, text);
                return;
            }
        }
    }
}

/// Übernimmt fertige Aufträge des Schreibthreads in Reihenfolge (`blockieren`: alle
/// abwarten).
fn schreiben_abholen(app: &mut App, blockieren: bool) {
    while let Some(a) = app.retusche.schreiben.front() {
        let antwort = if blockieren {
            a.rx.recv().ok()
        } else {
            match a.rx.try_recv() {
                Ok(x) => Some(x),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        let (nummer, art) = (a.nummer, a.art);
        app.retusche.schreiben.pop_front();
        let antwort = antwort.unwrap_or(Schreibantwort {
            retuschiert: None,
            fehler: Some(app.t(T::Abbruch).into()),
        });
        geschrieben(app, nummer, art, antwort);
    }
}

fn geschrieben(app: &mut App, nummer: u32, art: Schreibart, antwort: Schreibantwort) {
    if let Some(r) = antwort.retuschiert {
        gespeichert(app, nummer, r);
    }
    let zeit = app.zeit;
    let sprache = app.sprache;
    let offen = app.retusche.offen.as_mut().filter(|o| o.nummer == nummer);
    let fehler = antwort.fehler.map(|f| crate::texte::fremdtext(sprache, &f));
    match (art, fehler) {
        (Schreibart::Speichern { stand }, None) => {
            if let Some(o) = offen {
                match &mut o.retusche {
                    Some(r) => r.als_gespeichert_markieren_bis(stand),
                    None => o.gespeichert_bis = Some(stand),
                }
            }
        }
        (Schreibart::Speichern { .. }, Some(grund)) => {
            // Der Stand bleibt „geändert“: späterer Versuch und Schreiben beim Schließen.
            let text = if let Some(o) = offen {
                o.geaendert_um = zeit + SPEICHERN_WIEDER_NACH_S;
                T::RetuscheNichtGespeichertVersuch.f(
                    sprache,
                    &[
                        ("grund", &grund),
                        ("s", &format!("{SPEICHERN_WIEDER_NACH_S:.0}")),
                    ],
                )
            } else {
                T::RetuscheErgebnisNichtGespeichert.f(sprache, &[("n", &nummer), ("grund", &grund)])
            };
            if app
                .retusche
                .folge
                .as_ref()
                .is_some_and(|(n, _)| *n == nummer)
            {
                app.retusche.folge = None;
                app.melden(
                    Stufe::Halt,
                    format!("{text}{}", T::AusgabeAbgebrochen.in_(sprache)),
                );
            } else {
                app.melden(Stufe::Halt, text);
            }
        }
        (Schreibart::Verwerfen, None) => {
            app.geaendert();
            app.melden(
                Stufe::Hinweis,
                T::RetuscheVerworfen.f(sprache, &[("n", &nummer)]),
            );
        }
        (Schreibart::Verwerfen, Some(grund)) => {
            // `retuschiert` kann schon zurückgesetzt sein (nur die Vorschau scheiterte).
            app.geaendert();
            app.melden(
                Stufe::Halt,
                T::RetuscheErgebnisFehler.f(sprache, &[("n", &nummer), ("grund", &grund)]),
            );
        }
    }
}

/// Nach dem Schreiben: Merkmal in der Sitzung setzen, alte Textur vergessen.
fn gespeichert(app: &mut App, nummer: u32, retuschiert: bool) {
    let Some(e) = app
        .sitzung
        .as_mut()
        .and_then(|s| s.ergebnisse.iter_mut().find(|e| e.nummer == nummer))
    else {
        return;
    };
    let pfad = e.ordner.join(RETUSCHE_ERGEBNIS);
    // Der Kern hat `vorschau.png` neu geschrieben: Miniatur in der Ausgabeliste neu laden.
    let vorschau = e.vorschau.clone();
    if e.retuschiert != retuschiert {
        e.retuschiert = retuschiert;
        app.geaendert();
    }
    app.texturen.vergessen(&pfad);
    app.texturen.vergessen(&vorschau);
}

/// Reiht das Schreiben des aktuellen Stands der geöffneten Retusche ein. Als gespeichert
/// gilt der Stand erst nach Erfolg (in [`geschrieben`]).
fn speichern_einreihen(z: &mut Zustand) {
    let Some(o) = &mut z.offen else { return };
    let Some(r) = &mut o.retusche else { return };
    let nummer = o.nummer;
    let beginn = Instant::now();
    // Teilt den Zweitpuffer der Retusche, statt 24 MP ganz zu kopieren.
    let stand = r.speicherstand_geteilt();
    crate::protokoll::zeile(|| {
        format!(
            "retusche speicherstand kopiert: {}",
            crate::protokoll::ms(beginn.elapsed())
        )
    });
    let art = Schreibart::Speichern {
        stand: stand.stand(),
    };
    z.schreibauftrag(nummer, art, move || match stand.schreiben() {
        Ok(r) => Schreibantwort {
            retuschiert: Some(r),
            fehler: None,
        },
        Err(e) => Schreibantwort {
            retuschiert: None,
            fehler: Some(e.to_string()),
        },
    });
}

/// Wartet blockierend auf einen laufenden Schritt und alle Schreibaufträge.
fn alles_abwarten(app: &mut App) {
    schritt_abholen(app, true);
    // Eingereihte Schritte: der Reihe nach, ebenfalls blockierend.
    while app.retusche.rechnet() {
        schritt_abholen(app, true);
    }
    schreiben_abholen(app, true);
}

/// Vor Export und „Speichern unter“ von Ergebnis `nummer`: Ist die Retusche geändert
/// (oder wird sie noch geschrieben), wird das Schreiben im Schreibthread eingereiht und
/// `danach` zurückgestellt; es läuft nach erfolgreichem Schreiben als Aktion erneut. Der
/// Zeichenthread wartet nicht. Liefert `true`, wenn die Ausgabe sofort weitergehen darf.
pub fn vor_ausgabe(app: &mut App, nummer: u32, danach: Aktion) -> bool {
    if app.retusche.folge.is_some() {
        app.melden(Stufe::Hinweis, app.t(T::RetuscheSpeichert));
        return false;
    }
    let geaendert = match app.retusche.offen.as_mut().filter(|o| o.nummer == nummer) {
        Some(o) => match &mut o.retusche {
            Some(r) => {
                r.strich_beenden();
                r.geaendert()
            }
            None => false,
        },
        None => false,
    };
    // Schreibt der Schreibthread noch einen älteren Stand, hält dieser den Zweitpuffer;
    // ein neuer Stand müsste dann ganz kopieren (bei 24 MP 97–117 ms im Zeichenthread,
    // siehe `Retusche::speicherstand_geteilt`).
    // Dann nur warten: `folge_pruefen` schreibt nach, sobald der Schreibthread fertig ist.
    if geaendert && !app.retusche.schreibt_fuer(nummer) {
        speichern_einreihen(&mut app.retusche);
    }
    // Bei `sofort` ist das Schreiben schon fertig.
    schreiben_abholen(app, false);
    if ausgabe_bereit(app, nummer) {
        return true;
    }
    app.retusche.folge = Some((nummer, danach));
    app.melden(Stufe::Hinweis, app.t(T::RetuscheSpeichert));
    false
}

/// Ist alles für Ergebnis `nummer` geschrieben (kein Auftrag offen, kein Schritt in
/// Arbeit, nichts Ungespeichertes)?
fn ausgabe_bereit(app: &App, nummer: u32) -> bool {
    if app.retusche.schreibt_fuer(nummer) {
        return false;
    }
    match app.retusche.offen.as_ref().filter(|o| o.nummer == nummer) {
        Some(o) => o.retusche.as_ref().is_some_and(|r| !r.geaendert()),
        None => true,
    }
}

/// Wartet eine Ausgabe auf das Schreiben: Ist es fertig, wird sie als Aktion erneut
/// eingereiht. Ist die Retusche inzwischen (etwa nach einem Schritt) wieder geändert, wird
/// nachgeschrieben.
fn folge_pruefen(app: &mut App) {
    let Some(nummer) = app.retusche.folge.as_ref().map(|(n, _)| *n) else {
        return;
    };
    if app.ergebnis(nummer).is_none() {
        app.retusche.folge = None;
        return;
    }
    if app.retusche.schreibt_fuer(nummer) || app.retusche.rechnet() {
        return;
    }
    if !ausgabe_bereit(app, nummer) {
        speichern_einreihen(&mut app.retusche);
        return;
    }
    if let Some((_, aktion)) = app.retusche.folge.take() {
        app.aktionen.push(aktion);
    }
}

/// Schreibt die Retusche von Ergebnis `nummer` sofort, falls sie geändert ist, und lässt
/// sie geöffnet. Wartet dazu auf laufende Schritte und den Schreibthread. Blockiert den
/// Zeichenthread; Export und „Speichern unter“ nehmen stattdessen [`vor_ausgabe`]. Hier
/// für Schließen, Sitzungswechsel und Tests.
pub fn festschreiben(app: &mut App, nummer: u32) {
    alles_abwarten(app);
    let Some(o) = app.retusche.offen.as_mut().filter(|o| o.nummer == nummer) else {
        return;
    };
    let Some(r) = &mut o.retusche else { return };
    r.strich_beenden();
    if !r.geaendert() {
        return;
    }
    let stand = r.speicherstand();
    match stand.schreiben() {
        Ok(ergebnis) => {
            r.als_gespeichert_markieren_bis(stand.stand());
            gespeichert(app, nummer, ergebnis);
        }
        Err(e) => {
            let mut text = app.tf(
                T::RetuscheErgebnisNichtGespeichert,
                &[("n", &nummer), ("grund", &app.fremd(&e.to_string()))],
            );
            // Eine Ausgabe, die auf diesen Stand wartet, darf nicht mit einem älteren
            // laufen (auch nicht beim Schließen, siehe `wartende_ausgabe`).
            if app.retusche.folge.take().is_some() {
                text.push_str(app.t(T::AusgabeAbgebrochen));
            }
            // Beim Beenden ist die Meldungszeile schon weg.
            eprintln!("fokusstapel-studio: {text}");
            app.melden(Stufe::Halt, text);
        }
    }
}

/// Laufendes Laden und Vorbereiten einer Quelle als verwaist weiterlaufen lassen.
fn vorbereitung_loslassen(z: &mut Zustand) {
    if let Some(l) = z.laden.take() {
        z.verwaist_laden.push(l);
    }
    if let Some((n, _, rx)) = z.quelle.take() {
        z.verwaist.push((n, rx));
    }
}

/// Schreibt eine geänderte Retusche sofort und schließt sie (neue Sitzung, Beenden).
/// Blockiert, bis alles geschrieben ist. Die Sitzung wird dabei als geändert markiert.
/// Eine laufende Vorbereitung einer Quelle läuft als verwaist weiter (siehe
/// [`vergessen`]).
pub fn sichern(app: &mut App) {
    alles_abwarten(app);
    vorbereitung_loslassen(&mut app.retusche);
    if let Some(n) = app.retusche.offen_nummer() {
        festschreiben(app, n);
    }
    // Nach `alles_abwarten` rechnet kein Schritt mehr.
    let _ = app.retusche.offen_schliessen();
}

/// Ergebniswechsel: geänderte Retusche im Schreibthread sichern und schließen, ohne zu
/// warten. Rechnet gerade ein Schritt oder schreibt der Schreibthread noch einen älteren
/// Stand dieser Retusche, geschieht das erst danach. Ein
/// späteres Laden desselben Ergebnisses wartet auf das Schreiben.
fn wechseln(app: &mut App) {
    let z = &mut app.retusche;
    // Erst nach dem Schritt; und erst, wenn kein älterer Stand mehr geschrieben wird, damit
    // der Speicherstand den Zweitpuffer teilen kann, statt ganz zu kopieren.
    if z.rechnet() || z.offen.as_ref().is_some_and(|o| z.schreibt_fuer(o.nummer)) {
        return;
    }
    vorbereitung_loslassen(z);
    let geaendert = z
        .offen
        .as_mut()
        .and_then(|o| o.retusche.as_mut())
        .is_some_and(|r| {
            r.strich_beenden();
            r.geaendert()
        });
    if geaendert {
        speichern_einreihen(z);
    }
    // `rechnet` ist oben ausgeschlossen.
    let _ = z.offen_schliessen();
    schreiben_abholen(app, false);
}

/// Nimmt eine Ausgabe heraus, die noch auf das Schreiben der Retusche wartet (beim
/// Schließen nach [`sichern`]: dann ist alles geschrieben, und ein Export kann noch
/// eingereiht werden).
pub fn wartende_ausgabe(app: &mut App) -> Option<Aktion> {
    app.retusche.folge.take().map(|(_, a)| a)
}

/// Neue Sitzung: offene Retusche schreiben, dann alles vergessen, was an Ergebnisnummern
/// der alten Sitzung hängt (Fehler, Ergebnis als Quelle, wartende Ausgabe). Pinsel und
/// Härte bleiben.
pub fn neue_sitzung(app: &mut App) {
    sichern(app);
    let z = &mut app.retusche;
    z.an = false;
    z.verwerfen_frage = false;
    z.ergebnis_quelle = None;
    z.fehler = None;
    z.folge = None;
    z.letzte_auswahl = None;
}

/// Vor dem Löschen eines Ergebnisses: laufendes Rechnen, Schreiben und Vorbereiten (auch
/// verwaiste) abwarten, dann dessen Retusche schließen, **ohne** zu schreiben. So legt
/// kein später Schreibvorgang den gelöschten Ordner wieder an.
pub fn vergessen(app: &mut App, nummer: u32) {
    alles_abwarten(app);
    let z = &mut app.retusche;
    z.vorbereitung_abwarten(nummer);
    if z.offen_nummer() == Some(nummer) {
        // Nach `alles_abwarten` rechnet kein Schritt mehr.
        let _ = z.offen_schliessen();
    }
    if z.fehler.as_ref().is_some_and(|(n, _, _)| *n == nummer) {
        z.fehler = None;
    }
    if z.ergebnis_quelle == Some(nummer) {
        z.ergebnis_quelle = None;
    }
    if z.folge.as_ref().is_some_and(|(n, _)| *n == nummer) {
        z.folge = None;
    }
}

/// Löscht die Retusche des aktiven Ergebnisses (nach Bestätigung), im Schreibthread: Er
/// wartet erst auf alle Vorbereitungen und Ladevorgänge dieses Ergebnisses, damit keine
/// danach in `retusche/quellen/` schreibt oder verworfene Striche wieder einsetzt, dann
/// löscht er und erzeugt die Vorschau aus dem Grundbild neu.
pub fn verwerfen(app: &mut App) {
    app.retusche.verwerfen_frage = false;
    let Some(n) = app.aktiv else { return };
    let Some(e) = app.ergebnis(n).cloned() else {
        return;
    };
    let z = &mut app.retusche;
    let mut warten = z.vorbereitungen_nehmen(n);
    if z.offen_nummer() == Some(n) {
        if let Some(rx) = z.offen_schliessen() {
            warten.push(Box::new(move || {
                let _ = rx.recv();
            }));
        }
    }
    if z.folge.as_ref().is_some_and(|(m, _)| *m == n) {
        z.folge = None;
    }
    z.fehler = None;
    z.schreibauftrag(n, Schreibart::Verwerfen, move || {
        for w in warten {
            w();
        }
        let mut e = e;
        let r = retusche::verwerfen(&mut e);
        Schreibantwort {
            retuschiert: Some(e.retuschiert),
            fehler: r.err().map(|f| f.to_string()),
        }
    });
    schreiben_abholen(app, false);
}

/// Je Bild nach den Panels: Aufträge abholen, Quelle vorbereiten, Kacheln nachladen,
/// entprellt speichern. `bild`: Es wird gezeichnet. Ohne Bild (verborgenes Fenster,
/// [`App::nebenher`]) bleiben die Anzeigekacheln in der Warteschlange: egui hebt
/// Texturen ohne Bild bis zum nächsten auf, und das gedrosselte Hochladen käme beim
/// Aufwachen auf einmal.
pub fn nachlauf(app: &mut App, ctx: &egui::Context, bild: bool) {
    if app.auswahl != app.retusche.letzte_auswahl {
        app.retusche.letzte_auswahl = app.auswahl;
        app.retusche.ergebnis_quelle = None;
    }
    schritt_abholen(app, false);
    schreiben_abholen(app, false);
    app.retusche.verwaiste_aufraeumen();
    laden_abholen(app);
    let aktiv = app.aktiv.filter(|n| app.ergebnis(*n).is_some());
    // Ein anderes Ergebnis ist aktiv geworden: alte Retusche sichern und schließen.
    if app
        .retusche
        .offen
        .as_ref()
        .is_some_and(|o| Some(o.nummer) != aktiv)
    {
        wechseln(app);
    }
    if let (true, Some(n)) = (app.retusche.an, aktiv) {
        laden_anstossen(app, n);
        quelle_anstossen(app);
    }
    quelle_abholen(app);
    if bild {
        kacheln_weiterladen(app, ctx);
        kacheln_nachladen(app);
    }
    speichern_anstossen(app);
    folge_pruefen(app);
    if app.retusche.beschaeftigt() || app.retusche.retusche().is_some_and(Retusche::geaendert) {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
}

fn laden_anstossen(app: &mut App, n: u32) {
    let z = &app.retusche;
    // Ist noch eine Retusche offen (etwa eine andere, die auf ihren Schritt wartet, bevor
    // sie beim Wechsel gesichert wird), erst danach laden.
    if z.offen.is_some()
        || z.laden.as_ref().is_some_and(|(m, _)| *m == n)
        || z.fehler
            .as_ref()
            .is_some_and(|(m, q, _)| *m == n && q.is_none())
        // Erst laden, wenn alles für dieses Ergebnis geschrieben oder verworfen ist.
        || z.schreibt_fuer(n)
    {
        return;
    }
    let Some(e) = app.ergebnis(n).cloned() else {
        return;
    };
    let rx = auftrag(app.retusche.sofort, "laden", move || {
        let r = Retusche::oeffnen(&e).map_err(|f| f.to_string())?;
        let bilder = kachelbilder(r.bild(), &bereiche(r.bild()));
        Ok((r, bilder))
    });
    app.retusche.laden = Some((n, rx));
}

/// Übernimmt eine fertig geladene Retusche; ihre Anzeigekacheln gehen danach gedrosselt
/// in [`kacheln_weiterladen`] hoch (im selben [`nachlauf`], wenn gezeichnet wird).
fn laden_abholen(app: &mut App) {
    let Some((n, rx)) = &app.retusche.laden else {
        return;
    };
    let antwort = match rx.try_recv() {
        Ok(a) => a,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => Err(app.t(T::LadenAbgebrochen).into()),
    };
    let n = *n;
    app.retusche.laden = None;
    match antwort {
        Ok((r, bilder)) => {
            if app.aktiv != Some(n) {
                freigeben(app.retusche.sofort, (r, bilder));
                return;
            }
            let bereiche = bereiche(r.bild());
            #[expect(
                clippy::cast_precision_loss,
                reason = "Bildmaße unter 2^24, nur Anzeigegeometrie"
            )]
            let groesse = Vec2::new(r.bild().breite as f32, r.bild().hoehe as f32);
            app.retusche.offen = Some(Offen {
                nummer: n,
                retusche: Some(r),
                kacheln: Vec::with_capacity(bereiche.len()),
                bereiche,
                groesse,
                schmutzig: Vec::new(),
                geaendert_um: app.zeit,
                rechnet: None,
                reihe: VecDeque::new(),
                gespeichert_bis: None,
                hochladen: bilder.into(),
            });
        }
        Err(e) => {
            let text = app.tf(T::RetuscheNichtLadbar, &[("fehler", &app.fremd(&e))]);
            app.retusche.fehler = Some((n, None, text));
        }
    }
}

fn quelle_anstossen(app: &mut App) {
    let Ok((n, q)) = quelle(app) else {
        return;
    };
    let zustand = &app.retusche;
    let Some(o) = &zustand.offen else { return };
    // Rechnet ein Schritt, ist die Retusche nicht da; später erneut.
    let Some(ret) = &o.retusche else { return };
    if o.nummer != n
        || ret.hat_quelle(q)
        || zustand
            .quelle
            .as_ref()
            .is_some_and(|(m, k, _)| *m == n && *k == q)
        || zustand
            .fehler
            .as_ref()
            .is_some_and(|(m, k, _)| *m == n && *k == Some(q))
    {
        return;
    }
    let sofort = zustand.sofort;
    let ordner = ret.ordner().to_owned();
    let rx = match q {
        Quelle::Quellbild { index } => auftrag(sofort, "quelle vorbereiten", move || {
            retusche::ausgerichtete_quelle(&ordner, index).map_err(|f| f.to_string())
        }),
        Quelle::Ergebnis { nummer } => {
            let Some(e) = app.ergebnis(nummer).cloned() else {
                return;
            };
            let benutzt = ret.quelle_benutzt(q);
            auftrag(sofort, "momentaufnahme", move || {
                retusche::momentaufnahme(&ordner, &e, benutzt).map_err(|f| f.to_string())
            })
        }
    };
    app.retusche.quelle = Some((n, q, rx));
}

fn quelle_abholen(app: &mut App) {
    let Some((n, q, rx)) = &app.retusche.quelle else {
        return;
    };
    // Rechnet die Retusche gerade einen Schritt, die fertige Quelle liegen lassen, statt
    // sie zu verwerfen und neu vorzubereiten.
    if app
        .retusche
        .offen
        .as_ref()
        .is_some_and(|o| o.nummer == *n && o.retusche.is_none())
    {
        return;
    }
    let antwort = match rx.try_recv() {
        Ok(a) => a,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => Err(app.t(T::VorbereitenAbgebrochen).into()),
    };
    let (n, q) = (*n, *q);
    app.retusche.quelle = None;
    let ergebnis = antwort.and_then(|b| {
        match app
            .retusche
            .offen
            .as_mut()
            .filter(|o| o.nummer == n)
            .and_then(|o| o.retusche.as_mut())
        {
            // Die Momentaufnahme eines Ergebnisses ist schon geschrieben.
            Some(r) => r
                .quelle_bereitlegen(q, Arc::new(b))
                .map_err(|f| f.to_string()),
            None => Ok(()),
        }
    });
    if let Err(e) = ergebnis {
        app.retusche.fehler = Some((n, Some(q), e));
    }
}

fn speichern_anstossen(app: &mut App) {
    let zeit = app.zeit;
    let z = &app.retusche;
    let Some(o) = &z.offen else { return };
    let Some(r) = &o.retusche else { return };
    if z.schreibt_fuer(o.nummer)
        || !r.geaendert()
        || r.malt()
        || zeit - o.geaendert_um < SPEICHERN_NACH_S
    {
        return;
    }
    speichern_einreihen(&mut app.retusche);
    schreiben_abholen(app, false);
}

/// 16 auf 8 Bit gerundet, wie die Vorschau des Kerns.
#[expect(clippy::cast_possible_truncation, reason = "Ergebnis ≤ 255")]
fn acht_bit(v: u16) -> u8 {
    ((u32::from(v) * 255 + 32767) / 65535) as u8
}

fn kachelbild(b: &Bild16, r: Rechteck) -> ColorImage {
    let mut punkte = Vec::with_capacity(r.breite * r.hoehe);
    for y in r.y..r.y + r.hoehe {
        let start = (y * b.breite + r.x) * 3;
        punkte.extend(
            b.rgb[start..start + r.breite * 3]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[r, g, b]| Color32::from_rgb(acht_bit(r), acht_bit(g), acht_bit(b))),
        );
    }
    ColorImage::new([r.breite, r.hoehe], punkte)
}

/// Raster der Anzeigekacheln ([`KACHEL`]) über das Bild.
fn bereiche(b: &Bild16) -> Vec<Rechteck> {
    let mut bereiche = Vec::new();
    for y in (0..b.hoehe).step_by(KACHEL) {
        for x in (0..b.breite).step_by(KACHEL) {
            bereiche.push(Rechteck {
                x,
                y,
                breite: KACHEL.min(b.breite - x),
                hoehe: KACHEL.min(b.hoehe - y),
            });
        }
    }
    bereiche
}

/// Bis zu dieser Pixelzahl rechnet [`kachelbilder`] seriell.
const SERIELL_BIS: usize = 256 * 256;

/// Rechnet die Kacheln `bereiche` von 16 auf 8 Bit, auf mehreren Kernen. Nachbau dieser
/// Umrechnung (ohne Textur-Upload), 9 Läufe abwechselnd, Median seriell gegen verteilt mit
/// 8 Threads (16 Kerne, Last ≈ 10): 22 MP 69 zu 19 ms, 26 MP 75 zu 21 ms, 45 MP 129 zu
/// 35 ms. Läuft im Lade- bzw. Schrittthread; im Zeichenthread nur für die bemalten
/// Ausschnitte ([`kacheln_nachladen`]).
fn kachelbilder(b: &Bild16, bereiche: &[Rechteck]) -> Vec<ColorImage> {
    if bereiche.is_empty() {
        return Vec::new();
    }
    // Kleine Ausschnitte (ein Pinselschritt mit normalem Pinsel) seriell: Threads zu
    // starten kostete dort mehr als die Umrechnung.
    if bereiche.iter().map(|r| r.breite * r.hoehe).sum::<usize>() < SERIELL_BIS {
        return bereiche.iter().map(|r| kachelbild(b, *r)).collect();
    }
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .clamp(1, 8);
    let je = bereiche.len().div_ceil(threads).max(1);
    let bilder: Vec<ColorImage> = std::thread::scope(|scope| {
        let griffe: Vec<_> = bereiche
            .chunks(je)
            .map(|teil| {
                scope.spawn(move || teil.iter().map(|r| kachelbild(b, *r)).collect::<Vec<_>>())
            })
            .collect();
        griffe
            .into_iter()
            .flat_map(|g| {
                // Stürzt ein Hilfsthread ab, fehlen seine Kacheln; dann rechnet unten
                // dieser Thread alle noch einmal.
                g.join().unwrap_or_default()
            })
            .collect()
    });
    if bilder.len() == bereiche.len() {
        bilder
    } else {
        bereiche.iter().map(|r| kachelbild(b, *r)).collect()
    }
}

/// Übergibt die nächsten fertig umgerechneten Kacheln als Texturen an egui (das
/// eigentliche Hochladen macht eframe nach dem Bild), höchstens [`HOCHLADEN_JE_BILD`]
/// Pixel je Bild. Sind alle da, startet ein inzwischen gedrücktes Rückgängig.
#[expect(
    clippy::cast_precision_loss,
    reason = "Bildmaße unter 2^24, nur Anzeigegeometrie"
)]
fn kacheln_weiterladen(app: &mut App, ctx: &egui::Context) {
    let sofort = app.retusche.sofort;
    let sprache = app.sprache;
    let Some(o) = &mut app.retusche.offen else {
        return;
    };
    if o.hochladen.is_empty() {
        return;
    }
    let beginn = Instant::now();
    let mut pixel = 0;
    // Bei `sofort` (Tests) alles in einem Bild.
    while sofort || pixel < HOCHLADEN_JE_BILD {
        let Some(bild) = o.hochladen.pop_front() else {
            break;
        };
        let Some(r) = o.bereiche.get(o.kacheln.len()).copied() else {
            break;
        };
        pixel += r.breite * r.hoehe;
        o.kacheln.push(Kachel {
            textur: ctx.load_texture(
                format!("retusche-{}-{}-{}", o.nummer, r.x, r.y),
                bild,
                egui::TextureOptions::LINEAR,
            ),
            ursprung: Vec2::new(r.x as f32, r.y as f32),
            groesse: Vec2::new(r.breite as f32, r.hoehe as f32),
        });
    }
    let fertig = o.hochladen.is_empty();
    crate::protokoll::zeile(|| {
        format!(
            "retusche kacheln hochgeladen: {pixel} Pixel, {}{}",
            crate::protokoll::ms(beginn.elapsed()),
            if fertig { ", fertig" } else { "" }
        )
    });
    if !fertig {
        ctx.request_repaint();
        return;
    }
    if let Some(richtung) = o.reihe.pop_front() {
        schritt_starten(o, richtung, sofort, sprache);
        schritt_abholen(app, false);
    }
}

/// Lädt nur die seit dem letzten Bild bemalten Ausschnitte der Kacheln neu hoch (als
/// Teilbild der Textur), nicht die ganzen 512er-Kacheln.
fn kacheln_nachladen(app: &mut App) {
    let Some(o) = &mut app.retusche.offen else {
        return;
    };
    let Some(r) = &o.retusche else { return };
    if o.schmutzig.is_empty() {
        return;
    }
    let beginn = Instant::now();
    // Je Anzeigekachel ein Teilbild um alle bemalten Stellen darin.
    let (wahl, teile): (Vec<usize>, Vec<Rechteck>) = o
        .bereiche
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let teil = o
                .schmutzig
                .iter()
                .fold(Rechteck::LEER, |t, s| t.vereinigt(b.geschnitten(*s)));
            (i, teil)
        })
        .filter(|(_, t)| !t.leer())
        .unzip();
    // Bei großen Pinseln ist der Ausschnitt viele Megapixel groß: auf mehreren Kernen.
    let bilder = kachelbilder(r.bild(), &teile);
    for ((i, teil), bild) in wahl.into_iter().zip(&teile).zip(bilder) {
        let (Some(kachel), Some(bereich)) = (o.kacheln.get_mut(i), o.bereiche.get(i)) else {
            continue;
        };
        kachel.textur.set_partial(
            [teil.x - bereich.x, teil.y - bereich.y],
            bild,
            egui::TextureOptions::LINEAR,
        );
    }
    let pixel: usize = teile.iter().map(|t| t.breite * t.hoehe).sum();
    o.schmutzig.clear();
    crate::protokoll::zeile(|| {
        format!(
            "retusche kacheln nachgeladen: {pixel} Pixel, {}",
            crate::protokoll::ms(beginn.elapsed())
        )
    });
}

/// Bildfläche mit der geöffneten Retusche: Zoom und Verschieben wie in [`crate::bild`]
/// (Verschieben dann mit mittlerer oder rechter Maustaste), Malen mit der linken.
pub fn flaeche(ui: &mut egui::Ui, app: &mut App) {
    let (r, antwort) = ui.allocate_exact_size(
        ui.available_size().max(Vec2::splat(1.0)),
        Sense::click_and_drag(),
    );
    let name = app.t(T::Bildflaeche);
    antwort.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
    ui.painter()
        .with_clip_rect(r)
        .rect_filled(r, stil::RADIUS_KLEIN, stil::BILD_GRUND);
    let Some(groesse) = app.retusche.offen.as_ref().map(|o| o.groesse) else {
        return;
    };
    let physisch = ui.ctx().pixels_per_point();
    let fit = (r.width() / groesse.x).min(r.height() / groesse.y);
    let mut blick = app.ansicht.blick;
    if blick.zoom > 0.0 {
        blick.zoom = blick.zoom.clamp(0.01, crate::bild::ZOOM_MAX);
    }
    let mut z = if blick.zoom == 0.0 {
        fit
    } else {
        blick.zoom / physisch
    };
    let malen = app.retusche.an;
    crate::bild::bedienen(
        ui,
        &antwort,
        r,
        &mut app.ansicht,
        &mut blick,
        &mut z,
        fit,
        false,
        malen,
    );
    app.ansicht.blick = blick;
    app.retusche.zoom = Some(z);
    let ursprung = r.center() - groesse * z / 2.0 + blick.versatz;
    if let Some(o) = &app.retusche.offen {
        crate::bild::zeichnen(ui, r, ursprung, z, &o.kacheln);
    }
    if !malen {
        return;
    }
    let gesperrt = sperre(app);
    let (gedrueckt, unten) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
    let auf_flaeche = antwort.is_pointer_button_down_on();
    let zeiger = antwort
        .interact_pointer_pos()
        .or_else(|| antwort.hover_pos());
    let malt = app.retusche.retusche().is_some_and(Retusche::malt);
    match (auf_flaeche && unten, zeiger) {
        (true, Some(p)) => {
            let punkt = (p - ursprung) / z;
            let punkt = [punkt.x, punkt.y];
            if malt {
                strich_weiter(app, punkt);
            } else if gedrueckt {
                match &gesperrt {
                    None => strich_beginnen(app, punkt, z),
                    Some(g) => {
                        app.melden(Stufe::Hinweis, app.tf(T::PinselMeldung, &[("grund", g)]));
                    }
                }
            }
        }
        _ => {
            if malt {
                strich_beenden(app);
            }
        }
    }
    if let Some(p) = antwort.hover_pos() {
        let f = stil::farben(ui.ctx());
        let farbe = if gesperrt.is_none() {
            f.akzent
        } else {
            f.text_leise
        };
        // Während des Strichs gilt dessen Größe, sonst die des nächsten.
        let durchmesser = match app.retusche.retusche().filter(|r| r.malt()) {
            Some(_) => app.retusche.pinsel.groesse,
            None => bildgroesse(app.retusche.schirm, z),
        };
        let radius = (durchmesser / 2.0 * z).max(abstand::XXS);
        let stift = ui.painter().with_clip_rect(r);
        stift.circle_stroke(
            p,
            radius,
            egui::Stroke::new(stil::STRICH * 2.0, stil::BILD_GRUND),
        );
        stift.circle_stroke(p, radius, egui::Stroke::new(stil::STRICH, farbe));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if let Some(g) = &gesperrt {
            antwort.on_hover_text_at_pointer(g.as_str());
        }
    }
}

fn strich_beginnen(app: &mut App, punkt: [f32; 2], zoom: f32) {
    let Ok((n, q)) = quelle(app) else { return };
    // Größe am Schirm beim Strichbeginn in Bildpixel umrechnen; der Strich behält sie.
    app.retusche.pinsel.groesse = bildgroesse(app.retusche.schirm, zoom);
    let pinsel = app.retusche.pinsel;
    let zeit = app.zeit;
    let Some(o) = app.retusche.offen.as_mut().filter(|o| o.nummer == n) else {
        return;
    };
    let Some(ret) = &mut o.retusche else { return };
    match ret.strich_beginnen(q, pinsel, punkt) {
        Ok(bereich) => {
            if !bereich.leer() {
                o.schmutzig.extend_from_slice(ret.zuletzt_veraendert());
            }
            o.geaendert_um = zeit;
        }
        Err(e) => app.melden(
            Stufe::Warnung,
            app.tf(T::PinselMeldung, &[("grund", &app.fremd(&e.to_string()))]),
        ),
    }
}

fn strich_weiter(app: &mut App, punkt: [f32; 2]) {
    let zeit = app.zeit;
    if let Some(o) = &mut app.retusche.offen {
        if let Some(r) = &mut o.retusche {
            let beginn = Instant::now();
            let b = r.strich_weiter(punkt);
            crate::protokoll::zeile(|| {
                format!(
                    "retusche malen: Hülle der Änderung {} Pixel, {}",
                    b.breite * b.hoehe,
                    crate::protokoll::ms(beginn.elapsed())
                )
            });
            if !b.leer() {
                o.schmutzig.extend_from_slice(r.zuletzt_veraendert());
            }
            o.geaendert_um = zeit;
        }
    }
}

fn strich_beenden(app: &mut App) {
    let zeit = app.zeit;
    if let Some(o) = &mut app.retusche.offen {
        if let Some(r) = &mut o.retusche {
            r.strich_beenden();
            o.geaendert_um = zeit;
        }
    }
}

/// Rückgängig bzw. Wiederholen ist für das aktive Ergebnis möglich.
fn schritt_frei(app: &App, richtung: Richtung) -> bool {
    app.retusche.offen_nummer().is_some()
        && app.retusche.offen_nummer() == app.aktiv
        && match richtung {
            Richtung::Zurueck => app.retusche.kann_rueckgaengig(),
            Richtung::Vor => app.retusche.kann_wiederholen(),
        }
}

/// Einträge im Menü „Bearbeiten“.
pub fn menue(ui: &mut egui::Ui, app: &mut App) {
    let s = app.sprache;
    let t = |k: T| k.in_(s);
    let grund_r = t(T::KeinPinselstrichZurueck);
    if k::mit_grund(ui, schritt_frei(app, Richtung::Zurueck), grund_r, |ui| {
        ui.add(
            egui::Button::new(t(T::Rueckgaengig)).shortcut_text(crate::app::kuerzel(
                ui.ctx(),
                s,
                &STRG_Z,
            )),
        )
    })
    .clicked()
    {
        rueckgaengig(app);
        ui.close();
    }
    let grund_w = t(T::KeinZurueckgenommener);
    if k::mit_grund(ui, schritt_frei(app, Richtung::Vor), grund_w, |ui| {
        ui.add(
            egui::Button::new(t(T::Wiederholen)).shortcut_text(crate::app::kuerzel(
                ui.ctx(),
                s,
                &STRG_UMSCHALT_Z,
            )),
        )
    })
    .clicked()
    {
        wiederholen(app);
        ui.close();
    }
    ui.separator();
    let hat_ergebnis = app.aktiv.and_then(|n| app.ergebnis(n)).is_some();
    if k::mit_grund(
        ui,
        hat_ergebnis || app.retusche.an,
        t(T::SperreErgebnis),
        |ui| ui.add(egui::Button::selectable(app.retusche.an, t(T::Pinsel)).shortcut_text("B")),
    )
    .clicked()
    {
        umschalten(app);
        ui.close();
    }
    let (frei, grund) = verwerfen_frei(app);
    if k::mit_grund(ui, frei, grund, |ui| {
        ui.button(t(T::RetuscheVerwerfenPunkte))
    })
    .clicked()
    {
        if !app.retusche.an {
            umschalten(app);
        }
        app.retusche.verwerfen_frage = true;
        ui.close();
    }
}

fn verwerfen_frei(app: &App) -> (bool, &'static str) {
    let Some(e) = app.aktiv.and_then(|n| app.ergebnis(n)) else {
        return (false, app.t(T::SperreErgebnis));
    };
    if app.retusche.folge.is_some() {
        return (false, app.t(T::RetuscheSpeichert));
    }
    let offen = app.retusche.offen.as_ref().filter(|o| o.nummer == e.nummer);
    let striche = offen.is_some_and(|o| {
        o.rechnet.is_some() || o.retusche.as_ref().is_some_and(|r| !r.striche().is_empty())
    });
    if e.retuschiert || striche {
        (true, "")
    } else {
        (false, app.t(T::NichtRetuschiert))
    }
}

/// Tooltip des Größenreglers, mit der Größe in Bildpixeln bei der aktuellen Vergrößerung.
fn groesse_tipp(s: Sprache, im_bild: Option<f32>) -> String {
    let grund = T::GroesseTipp.in_(s);
    match im_bild {
        Some(g) if g >= BILD_MAX => {
            T::GroesseBildpixelMax.f(s, &[("grund", &grund), ("g", &format!("{g:.0}"))])
        }
        Some(g) => T::GroesseBildpixel.f(s, &[("grund", &grund), ("g", &format!("{g:.0}"))]),
        None => grund.to_owned(),
    }
}

/// Abschnitt im rechten Panel, solange der Pinsel an ist.
pub fn panel(ui: &mut egui::Ui, app: &mut App) {
    if !app.retusche.an {
        return;
    }
    let f = stil::farben(ui.ctx());
    let s = app.sprache;
    let t = |k: T| k.in_(s);
    ui.add_space(abstand::L);
    ui.horizontal(|ui| {
        ui.label(RichText::new(t(T::Retusche)).font(stil::zahl(stil::SCHRIFT_BETONT)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if k::knopf_sekundaer(ui, t(T::Aus))
                .on_hover_text(t(T::PinselAusTipp))
                .clicked()
            {
                umschalten(app);
            }
        });
    });
    ui.add_space(abstand::XS);
    let text = match (quelle(app), sperre(app)) {
        (Ok((_, q)), None) => RichText::new(T::QuelleName.f(s, &[("name", &quelle_name(app, q))])),
        (_, Some(g)) => RichText::new(g).color(f.text_leise),
        (Err(e), None) => RichText::new(e).color(f.text_leise),
    };
    ui.add(egui::Label::new(text).wrap())
        .on_hover_text(t(T::QuelleTipp));
    ui.add_space(abstand::S);
    ui.label(RichText::new(t(T::Groesse)).color(f.text_leise));
    let im_bild = app
        .retusche
        .zoom
        .map(|z| bildgroesse(app.retusche.schirm, z));
    // Punkte sind logische Pixel: Auf HiDPI-Schirmen (Faktor 2) sind 40 pt 80
    // Bildschirmpixel, der Pinselkreis bleibt im Verhältnis zur Oberfläche gleich groß.
    let hilfe = groesse_tipp(s, im_bild);
    ui.add(
        egui::Slider::new(&mut app.retusche.schirm, SCHIRM)
            .logarithmic(true)
            .max_decimals(0)
            .suffix(" pt")
            .clamping(egui::SliderClamping::Always),
    )
    .on_hover_text(hilfe);
    ui.label(RichText::new(t(T::Haerte)).color(f.text_leise));
    let mut prozent = app.retusche.pinsel.haerte * 100.0;
    if ui
        .add(
            egui::Slider::new(&mut prozent, 0.0..=100.0)
                .max_decimals(0)
                .suffix(" %")
                .clamping(egui::SliderClamping::Always),
        )
        .on_hover_text(t(T::HaerteTipp))
        .changed()
    {
        app.retusche.pinsel.haerte = (prozent / 100.0).clamp(0.0, 1.0);
    }
    ui.add_space(abstand::S);
    ui.horizontal(|ui| {
        if k::mit_grund(
            ui,
            schritt_frei(app, Richtung::Zurueck),
            t(T::KeinStrichZurueck),
            |ui| ui.button(t(T::Rueckgaengig)),
        )
        .on_hover_text(t(T::TasteStrgZ))
        .clicked()
        {
            rueckgaengig(app);
        }
        if k::mit_grund(
            ui,
            schritt_frei(app, Richtung::Vor),
            t(T::KeinZurueckgenommener),
            |ui| ui.button(t(T::Wiederholen)),
        )
        .on_hover_text(t(T::TasteStrgUmschaltZ))
        .clicked()
        {
            wiederholen(app);
        }
    });
    let (frei, grund) = verwerfen_frei(app);
    if app.retusche.verwerfen_frage && frei {
        ui.label(RichText::new(t(T::AlleStricheLoeschen)).color(f.text_leise));
        ui.horizontal(|ui| {
            if k::knopf_zerstoererisch(ui, t(T::Verwerfen)).clicked() {
                verwerfen(app);
            }
            if k::knopf_sekundaer(ui, t(T::Behalten)).clicked() {
                app.retusche.verwerfen_frage = false;
            }
        });
    } else if k::mit_grund(ui, frei, grund, |ui| {
        ui.button(t(T::RetuscheVerwerfenPunkte))
    })
    .clicked()
    {
        app.retusche.verwerfen_frage = true;
    }
}

/// Eintrag im Rechtsklickmenü eines Ergebnisses.
pub fn kontextmenue(ui: &mut egui::Ui, app: &mut App, nummer: u32) {
    let eigenes = app.aktiv == Some(nummer);
    if k::mit_grund(ui, !eigenes, app.t(T::EigeneQuelleAktiv), |ui| {
        ui.button(app.t(T::AlsRetuschequelle))
    })
    .clicked()
    {
        als_quelle(app, nummer);
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    // Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{app::Start, arbeiter::Dienste};
    use std::{fs, path::PathBuf};
    use studio_kern::sitzung::{Ergebnis, Sitzung};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// App mit einer Sitzung, deren Ergebnis 1 nur in der Liste steht (nicht gerendert).
    fn app_mit_ergebnis(t: &Temp) -> App {
        let reihe = t.0.join("reihe");
        fs::create_dir_all(&reihe).unwrap();
        for k in 0..2u8 {
            image::RgbImage::from_pixel(8, 6, image::Rgb([k * 90, 80, 120]))
                .save(reihe.join(format!("bild-{}.png", k + 1)))
                .unwrap();
        }
        let mut s = Sitzung::oeffnen(&reihe).unwrap();
        let ordner = s.arbeitsordner.join("ergebnisse").join("001");
        fs::create_dir_all(&ordner).unwrap();
        s.ergebnisse.push(Ergebnis {
            nummer: 1,
            einstellungen: s.einstellungen.clone(),
            quellen: s.quellen.iter().map(|q| q.pfad.clone()).collect(),
            vorschau: ordner.join("vorschau.png"),
            bild: ordner.join("stapel.tiff"),
            ordner,
            tiefenkarte: None,
            dauer_s: 1.0,
            erstellt: 0,
            favorit: false,
            retuschiert: false,
            hinweise: Vec::new(),
        });
        let mut app = App::mit_start(
            &egui::Context::default(),
            Start {
                ordner: None,
                dienste: Dienste::default(),
                vorlieben_pfad: None,
                sofort: false,
                sprache: crate::texte::Sprache::De,
            },
        );
        app.sitzung_setzen(s);
        app.aktiv = Some(1);
        app
    }

    /// Wartet eine Ausgabe auf das Schreiben der Retusche, steht die Meldung in der
    /// Sprache der Oberfläche. Vorher kam an dieser Stelle immer der deutsche Text.
    #[test]
    fn speichert_meldung_in_der_sprache_der_oberflaeche() {
        let t =
            Temp(std::env::temp_dir().join(format!("retusche-speichert-{}", std::process::id())));
        let _ = fs::remove_dir_all(&t.0);
        let mut app = app_mit_ergebnis(&t);
        app.sprache = crate::texte::Sprache::En;
        app.retusche.folge = Some((1, Aktion::Rendern));
        assert!(!vor_ausgabe(&mut app, 1, Aktion::Rendern));
        assert_eq!(
            app.meldung.as_ref().map(|m| m.text.as_str()),
            Some("Saving retouch …")
        );
    }

    /// Fehler beim Vorbereiten der Quelle kommen deutsch aus dem Kern; der Grund am
    /// gesperrten Pinsel zeigt eine bekannte Meldung in der Sprache der Oberfläche.
    #[test]
    fn sperrgrund_aus_dem_kern_uebersetzt() {
        let t =
            Temp(std::env::temp_dir().join(format!("retusche-sperrgrund-{}", std::process::id())));
        let _ = fs::remove_dir_all(&t.0);
        let mut app = app_mit_ergebnis(&t);
        app.auswahl = Some(0);
        let q = Quelle::Quellbild { index: 0 };
        app.retusche.fehler = Some((1, Some(q), "Dateizugriff nicht möglich: x.tif".into()));
        assert_eq!(
            sperre(&app).as_deref(),
            Some("Dateizugriff nicht möglich: x.tif")
        );
        app.sprache = crate::texte::Sprache::En;
        assert_eq!(
            sperre(&app).as_deref(),
            Some("File access not possible: x.tif")
        );
    }

    /// Die Pinselgröße am Schirm wird beim Malen auf [`BILD_MAX`] Bildpixel begrenzt, auch
    /// weit herausgezoomt; bei 100 % gilt sie unverändert.
    #[test]
    fn bildgroesse_begrenzt_auf_bild_max() {
        assert!((bildgroesse(800.0, 0.01) - BILD_MAX).abs() < f32::EPSILON);
        assert!((bildgroesse(SCHIRM_STANDARD, 1.0) - SCHIRM_STANDARD).abs() < f32::EPSILON);
        assert!((bildgroesse(SCHIRM_STANDARD, 0.5) - 2.0 * SCHIRM_STANDARD).abs() < 1e-3);
    }

    /// Solange nach dem Laden noch Anzeigekacheln fehlen, zeigt die Fläche das Ergebnis
    /// ohne Pinsel, und ein Rückgängig wartet; danach läuft es mit allen Kacheln.
    #[test]
    fn rueckgaengig_waehrend_des_hochladens_wartet() {
        let t =
            Temp(std::env::temp_dir().join(format!("retusche-hochladen-{}", std::process::id())));
        let _ = fs::remove_dir_all(&t.0);
        let mut app = app_mit_ergebnis(&t);
        let ordner = app.ergebnis(1).unwrap().ordner.clone();
        let grund = Bild16::neu(1100, 600, [1000; 3]);
        let mut r = Retusche::neu(&ordner, grund);
        let q = Quelle::Ergebnis { nummer: 2 };
        r.quelle_einlegen(q, Arc::new(Bild16::neu(1100, 600, [60000; 3])))
            .unwrap();
        r.strich(&retusche::Strich {
            quelle: q,
            groesse: 300.0,
            haerte: 1.0,
            punkte: vec![[200.0, 200.0], [900.0, 400.0]],
        })
        .unwrap();
        let bereiche = bereiche(r.bild());
        let bilder = kachelbilder(r.bild(), &bereiche);
        assert_eq!(bilder.len(), 6);
        app.retusche.an = true;
        app.anzeige = Anzeige::Ergebnis(1);
        app.retusche.offen = Some(Offen {
            nummer: 1,
            retusche: Some(r),
            kacheln: Vec::new(),
            bereiche,
            groesse: Vec2::new(1100.0, 600.0),
            schmutzig: Vec::new(),
            geaendert_um: 0.0,
            rechnet: None,
            reihe: VecDeque::new(),
            gespeichert_bis: None,
            hochladen: bilder.into(),
        });
        assert!(
            !zeigt_hier(&app),
            "ohne alle Kacheln nicht die Retuschefläche"
        );
        rueckgaengig(&mut app);
        assert!(!app.retusche.rechnet(), "Rückgängig wartet auf die Kacheln");
        assert_eq!(app.retusche.retusche().unwrap().striche().len(), 1);
        let ctx = egui::Context::default();
        kacheln_weiterladen(&mut app, &ctx);
        let o = app.retusche.offen.as_ref().unwrap();
        assert_eq!(o.kacheln.len(), 6, "alle Kacheln da");
        assert!(zeigt_hier(&app));
        alles_abwarten(&mut app);
        let r = app.retusche.retusche().unwrap();
        assert!(r.striche().is_empty(), "Rückgängig ist gelaufen");
        assert_eq!(r.bild().pixel(500, 300), [1000; 3]);
    }

    /// Stürzt der Thread eines Rückgängig ab, ist die Retusche im Speicher samt
    /// ungespeicherter Striche verloren. Ein Export, der auf ihr Schreiben wartete, darf
    /// dann nicht mit dem Plattenstand laufen.
    #[test]
    fn absturz_im_schritt_bricht_wartenden_export_ab() {
        let t = Temp(
            std::env::temp_dir().join(format!("retusche-schritt-absturz-{}", std::process::id())),
        );
        let _ = fs::remove_dir_all(&t.0);
        let mut app = app_mit_ergebnis(&t);
        // Schritt im Hintergrund, dessen Thread ohne Antwort endet (wie bei einer Panik).
        let (tx, rx) = mpsc::channel::<Result<Schritt, String>>();
        drop(tx);
        app.retusche.offen = Some(Offen {
            nummer: 1,
            retusche: None,
            kacheln: Vec::new(),
            bereiche: Vec::new(),
            groesse: Vec2::splat(1.0),
            schmutzig: Vec::new(),
            geaendert_um: 0.0,
            rechnet: Some(rx),
            reihe: VecDeque::new(),
            gespeichert_bis: None,
            hochladen: VecDeque::new(),
        });
        app.retusche.folge = Some((
            1,
            Aktion::Exportieren {
                nummer: 1,
                ziel: t.0.join("ausgabe.tiff"),
            },
        ));
        schritt_abholen(&mut app, false);
        folge_pruefen(&mut app);
        assert!(
            app.retusche.offen.is_none(),
            "Retusche nach Absturz geschlossen"
        );
        assert!(app.retusche.folge.is_none(), "wartender Export verworfen");
        assert!(app.aktionen.is_empty(), "kein Export eingereiht");
        let text = app
            .meldung
            .as_ref()
            .map(|m| m.text.clone())
            .unwrap_or_default();
        assert!(text.contains("Speichern des Bildes abgebrochen"), "{text}");
    }
}
