//! Stapelverarbeitung: Ansicht mit Warteschlange (Mitte) und Kommandozeile ohne Fenster.
//!
//! - [`zeigen`]: Ordner hinzufügen (Ordnerwahl oder Drag-and-drop), Teilen, Liste der
//!   Reihen mit Status, Start/Abbrechen, Einstellungen aus der offenen Sitzung übernehmen.
//! - [`befehl_lesen`] und [`stapeln`]: `fokusstapel-studio stapeln ORDNER… [Optionen]`,
//!   eigener kleiner Parser ohne zusätzliche Abhängigkeit.
//!
//! Gerechnet wird im Kern ([`studio_kern::batch`]), nacheinander, mit denselben
//! Einstellungen für alle Reihen.
use crate::{
    app::{self, App},
    arbeiter,
    einstellungen::JPEG_STANDARD,
    ordnerwahl::{self, Ordnerwahl, Wahl},
    texte::{fremdtext, Sprache, T},
};
use egui::RichText;
use fokus_gestaltung::{
    komponenten as k,
    stil::{self, abstand},
};
use fokus_texte::Stufe;
use std::{
    collections::HashMap,
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use studio_kern::{
    batch::{Abarbeitung, Quelle, Status, Teilung, Warteschlange, Ziel},
    sitzung::{Einstellungen, Ergebnis, Format},
    Methode, MethodenParameter,
};

// ----------------------------- Kommandozeile -----------------------------

/// Kurzhilfe für `--hilfe` (Deutsch; englisch siehe [`hilfe`]).
pub const HILFE: &str = crate::texte::HILFE_DE;

/// Kurzhilfe in der gewählten Sprache.
#[must_use]
pub fn hilfe(sprache: Sprache) -> &'static str {
    T::Kurzhilfe.in_(sprache)
}

/// Ein Auftrag `stapeln` aus der Kommandozeile.
#[derive(Debug, Clone, PartialEq)]
pub struct Stapelauftrag {
    pub ordner: Vec<PathBuf>,
    pub einstellungen: Einstellungen,
    pub format: Format,
    pub ziel: Ziel,
    pub teilung: Teilung,
}

/// Was der Aufruf will.
#[derive(Debug, Clone, PartialEq)]
pub enum Befehl {
    Fenster(Option<PathBuf>),
    Stapeln(Stapelauftrag),
    Hilfe,
    Version,
}

/// Liest die Argumente ohne Programmnamen; Fehlertexte deutsch (siehe [`befehl_lesen_in`]).
///
/// # Errors
/// Text für stderr, wenn der Aufruf falsch ist (Exitcode 2).
pub fn befehl_lesen(argumente: &[OsString]) -> Result<Befehl, String> {
    befehl_lesen_in(argumente, Sprache::De)
}

/// Optionsname aus dem Aufruf auf den deutschen Namen abbilden. Die deutschen Namen
/// gelten immer; die englischen sind Aliase (`--method` = `--methode` …).
fn option_deutsch(name: &str) -> &str {
    match name {
        "--method" => "--methode",
        "--smoothing" => "--glaettung",
        "--output" => "--ausgabe",
        "--quality" => "--qualitaet",
        "--exposure" => "--belichtung",
        "--no-align" => "--ohne-ausrichten",
        "--target" => "--ziel",
        "--split" => "--teilen",
        andere => andere,
    }
}

/// Liest die Argumente ohne Programmnamen; Fehlertexte in `sprache`.
///
/// Unterbefehl `stapeln` (Alias `stack`), Optionen deutsch oder mit englischem Alias.
///
/// # Errors
/// Text für stderr, wenn der Aufruf falsch ist (Exitcode 2).
///
/// Die englischen Wörter `stack` und `help` sind nur Unterbefehl, wenn sie nicht allein
/// einen vorhandenen Ordner dieses Namens meinen: `fokusstapel-studio stack` öffnet den
/// Ordner `./stack` im Fenster, wenn es ihn gibt (wie vor den englischen Aliasen).
pub fn befehl_lesen_in(argumente: &[OsString], sprache: Sprache) -> Result<Befehl, String> {
    befehl_lesen_mit(argumente, sprache, Path::is_dir)
}

/// Wie [`befehl_lesen_in`], mit eigener Prüfung, ob ein Pfad ein Ordner ist (für Tests).
fn befehl_lesen_mit(
    argumente: &[OsString],
    sprache: Sprache,
    ist_ordner: impl Fn(&Path) -> bool,
) -> Result<Befehl, String> {
    let Some(erstes) = argumente.first() else {
        return Ok(Befehl::Fenster(None));
    };
    let englisch_als_ordner = matches!(erstes.to_str(), Some("stack" | "help"))
        && argumente.len() == 1
        && ist_ordner(Path::new(erstes));
    match erstes.to_str() {
        _ if englisch_als_ordner => {}
        Some(b @ ("stapeln" | "stack")) => return stapeln_lesen(&argumente[1..], b, sprache),
        Some("-h" | "--help" | "--hilfe" | "hilfe" | "help") => return Ok(Befehl::Hilfe),
        Some("--version" | "-V") => return Ok(Befehl::Version),
        Some(s) if s.starts_with('-') => {
            return Err(T::UnbekannteOption.f(sprache, &[("o", &s)]));
        }
        _ => {}
    }
    if argumente.len() > 1 {
        return Err(T::ZuVieleArgumente.in_(sprache).into());
    }
    Ok(Befehl::Fenster(Some(PathBuf::from(erstes))))
}

#[expect(
    clippy::too_many_lines,
    reason = "ein Zweig je Option, linear lesbar; Aufteilen trennte Name und Wirkung"
)]
fn stapeln_lesen(argumente: &[OsString], befehl: &str, sprache: Sprache) -> Result<Befehl, String> {
    let mut ordner = Vec::new();
    let mut e = Einstellungen::default();
    // Radius und Glättung ohne Angabe: Werkseinstellung der gewählten Methode.
    let mut radius: Option<u32> = None;
    let mut glaettung: Option<u32> = None;
    let mut ausgabe: Option<&'static str> = None;
    // Qualität mit dem Namen, unter dem sie angegeben wurde (für die Fehlermeldung).
    let mut qualitaet: Option<(u8, String)> = None;
    let mut ziel = Ziel::Arbeitsordner;
    let mut teilung = Teilung::Keine;
    let mut nur_ordner = false;
    let mut i = 0;
    while i < argumente.len() {
        let arg = &argumente[i];
        i += 1;
        let text = arg.to_str();
        if nur_ordner || !text.is_some_and(|t| t.starts_with('-')) {
            ordner.push(PathBuf::from(arg));
            continue;
        }
        let text = text.unwrap_or_default();
        let (name, eingebettet) = match text.split_once('=') {
            Some((n, w)) if n.starts_with("--") => (n, Some(w.to_owned())),
            _ => (text, None),
        };
        // Wert der Option: `--name=wert` oder das nächste Argument.
        let mut wert = |name: &str| -> Result<String, String> {
            if let Some(w) = &eingebettet {
                return Ok(w.clone());
            }
            let w = argumente
                .get(i)
                .ok_or_else(|| T::BrauchtWert.f(sprache, &[("name", &name)]))?;
            i += 1;
            w.to_str()
                .map(str::to_owned)
                .ok_or_else(|| T::KeinGueltigerText.f(sprache, &[("name", &name)]))
        };
        match option_deutsch(name) {
            "--" => nur_ordner = true,
            "-h" | "--help" | "--hilfe" => return Ok(Befehl::Hilfe),
            "--version" | "-V" => return Ok(Befehl::Version),
            "--methode" => {
                e.regler.methode = match wert(name)?.to_ascii_lowercase().as_str() {
                    "gewichtet" | "weighted" => Methode::Gewichtet,
                    "tiefenkarte" | "depthmap" => Methode::Tiefenkarte,
                    "pyramide" | "pyramid" => Methode::Pyramide,
                    w => return Err(T::MethodeKennt.f(sprache, &[("name", &name), ("w", &w)])),
                };
            }
            "--radius" => {
                radius = Some(zahl(
                    name,
                    &wert(name)?,
                    MethodenParameter::RADIUS,
                    sprache,
                )?);
            }
            "--glaettung" => {
                glaettung = Some(zahl(
                    name,
                    &wert(name)?,
                    MethodenParameter::GLAETTUNG,
                    sprache,
                )?);
            }
            "--ausgabe" => ausgabe = Some(ausgabe_lesen(name, &wert(name)?, sprache)?),
            "--qualitaet" => {
                let q = zahl(name, &wert(name)?, 1..=100, sprache)?;
                let q = u8::try_from(q).map_err(|_| T::ZuGross.f(sprache, &[("name", &name)]))?;
                qualitaet = Some((q, name.to_owned()));
            }
            "--ziel" => {
                let w = wert(name)?;
                if w.is_empty() {
                    return Err(T::BrauchtOrdner.f(sprache, &[("name", &name)]));
                }
                ziel = Ziel::Ordner(PathBuf::from(w));
            }
            "--teilen" => teilung = teilung_lesen(name, &wert(name)?, sprache)?,
            "--belichtung" => e.belichtung_ev = belichtung_lesen(name, &wert(name)?, sprache)?,
            "--ohne-ausrichten" if eingebettet.is_none() => e.ausrichten = false,
            _ => return Err(T::UnbekannteOption.f(sprache, &[("o", &text)])),
        }
    }
    if ordner.is_empty() {
        return Err(T::StapelnOhneOrdner.f(sprache, &[("befehl", &befehl)]));
    }
    let werk = MethodenParameter::werkseinstellung(e.regler.methode);
    e.regler.radius = radius.unwrap_or(werk.radius);
    e.regler.glaettung = glaettung.unwrap_or(werk.glaettung);
    let format = match (ausgabe, qualitaet) {
        (Some("jpeg"), q) => Format::Jpeg {
            qualitaet: q.map_or(JPEG_STANDARD, |(q, _)| q),
        },
        (_, Some((_, name))) => {
            return Err(T::QualitaetNurJpeg.f(sprache, &[("name", &name)]));
        }
        (Some("png"), None) => Format::Png16,
        _ => Format::Tiff16,
    };
    e.format = format;
    Ok(Befehl::Stapeln(Stapelauftrag {
        ordner,
        einstellungen: e,
        format,
        ziel,
        teilung,
    }))
}

fn belichtung_lesen(name: &str, w: &str, sprache: Sprache) -> Result<f32, String> {
    let ev: f32 = w
        .replace(',', ".")
        .parse()
        .map_err(|_| T::ZahlErwartet.f(sprache, &[("name", &name), ("w", &w)]))?;
    if !ev.is_finite() || !(-20.0..=20.0).contains(&ev) {
        return Err(T::BelichtungBereich.f(sprache, &[("name", &name), ("w", &w)]));
    }
    Ok(ev)
}

fn ausgabe_lesen(name: &str, w: &str, sprache: Sprache) -> Result<&'static str, String> {
    Ok(match w.to_ascii_lowercase().as_str() {
        "tiff" | "tif" => "tiff",
        "png" => "png",
        "jpeg" | "jpg" => "jpeg",
        w => return Err(T::AusgabeKennt.f(sprache, &[("name", &name), ("w", &w)])),
    })
}

/// Eintrag im Menü Stapel.
pub fn menue(ui: &mut egui::Ui, app: &mut App) {
    ui.separator();
    if ui.button(app.t(T::StapelverarbeitungPunkte)).clicked() {
        app.stapel.oeffnen(app.sitzung.as_ref());
    }
}

fn zahl(
    name: &str,
    w: &str,
    bereich: std::ops::RangeInclusive<u32>,
    sprache: Sprache,
) -> Result<u32, String> {
    let z: u32 = w
        .parse()
        .map_err(|_| T::GanzeZahlErwartet.f(sprache, &[("name", &name), ("w", &w)]))?;
    if !bereich.contains(&z) {
        return Err(T::ZahlBereich.f(
            sprache,
            &[
                ("name", &name),
                ("von", bereich.start()),
                ("bis", bereich.end()),
                ("z", &z),
            ],
        ));
    }
    Ok(z)
}

fn teilung_lesen(name: &str, w: &str, sprache: Sprache) -> Result<Teilung, String> {
    let falsch = || T::TeilenFalsch.f(sprache, &[("name", &name), ("w", &w)]);
    let (art, zahl) = w.split_once('=').ok_or_else(falsch)?;
    match art {
        "zeit" | "time" => {
            let sekunden: u64 = zahl.parse().map_err(|_| falsch())?;
            Ok(Teilung::Zeit { sekunden })
        }
        "anzahl" | "count" => {
            let n: usize = zahl.parse().map_err(|_| falsch())?;
            if n < 2 {
                // Wertname so, wie er geschrieben wurde (anzahl= oder count=).
                return Err(T::AnzahlAbZwei.f(sprache, &[("name", &name), ("art", &art)]));
            }
            Ok(Teilung::Anzahl { n })
        }
        _ => Err(falsch()),
    }
}

/// Rechnet einen Auftrag ohne Fenster (Zeilen deutsch, siehe [`stapeln_in`]).
/// Liefert den Exitcode: 0 alles fertig, 1 mindestens eine Reihe gescheitert.
pub fn stapeln(a: &Stapelauftrag, meldungen: &mut impl Write) -> u8 {
    stapeln_in(a, meldungen, Sprache::De)
}

/// Rechnet einen Auftrag ohne Fenster. Schreibt je Reihe eine Zeile nach `meldungen`, in
/// `sprache`; Fehler aus Engine und Kern werden übersetzt, soweit bekannt.
/// Liefert den Exitcode: 0 alles fertig, 1 mindestens eine Reihe gescheitert.
pub fn stapeln_in(a: &Stapelauftrag, meldungen: &mut impl Write, sprache: Sprache) -> u8 {
    let mut w = Warteschlange::neu(a.einstellungen.clone());
    w.format = a.format;
    w.ziel = a.ziel.clone();
    for o in &a.ordner {
        w.ordner_hinzufuegen(o, a.teilung);
    }
    for p in &w.uebersprungen {
        let pfad = p.display().to_string().replace(['\r', '\n'], " ");
        let _ = writeln!(
            meldungen,
            "{}",
            T::EinzelneUebersprungen.f(sprache, &[("pfad", &pfad)])
        );
    }
    let n = w.reihen.len();
    let namen: Vec<String> = w.reihen.iter().map(|r| r.name.clone()).collect();
    let mut fehler = false;
    w.abarbeiten(&AtomicBool::new(false), |i, s| {
        if !s.beendet() {
            return;
        }
        fehler |= !matches!(s, Status::Fertig { .. });
        let name = namen.get(i).map_or("", String::as_str);
        // Eine verlorene Fortschrittszeile (stderr geschlossen) hält die Arbeit nicht auf.
        let zeile = statuszeile_in(sprache, s).replace(['\r', '\n'], " ");
        let _ = writeln!(meldungen, "[{}/{n}] {name}: {zeile}", i + 1);
    });
    u8::from(fehler)
}

/// Status als Klartext für Kommandozeile und Tooltip (Deutsch, siehe [`statuszeile_in`]).
#[must_use]
pub fn statuszeile(s: &Status) -> String {
    statuszeile_in(Sprache::De, s)
}

/// Status als Klartext in der gewählten Sprache.
#[must_use]
pub fn statuszeile_in(sprache: Sprache, s: &Status) -> String {
    match s {
        Status::Wartet => T::StatusWartet.in_(sprache).into(),
        Status::Laeuft { schritt, anteil } => T::StatusLaeuft.f(
            sprache,
            &[
                (
                    "p",
                    &fokus_texte::fmt_prozent_in(sprache, f64::from(*anteil), 0),
                ),
                ("schritt", &app::schritt_wort_in(sprache, *schritt)),
            ],
        ),
        Status::Fertig { datei, dauer_s, .. } => T::StatusFertig.f(
            sprache,
            &[
                ("datei", &datei.display()),
                (
                    "dauer",
                    &fokus_texte::fmt_einheit_in(sprache, *dauer_s, 1, "s"),
                ),
            ],
        ),
        Status::Fehler(t) => T::StatusFehler.f(sprache, &[("fehler", &fremdtext(sprache, t))]),
        Status::Abgebrochen => T::StatusAbgebrochen.in_(sprache).into(),
    }
}

// ----------------------------- Oberfläche -----------------------------

/// Wie die Ansicht teilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TeilenArt {
    #[default]
    Keine,
    Zeit,
    Anzahl,
}

/// Zustand der Ansicht Stapelverarbeitung.
pub struct Stapel {
    /// Ansicht ersetzt die Mitte.
    pub offen: bool,
    pub warteschlange: Warteschlange,
    pub teilen: TeilenArt,
    pub sekunden: u64,
    pub anzahl: usize,
    /// Zielordner; leer = Arbeitsordner der Reihe (`.fokusstapel-studio` im Quellordner oder der Rückfallordner).
    pub ziel: String,
    pub ordnerwahl: Option<Ordnerwahl>,
    pub abarbeitung: Option<Abarbeitung>,
    /// Seit dem letzten [`nachfuehren`] fertig gewordene Reihen: Arbeitsordner ihrer
    /// Sitzung und Ergebnis, zur Übernahme in die offene Sitzung des Fensters.
    pub neu_fertig: Vec<(PathBuf, Ergebnis)>,
    /// Zahl der aktiven Bilder je Ordnerreihe, einmal beim ersten Zeigen ermittelt
    /// (`None`: Ordner nicht lesbar). Die Liste zeigt die Zahl statt des Pfads.
    pub bildzahlen: HashMap<PathBuf, Option<usize>>,
}

impl Default for Stapel {
    fn default() -> Self {
        Self {
            offen: false,
            warteschlange: Warteschlange::default(),
            teilen: TeilenArt::Keine,
            sekunden: 10,
            anzahl: 10,
            ziel: String::new(),
            ordnerwahl: None,
            abarbeitung: None,
            neu_fertig: Vec::new(),
            bildzahlen: HashMap::new(),
        }
    }
}

impl Stapel {
    /// Öffnet die Ansicht. Ist die Schlange leer und läuft nichts, gelten die
    /// Einstellungen der offenen Sitzung.
    pub fn oeffnen(&mut self, sitzung: Option<&studio_kern::sitzung::Sitzung>) {
        self.offen = true;
        if let Some(s) = sitzung {
            if self.warteschlange.reihen.is_empty() && !self.laeuft() {
                self.warteschlange.einstellungen = s.einstellungen.clone();
                self.warteschlange.format = s.einstellungen.format;
            }
        }
    }

    /// Teilung nach der Auswahl in der Ansicht.
    #[must_use]
    pub fn teilung(&self) -> Teilung {
        match self.teilen {
            TeilenArt::Keine => Teilung::Keine,
            TeilenArt::Zeit => Teilung::Zeit {
                sekunden: self.sekunden,
            },
            TeilenArt::Anzahl => Teilung::Anzahl {
                n: self.anzahl.max(2),
            },
        }
    }

    /// Läuft gerade eine Abarbeitung?
    #[must_use]
    pub fn laeuft(&self) -> bool {
        self.abarbeitung.is_some()
    }

    /// Abgelegte Pfade (Meldung deutsch, siehe [`Self::ablegen_in`]).
    pub fn ablegen(&mut self, pfade: &[PathBuf]) -> (Stufe, String) {
        self.ablegen_in(pfade, Sprache::De)
    }

    /// Abgelegte Pfade: Ordner je als Reihe(n), Bilddateien zusammen als Reihe(n).
    /// Liefert die Meldung für die Meldungszeile in `sprache`.
    pub fn ablegen_in(&mut self, pfade: &[PathBuf], sprache: Sprache) -> (Stufe, String) {
        if self.laeuft() {
            return (Stufe::Hinweis, T::NichtsHinzufuegen.in_(sprache).into());
        }
        let teilung = self.teilung();
        let einzeln_vorher = self.warteschlange.uebersprungen.len();
        let mut neu = 0;
        for o in pfade.iter().filter(|p| p.is_dir()) {
            neu += self.warteschlange.ordner_hinzufuegen(o, teilung);
        }
        let bilder: Vec<PathBuf> = pfade
            .iter()
            .filter(|p| !p.is_dir() && arbeiter::ist_bild(p))
            .cloned()
            .collect();
        neu += self.warteschlange.dateien_hinzufuegen(&bilder, teilung);
        let einzeln = self.warteschlange.uebersprungen.len() - einzeln_vorher;
        let reihen = reihen_wort_in(sprache, neu);
        if neu == 0 {
            (
                Stufe::Warnung,
                T::KeinOrdnerKeineBilddatei.in_(sprache).into(),
            )
        } else if einzeln > 0 {
            let k = if einzeln == 1 {
                T::HinzugefuegtEinzelne
            } else {
                T::HinzugefuegtEinzelneMehrere
            };
            (
                Stufe::Warnung,
                k.f(sprache, &[("reihen", &reihen), ("n", &einzeln)]),
            )
        } else {
            (
                Stufe::Hinweis,
                T::Hinzugefuegt.f(sprache, &[("reihen", &reihen)]),
            )
        }
    }

    /// Startet die offenen Reihen.
    ///
    /// # Errors
    /// Text für die Meldungszeile.
    pub fn starten(&mut self) -> Result<(), String> {
        self.starten_in(Sprache::De)
    }

    /// Wie [`Self::starten`], Meldung in `sprache`.
    ///
    /// # Errors
    /// Text für die Meldungszeile.
    pub fn starten_in(&mut self, sprache: Sprache) -> Result<(), String> {
        if self.laeuft() {
            return Err(T::LaeuftSchon.in_(sprache).into());
        }
        let ziel = self.ziel.trim();
        self.warteschlange.ziel = if ziel.is_empty() {
            Ziel::Arbeitsordner
        } else {
            Ziel::Ordner(PathBuf::from(ziel))
        };
        self.warteschlange.einstellungen.format = self.warteschlange.format;
        let a = Abarbeitung::starten(&self.warteschlange)
            .map_err(|e| fremdtext(sprache, &e.to_string()))?;
        for &i in a.auswahl() {
            self.warteschlange.reihen[i].status = Status::Wartet;
        }
        self.abarbeitung = Some(a);
        Ok(())
    }

    /// Holt den Stand der Abarbeitung (Meldung deutsch, siehe [`Self::abgleichen_in`]).
    pub fn abgleichen(&mut self) -> Option<(Stufe, String)> {
        self.abgleichen_in(Sprache::De)
    }

    /// Holt den Stand der Abarbeitung. `Some(meldung)` in `sprache`, wenn sie eben zu Ende
    /// ging.
    pub fn abgleichen_in(&mut self, sprache: Sprache) -> Option<(Stufe, String)> {
        let a = self.abarbeitung.as_ref()?;
        let fertig = a.fertig();
        for (r, s) in self.warteschlange.reihen.iter_mut().zip(a.status()) {
            // Übergang zu „fertig“ genau einmal je Ergebnis merken.
            if let Status::Fertig {
                arbeitsordner,
                ergebnis,
                ..
            } = &s
            {
                if !matches!(r.status, Status::Fertig { .. }) {
                    self.neu_fertig
                        .push((arbeitsordner.clone(), ergebnis.as_ref().clone()));
                }
            }
            r.status = s;
        }
        if !fertig {
            return None;
        }
        let auswahl = a.auswahl().to_vec();
        self.abarbeitung = None;
        let reihen = &self.warteschlange.reihen;
        let zaehlen =
            |f: fn(&Status) -> bool| auswahl.iter().filter(|&&i| f(&reihen[i].status)).count();
        let gut = zaehlen(|s| matches!(s, Status::Fertig { .. }));
        let schlecht = zaehlen(|s| matches!(s, Status::Fehler(_)));
        let mit_fehler = if schlecht > 0 {
            T::MitFehler.f(sprache, &[("n", &schlecht)])
        } else {
            String::new()
        };
        let text = T::StapelBeendet.f(
            sprache,
            &[
                ("gut", &gut),
                ("n", &auswahl.len()),
                ("fehler", &mit_fehler),
            ],
        );
        Some((
            if schlecht > 0 {
                Stufe::Warnung
            } else {
                Stufe::Hinweis
            },
            text,
        ))
    }
}

/// „1 Reihe“, „2 Reihen“ (Deutsch, siehe [`reihen_wort_in`]).
#[must_use]
pub fn reihen_wort(n: usize) -> String {
    reihen_wort_in(Sprache::De, n)
}

/// „1 Reihe“, „2 Reihen“ / „1 series“, „2 series“.
#[must_use]
pub fn reihen_wort_in(sprache: Sprache, n: usize) -> String {
    if n == 1 {
        T::EineReihe.in_(sprache).into()
    } else {
        T::Reihen.f(sprache, &[("n", &n)])
    }
}

fn format_wort(f: Format, sprache: Sprache) -> String {
    match f {
        Format::Tiff16 => T::Tiff16.in_(sprache).into(),
        Format::Png16 => T::Png16.in_(sprache).into(),
        Format::Jpeg { qualitaet } => format!("JPEG {qualitaet}"),
    }
}

/// Zweite Spalte der Stapelliste: Bildzahl der Reihe („18 Bilder“), nie der Pfad (der
/// steht im Tooltip). Für Ordner zählt `Sitzung::oeffnen` einmal die aktiven Bilder;
/// das Ergebnis bleibt in `zahlen`, damit nicht jedes Bild den Ordner liest.
///
/// Ist der Ordner im Fenster offen, gilt die Zahl der offenen Sitzung (`offen`): Dort
/// abgewählte Bilder sollen sofort aus der Zahl verschwinden.
fn bildzahl(
    q: &Quelle,
    zahlen: &mut HashMap<PathBuf, Option<usize>>,
    offen: Option<(&Path, usize)>,
    sprache: Sprache,
) -> String {
    let n = match q {
        Quelle::Ordner(o) if offen.is_some_and(|(p, _)| p == o.as_path()) => offen.map(|(_, n)| n),
        Quelle::Ordner(o) => *zahlen.entry(o.clone()).or_insert_with(|| {
            studio_kern::sitzung::Sitzung::oeffnen(o)
                .ok()
                .map(|s| s.aktive().len())
        }),
        Quelle::Dateien(d) => Some(d.len()),
    };
    match n {
        Some(1) => T::EinBild.in_(sprache).to_owned(),
        Some(n) => T::Bilder.f(sprache, &[("n", &n)]),
        None => T::OrdnerNichtLesbar.in_(sprache).to_owned(),
    }
}

/// Tooltip zur Bildzahl: wo die Reihe liegt.
fn herkunft(q: &Quelle, sprache: Sprache) -> String {
    match q {
        Quelle::Ordner(o) => o.display().to_string(),
        Quelle::Dateien(d) => d.first().and_then(|p| p.parent()).map_or_else(
            || T::EinzelneDateien.in_(sprache).to_owned(),
            |o| T::DateienAus.f(sprache, &[("pfad", &o.display())]),
        ),
    }
}

/// Je Bild, auch bei geschlossener Ansicht: Stand der Abarbeitung holen, Ende melden,
/// solange sie läuft neu zeichnen lassen.
///
/// Ein fertiges Ergebnis, dessen Sitzung das Fenster gerade offen hat (gleicher
/// Arbeitsordner), kommt per [`App::ergebnis_einlegen`] in die offene Sitzung. Sonst
/// schriebe das Fenster beim nächsten Speichern seine ältere Kopie ohne das Ergebnis.
pub fn nachfuehren(app: &mut App, ctx: &egui::Context) {
    let ende = app.stapel.abgleichen_in(app.sprache);
    for (arbeitsordner, e) in std::mem::take(&mut app.stapel.neu_fertig) {
        let ordner = app
            .sitzung
            .as_ref()
            .filter(|s| s.arbeitsordner == arbeitsordner)
            .map(|s| s.ordner.clone());
        if let Some(o) = ordner {
            app.ergebnis_einlegen(Some(&o), e);
        }
    }
    if let Some((stufe, text)) = ende {
        app.melden(stufe, text);
    }
    if app.stapel.laeuft() {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

/// Zeichnet die Ansicht in die Mitte.
pub fn zeigen(ui: &mut egui::Ui, app: &mut App) {
    if let Some(w) = &mut app.stapel.ordnerwahl {
        let wahl = ordnerwahl::zeigen_in(
            ui,
            w,
            &app.vorlieben.zuletzt,
            &mut app.arbeiter,
            None,
            app.sprache,
        );
        match wahl {
            Some(Wahl::Oeffnen(p)) => {
                app.stapel.ordnerwahl = None;
                let (stufe, text) = app.stapel.ablegen_in(&[p], app.sprache);
                app.melden(stufe, text);
            }
            Some(Wahl::Abbrechen | Wahl::Speichern { .. }) => app.stapel.ordnerwahl = None,
            None => {}
        }
        return;
    }
    let f = stil::farben(ui.ctx());
    let laeuft = app.stapel.laeuft();
    ui.horizontal(|ui| {
        ui.heading(app.t(T::Stapelverarbeitung));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if k::knopf_sekundaer(ui, app.t(T::Schliessen))
                .on_hover_text(app.t(T::SchliessenTipp))
                .clicked()
            {
                app.stapel.offen = false;
            }
        });
    });
    ui.add_space(abstand::S);
    ui.add_enabled_ui(!laeuft, |ui| werkzeuge(ui, app, laeuft));
    ui.add_space(abstand::S);
    let e = &app.stapel.warteschlange.einstellungen;
    ui.label(
        RichText::new(app.tf(
            T::AlleReihen,
            &[
                ("m", &app::methode_name_in(app.sprache, e.regler.methode)),
                ("r", &e.regler.radius),
                ("g", &e.regler.glaettung),
                (
                    "a",
                    &app.t(if e.ausrichten {
                        T::AusrichtenKlein
                    } else {
                        T::OhneAusrichten
                    }),
                ),
                (
                    "f",
                    &format_wort(app.stapel.warteschlange.format, app.sprache),
                ),
            ],
        ))
        .color(f.text_leise),
    );
    ui.add_space(abstand::S);
    ui.separator();
    let unten = stil::HOEHE_HAUPT + abstand::XL * 2.0;
    let hoehe = (ui.available_height() - unten).max(stil::HOEHE * 3.0);
    egui::ScrollArea::vertical()
        .max_height(hoehe)
        .auto_shrink([false, true])
        .show(ui, |ui| liste(ui, app));
    ui.separator();
    unten_zeigen(ui, app);
}

/// Wie `k::mit_grund` mit `k::knopf_sekundaer`, aber ohne eigene Unter-Ui: Nur so kann
/// `horizontal_wrapped` den Knopf als Ganzes in die nächste Zeile setzen; in der Unter-Ui
/// ragte er bei 960 × 640 ins Einstellungspanel.
fn sekundaer_mit_grund(ui: &mut egui::Ui, frei: bool, grund: &str, text: &str) -> egui::Response {
    // Auch wenn `frei` gilt, kann eine äußere Sperre den Knopf ausgrauen; der Tooltip für
    // gesperrte Knöpfe erscheint nur dann, also immer anhängen.
    ui.add_enabled(
        frei,
        egui::Button::new(text).min_size(egui::vec2(0.0, stil::HOEHE)),
    )
    .on_disabled_hover_text(grund)
}

/// Werkzeugzeile der Stapelverarbeitung. Während sie läuft, ist alles gesperrt; jedes
/// Bedienelement nennt dann per Tooltip den Grund (`on_hover_text`
/// erscheint an gesperrten Elementen nicht).
fn werkzeuge(ui: &mut egui::Ui, app: &mut App, laeuft: bool) {
    let sprache = app.sprache;
    let t = |k: T| k.in_(sprache);
    let sperre = t(T::SperreStapelLaeuft);
    ui.horizontal_wrapped(|ui| {
        // Knöpfe rutschen ganz in die nächste Zeile, statt ihre Beschriftung Silbe für
        // Silbe umzubrechen (sah bei 960 × 640 so aus: „Einst/ellun/gen …“).
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        if k::knopf_sekundaer(ui, t(T::OrdnerHinzufuegen))
            .on_hover_text(t(T::OrdnerHinzufuegenTipp))
            .on_disabled_hover_text(sperre)
            .clicked()
        {
            let start = app
                .stapel
                .warteschlange
                .reihen
                .iter()
                .rev()
                .find_map(|r| match &r.quelle {
                    Quelle::Ordner(o) => o.parent().map(Path::to_owned),
                    Quelle::Dateien(d) => d
                        .first()
                        .and_then(|p| p.parent()?.parent())
                        .map(Path::to_owned),
                })
                .or_else(|| app.vorlieben.zuletzt.first().cloned())
                .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/"));
            app.stapel.ordnerwahl = Some(Ordnerwahl::oeffnen(start, &mut app.arbeiter));
        }
        let offen = app.sitzung.as_ref().map(|s| s.ordner.clone());
        let grund = if laeuft {
            sperre
        } else {
            t(T::KeinOrdnerOffen)
        };
        if sekundaer_mit_grund(ui, offen.is_some(), grund, t(T::OffenenHinzufuegen)).clicked() {
            if let Some(o) = offen {
                let (stufe, text) = app.stapel.ablegen_in(&[o], sprache);
                app.melden(stufe, text);
            }
        }
        if sekundaer_mit_grund(
            ui,
            app.sitzung.is_some(),
            grund,
            t(T::EinstellungenUebernehmen),
        )
        .on_hover_text(t(T::StapelEinstTipp))
        .on_disabled_hover_text(grund)
        .clicked()
        {
            if let Some(s) = &app.sitzung {
                app.stapel.warteschlange.einstellungen = s.einstellungen.clone();
                app.stapel.warteschlange.format = s.einstellungen.format;
                app.melden(Stufe::Hinweis, t(T::EinstSitzungUebernommen));
            }
        }
    });
    ui.add_space(abstand::XS);
    teilen_und_ziel(ui, app, sperre);
}

/// Zweite Werkzeugzeile: Teilen und Ziel; `sperre` ist der Grund, falls gesperrt.
fn teilen_und_ziel(ui: &mut egui::Ui, app: &mut App, sperre: &str) {
    let sprache = app.sprache;
    let t = |k: T| k.in_(sprache);
    ui.horizontal_wrapped(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let st = &mut app.stapel;
        ui.label(t(T::OrdnerTeilen));
        egui::ComboBox::from_id_salt("stapel-teilen")
            .selected_text(t(match st.teilen {
                TeilenArt::Keine => T::TeilenNicht,
                TeilenArt::Zeit => T::TeilenZeit,
                TeilenArt::Anzahl => T::TeilenAnzahl,
            }))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut st.teilen, TeilenArt::Keine, t(T::TeilenNicht));
                ui.selectable_value(&mut st.teilen, TeilenArt::Zeit, t(T::TeilenZeit));
                ui.selectable_value(&mut st.teilen, TeilenArt::Anzahl, t(T::TeilenAnzahl));
            })
            .response
            .on_hover_text(t(T::TeilenTipp))
            .on_disabled_hover_text(sperre);
        match st.teilen {
            TeilenArt::Keine => {}
            TeilenArt::Zeit => {
                ui.add(
                    egui::DragValue::new(&mut st.sekunden)
                        .range(0..=86_400)
                        .suffix(" s"),
                )
                .on_hover_text(t(T::SekundenTipp))
                .on_disabled_hover_text(sperre);
            }
            TeilenArt::Anzahl => {
                ui.add(
                    egui::DragValue::new(&mut st.anzahl)
                        .range(2..=10_000)
                        .suffix(t(T::BilderEinheit)),
                )
                .on_hover_text(t(T::AnzahlTipp))
                .on_disabled_hover_text(sperre);
            }
        }
        ui.add_space(abstand::M);
        // Beschriftung und Feld bleiben beim Umbrechen beisammen.
        ui.horizontal(|ui| {
            ui.label(t(T::Ziel));
            ui.add(
                egui::TextEdit::singleline(&mut st.ziel)
                    .desired_width(280.0)
                    .hint_text(t(T::ZielHinweis)),
            )
            .on_hover_text(t(T::ZielTipp))
            .on_disabled_hover_text(sperre);
        });
    });
}

fn liste(ui: &mut egui::Ui, app: &mut App) {
    let f = stil::farben(ui.ctx());
    let sprache = app.sprache;
    let t = |k: T| k.in_(sprache);
    if app.stapel.warteschlange.reihen.is_empty() {
        ui.add_space(abstand::L);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(t(T::NochKeineReihe)).color(f.text_leise));
        });
        return;
    }
    let laeuft = app.stapel.laeuft();
    let mut weg = None;
    egui::Grid::new("stapel-reihen")
        .num_columns(4)
        .striped(true)
        .spacing(egui::vec2(abstand::M, abstand::S))
        .show(ui, |ui| {
            // Name und Stand brechen nie Buchstabe für Buchstabe um (sah so aus bei
            // „beispielreihe“ in 1440 × 900). Die zweite Spalte zeigt die Bildzahl statt des
            // Pfads: ein gekürzter Pfad fiel im Grid auf „/ho…“ zusammen (die Spalte nimmt
            // die Mindestbreite des Vorbilds) und verriet trotzdem den Anfang des Pfads.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            let offen = app
                .sitzung
                .as_ref()
                .map(|s| (s.ordner.as_path(), s.aktive().len()));
            let st = &mut app.stapel;
            for (i, r) in st.warteschlange.reihen.iter().enumerate() {
                ui.label(RichText::new(&r.name).font(stil::zahl(stil::SCHRIFT_BETONT)));
                ui.label(
                    RichText::new(bildzahl(&r.quelle, &mut st.bildzahlen, offen, sprache))
                        .color(f.text_leise),
                )
                .on_hover_text(herkunft(&r.quelle, sprache));
                let zeile = statuszeile_in(sprache, &r.status);
                match &r.status {
                    Status::Laeuft { anteil, .. } => {
                        ui.add(
                            egui::ProgressBar::new(*anteil)
                                .fill(f.akzent)
                                .desired_width(200.0)
                                .text(zeile),
                        );
                    }
                    Status::Fehler(_) => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&zeile).color(k::stufenfarbe(ui.ctx(), Stufe::Halt)),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&zeile);
                    }
                    Status::Fertig { datei, .. } => {
                        let name = datei
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        ui.label(T::FertigName.f(sprache, &[("name", &name)]))
                            .on_hover_text(&zeile);
                    }
                    _ => {
                        ui.label(RichText::new(zeile).color(f.text_leise));
                    }
                }
                if k::mit_grund(ui, !laeuft, t(T::LaeuftGerade), |ui| {
                    ui.small_button(t(T::Entfernen))
                })
                .clicked()
                {
                    weg = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = weg {
        app.stapel.warteschlange.reihen.remove(i);
    }
}

fn unten_zeigen(ui: &mut egui::Ui, app: &mut App) {
    let rendert = app.rendert();
    let sprache = app.sprache;
    let t = |k: T| k.in_(sprache);
    ui.horizontal(|ui| {
        let st = &mut app.stapel;
        if let Some(a) = &st.abarbeitung {
            let text = if a.bricht_ab() {
                t(T::BrecheAb).to_owned()
            } else {
                T::Gesamt.f(
                    sprache,
                    &[(
                        "p",
                        &fokus_texte::fmt_prozent_in(sprache, f64::from(a.gesamt()), 0),
                    )],
                )
            };
            if k::knopf_zerstoererisch(ui, t(T::Abbrechen))
                .on_hover_text(t(T::StapelAbbrechenTipp))
                .clicked()
            {
                a.abbrechen();
            }
            ui.add(
                egui::ProgressBar::new(a.gesamt())
                    .fill(stil::farben(ui.ctx()).akzent)
                    .text(text),
            );
            return;
        }
        let offen = st.warteschlange.offene().len();
        // Nie zwei Läufe gleichzeitig: Speicherbedarf großer Reihen verdoppelte sich sonst.
        let grund = t(if rendert {
            T::RendernImFenster
        } else if st.warteschlange.reihen.is_empty() {
            T::ErstOrdnerHinzufuegen
        } else {
            T::AlleFertig
        });
        let start = k::mit_grund(ui, offen > 0 && !rendert, grund, |ui| {
            let reihen = reihen_wort_in(sprache, offen);
            k::knopf_primaer(ui, &T::StartReihen.f(sprache, &[("reihen", &reihen)]))
        })
        .clicked();
        let fertige = st.warteschlange.reihen.len() - offen;
        if k::mit_grund(ui, fertige > 0, t(T::NochKeineFertig), |ui| {
            k::knopf_sekundaer(ui, t(T::FertigeEntfernen))
        })
        .clicked()
        {
            st.warteschlange
                .reihen
                .retain(|r| !matches!(r.status, Status::Fertig { .. }));
        }
        if start {
            match st.starten_in(sprache) {
                Ok(()) => app.melden(Stufe::Hinweis, t(T::StapelGestartet)),
                Err(e) => app.melden(Stufe::Halt, T::NichtGestartet.f(sprache, &[("fehler", &e)])),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    // Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn lesen(argumente: &[&str], ordner: &[&str]) -> Result<Befehl, String> {
        let argumente: Vec<OsString> = argumente.iter().map(OsString::from).collect();
        befehl_lesen_mit(&argumente, Sprache::De, |p| {
            ordner.iter().any(|o| Path::new(o) == p)
        })
    }

    /// Ein vorhandener Ordner `stack` oder `help` öffnet allein das Fenster mit ihm; ohne
    /// diesen Ordner oder mit weiteren Argumenten gelten die Unterbefehle.
    #[test]
    fn ordner_stack_und_help_bleiben_oeffenbar() {
        for name in ["stack", "help"] {
            assert!(
                matches!(lesen(&[name], &[name]), Ok(Befehl::Fenster(Some(p))) if p == Path::new(name)),
                "{name}"
            );
        }
        assert_eq!(
            lesen(&["stack"], &[]).unwrap_err(),
            "stack braucht mindestens einen ORDNER"
        );
        assert!(matches!(lesen(&["help"], &[]), Ok(Befehl::Hilfe)));
        assert!(matches!(
            lesen(&["stack", "/a"], &["stack"]),
            Ok(Befehl::Stapeln(_))
        ));
        // Die deutschen Unterbefehle bleiben reserviert, wie auf main.
        assert!(matches!(lesen(&["hilfe"], &["hilfe"]), Ok(Befehl::Hilfe)));
    }
}
