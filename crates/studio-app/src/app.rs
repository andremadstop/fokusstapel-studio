//! Rahmen der App: Menü, Tastatur, Drag-and-drop, Panels anordnen, Zustand, Meldungszeile,
//! entprelltes Speichern der Sitzung.
//!
//! Die Bereiche zeichnen mit `&mut App` und legen alles, was über ihren Bereich hinaus
//! wirkt, als [`Aktion`] ab; ausgeführt wird am Ende des Durchlaufs in [`App::ausfuehren`].
use crate::{
    arbeiter::{self, Arbeiter, Auftrag, Dienste, Ereignis},
    ausgaben, bild, einstellungen,
    ordnerwahl::{self, Ordnerwahl, Wahl},
    quellen,
    texte::{fremdtext, Sprache, T},
    texturen::Texturen,
    vorlieben::{self, Vorlieben},
};
use egui::{Key, KeyboardShortcut, Modifiers, RichText};
use fokus_gestaltung::{
    komponenten as k,
    stil::{self, abstand},
};
use fokus_texte::Stufe;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
use studio_kern::{
    render::{Lauf, Schritt},
    sitzung::{Ergebnis, Format, Sitzung},
    KernFehler, Methode, MethodenParameter,
};

/// Ruhezeit nach der letzten Änderung, bevor `sitzung.json` geschrieben wird.
pub const ENTPRELLEN_S: f64 = 1.0;

pub const STRG_O: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
pub const STRG_S: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
/// Tastenkürzel in Klartext in der Sprache der Oberfläche: Deutsch „Strg+R“,
/// „Strg+Umschalt+Z“ (wie in der Hilfe), Englisch wie egui („Ctrl+R“).
#[must_use]
pub fn kuerzel(ctx: &egui::Context, sprache: Sprache, s: &KeyboardShortcut) -> String {
    match sprache {
        Sprache::En => ctx.format_shortcut(s),
        Sprache::De => s.format(
            &egui::ModifierNames {
                is_short: false,
                alt: "Alt",
                ctrl: "Strg",
                shift: "Umschalt",
                mac_cmd: "Cmd",
                mac_alt: "Option",
                concat: "+",
            },
            ctx.os().is_mac(),
        ),
    }
}

pub const STRG_R: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::R);
pub const STRG_Q: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Q);

/// Was die Bildfläche zeigt, solange kein Vergleich läuft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anzeige {
    /// Quellbild mit Index in `sitzung.quellen`.
    Quelle(usize),
    /// Ergebnis mit Nummer.
    Ergebnis(u32),
}

/// Inhalt der Mitte. Kein Modaldialog: Ordnerwahl und Hilfe ersetzen die Bildfläche,
/// die Panels bleiben bedienbar.
pub enum Mitte {
    Bild,
    Ordnerwahl(Ordnerwahl),
    Hilfe,
    Ueber,
}

/// Die eine Zeile unten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meldung {
    pub stufe: Stufe,
    pub text: String,
}

/// Wirkung über einen Bereich hinaus.
#[derive(Debug, Clone, PartialEq)]
pub enum Aktion {
    OrdnerwahlZeigen,
    /// Speichern-unter für das Ergebnis mit dieser Nummer (sonst das aktive).
    SpeichernUnter(Option<u32>),
    Oeffnen(PathBuf),
    Ablegen(Vec<PathBuf>),
    Exportieren {
        nummer: u32,
        ziel: PathBuf,
    },
    Rendern,
    Abbrechen,
    QuelleWaehlen(usize),
    QuelleSchritt(isize),
    ErgebnisAktiv(u32),
    EinstellungenUebernehmen(u32),
    ErgebnisLoeschen(u32),
    VergleichUmschalten,
    Einpassen,
    Hundert,
    /// Sitzung hat sich geändert (Haken, Regler, Stern …): entprellt speichern.
    Geaendert,
    MitteZeigen(MitteArt),
    Beenden,
}

/// Mitte ohne eigenen Zustand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MitteArt {
    Bild,
    Hilfe,
    Ueber,
}

/// Startwerte; Tests ersetzen Dienste, Vorliebenpfad und Ausführungsart.
pub struct Start {
    pub ordner: Option<PathBuf>,
    pub dienste: Dienste,
    /// `None`: Vorlieben weder lesen noch schreiben.
    pub vorlieben_pfad: Option<PathBuf>,
    /// Hintergrundaufträge sofort im Zeichenthread ausführen (Tests).
    pub sofort: bool,
    /// Sprache, solange in den Vorlieben keine gewählt ist (Standard: aus der Umgebung;
    /// Tests setzen sie fest, damit sie nicht an `LANG` hängen).
    pub sprache: Sprache,
}

impl Start {
    /// Echte Dienste, Vorlieben unter `$XDG_CONFIG_HOME`, Arbeitsthreads.
    #[must_use]
    pub fn standard(ordner: Option<PathBuf>) -> Self {
        Self {
            ordner,
            dienste: Dienste::default(),
            vorlieben_pfad: vorlieben::standardpfad(),
            sofort: false,
            sprache: fokus_texte::sprache_aus_umgebung(),
        }
    }
}

/// Zählt gezeichnete Bilder und Lücken ohne Bild fürs Zeitprotokoll.
#[derive(Default)]
struct Bildzaehler {
    /// Gezeichnete Bilder seit Start.
    bilder: u64,
    /// Seit dem letzten Bild lief [`App::nebenher`] ohne Bild (Lücke schon gemeldet).
    luecke: bool,
}

/// Zustand des Fensters.
pub struct App {
    pub sitzung: Option<Sitzung>,
    pub meldung: Option<Meldung>,
    /// Gewähltes Quellbild (Index), Ziel von Bild auf/ab und rechte Seite des Vergleichs.
    pub auswahl: Option<usize>,
    /// Aktives Ergebnis (Nummer), linke Seite des Vergleichs und Ziel von Strg+S.
    pub aktiv: Option<u32>,
    pub anzeige: Anzeige,
    pub ansicht: bild::Ansicht,
    pub mitte: Mitte,
    pub vorlieben: Vorlieben,
    vorlieben_pfad: Option<PathBuf>,
    pub(crate) arbeiter: Arbeiter,
    pub(crate) texturen: Texturen,
    pub(crate) lauf: Option<Lauf>,
    /// Quellordner der Sitzung, für die der Lauf rechnet.
    pub(crate) lauf_ordner: Option<PathBuf>,
    /// Zeit (egui) beim Start des Laufs.
    pub(crate) lauf_beginn: f64,
    /// Zeit der letzten ungespeicherten Änderung.
    geaendert_seit: Option<f64>,
    /// Speicherfehler schon gemeldet (eine Meldung je Fehlerserie).
    speicherfehler_gemeldet: bool,
    pub(crate) schaerfe_angefordert: HashSet<PathBuf>,
    pub(crate) schaerfe_fehler: HashMap<PathBuf, String>,
    /// Löschen dieses Ergebnisses wartet auf Bestätigung im Ausgabe-Panel.
    pub loeschen_frage: Option<u32>,
    pub(crate) aktionen: Vec<Aktion>,
    pub(crate) zeit: f64,
    /// egui-Zeit und Uhrzeit beim letzten gezeichneten Bild (vor dem ersten Bild: beim
    /// Anlegen). Solange kein Bild läuft, steht die egui-Zeit still: Daran erkennt
    /// [`App::nebenher`] einen Aufruf ohne Bild und rechnet von hier aus die Zeit weiter.
    zeit_bezug: (f64, std::time::Instant),
    /// Bilder und Sichtbarkeit fürs Zeitprotokoll.
    bildzaehler: Bildzaehler,
    /// Auswahl per Tastatur geändert: Liste scrollt einmal zur Zeile.
    pub(crate) auswahl_neu: bool,
    /// Ansicht Stapelverarbeitung (ersetzt die Mitte, solange offen).
    pub stapel: crate::stapel::Stapel,
    /// Retusche-Pinsel (siehe [`crate::retusche`]).
    pub retusche: crate::retusche::Zustand,
    /// Neuer Fenstertitel, wird im nächsten Bild an das Fenster gegeben.
    titel: Option<String>,
    /// Radius oder Glättung in dieser Sitzung selbst verstellt: Der Methodenwechsel setzt
    /// sie dann nicht mehr auf die Werkseinstellung der Methode (siehe
    /// `einstellungen::regler`). Beim Öffnen gilt als verstellt, was von der
    /// Werkseinstellung der gespeicherten Methode abweicht.
    pub regler_verstellt: bool,
    /// Sprache der Oberfläche (Menü Ansicht, Untermenü Sprache, siehe [`App::sprache_setzen`]).
    pub sprache: Sprache,
}

impl App {
    /// Neue App für eframe, optional mit einem Ordner aus der Kommandozeile.
    #[must_use]
    pub fn neu(cc: &eframe::CreationContext<'_>, ordner: Option<PathBuf>) -> Self {
        Self::mit_start(&cc.egui_ctx, Start::standard(ordner))
    }

    /// Neue App mit frei gewählten Startwerten (auch für Tests).
    #[must_use]
    pub fn mit_start(ctx: &egui::Context, start: Start) -> Self {
        stil::einrichten(ctx);
        let Start {
            ordner,
            dienste,
            vorlieben_pfad,
            sofort,
            sprache,
        } = start;
        let arbeiter = if sofort {
            Arbeiter::sofort(dienste)
        } else {
            Arbeiter::threads(dienste, ctx)
        };
        let mut meldung = None;
        let vorlieben = match vorlieben_pfad.as_deref().map(Vorlieben::laden) {
            Some(Ok(v)) => v,
            Some(Err(e)) => {
                meldung = Some(Meldung {
                    stufe: Stufe::Warnung,
                    text: fremdtext(sprache, &e),
                });
                Vorlieben::default()
            }
            None => Vorlieben::default(),
        };
        let sprache = vorlieben.sprache.unwrap_or(sprache);
        let mut app = Self {
            sitzung: None,
            meldung,
            auswahl: None,
            aktiv: None,
            anzeige: Anzeige::Quelle(0),
            ansicht: bild::Ansicht::default(),
            mitte: Mitte::Bild,
            vorlieben,
            vorlieben_pfad,
            arbeiter,
            texturen: Texturen::default(),
            lauf: None,
            lauf_ordner: None,
            lauf_beginn: 0.0,
            geaendert_seit: None,
            speicherfehler_gemeldet: false,
            schaerfe_angefordert: HashSet::new(),
            schaerfe_fehler: HashMap::new(),
            loeschen_frage: None,
            aktionen: Vec::new(),
            zeit: 0.0,
            zeit_bezug: (ctx.input(|i| i.time), std::time::Instant::now()),
            bildzaehler: Bildzaehler::default(),
            auswahl_neu: false,
            stapel: crate::stapel::Stapel::default(),
            retusche: crate::retusche::Zustand::mit_sofort(sofort),
            titel: None,
            regler_verstellt: false,
            sprache,
        };
        if let Some(o) = ordner {
            app.oeffnen(&o);
        }
        app
    }

    /// Übernimmt eine fertige Sitzung (nach dem Öffnen oder in Tests).
    ///
    /// Eine noch nicht gespeicherte Änderung der bisherigen Sitzung wird zuerst
    /// eingereiht. Ein laufendes Rendern gehört zur bisherigen Sitzung und wird
    /// abgebrochen; dann liefert die Funktion `true`.
    pub fn sitzung_setzen(&mut self, s: Sitzung) -> bool {
        // Offene Retusche in die bisherige Sitzung schreiben, bevor sie gespeichert wird.
        crate::retusche::neue_sitzung(self);
        if let Some(alt) = self.sitzung.take() {
            if self.geaendert_seit.is_some() {
                self.arbeiter
                    .einreihen(Auftrag::SitzungSpeichern(Box::new(alt)));
            }
        }
        let abgebrochen = if let Some(l) = self.lauf.take() {
            l.abbrechen();
            true
        } else {
            false
        };
        self.lauf_ordner = None;
        self.texturen.leeren(&mut self.arbeiter);
        self.schaerfe_angefordert.clear();
        self.schaerfe_fehler.clear();
        self.auswahl = (!s.quellen.is_empty()).then_some(0);
        self.aktiv = s.ergebnisse.last().map(|e| e.nummer);
        self.anzeige = Anzeige::Quelle(0);
        self.ansicht = bild::Ansicht::default();
        self.loeschen_frage = None;
        self.geaendert_seit = None;
        self.mitte = Mitte::Bild;
        let r = s.einstellungen.regler;
        self.regler_verstellt = r != MethodenParameter::werkseinstellung(r.methode);
        self.sitzung = Some(s);
        abgebrochen
    }

    /// Text in der Sprache der Oberfläche.
    #[must_use]
    pub fn t(&self, k: T) -> &'static str {
        k.in_(self.sprache)
    }

    /// Text mit Werten in der Sprache der Oberfläche (siehe [`T::f`]).
    #[must_use]
    pub fn tf(&self, k: T, werte: &[(&str, &dyn std::fmt::Display)]) -> String {
        k.f(self.sprache, werte)
    }

    /// Meldung aus Engine oder Kern in der Sprache der Oberfläche (siehe [`fremdtext`]).
    #[must_use]
    pub fn fremd(&self, text: &str) -> String {
        fremdtext(self.sprache, text)
    }

    /// Wechselt die Sprache sofort, merkt sie in den Vorlieben und bestätigt in der
    /// Meldungszeile (in der neuen Sprache, damit keine alte Meldung stehen bleibt).
    pub fn sprache_setzen(&mut self, sprache: Sprache) {
        self.sprache = sprache;
        self.vorlieben.sprache = Some(sprache);
        self.melden(Stufe::Hinweis, self.t(T::SpracheGewechselt));
        if let Some(p) = &self.vorlieben_pfad {
            if let Err(e) = self.vorlieben.speichern(p) {
                self.melden(Stufe::Warnung, fremdtext(sprache, &e));
            }
        }
    }

    /// Hinweis, Warnung oder Halt in die Meldungszeile.
    pub fn melden(&mut self, stufe: Stufe, text: impl Into<String>) {
        self.meldung = Some(Meldung {
            stufe,
            text: text.into(),
        });
    }

    /// Ergebnis mit dieser Nummer.
    #[must_use]
    pub fn ergebnis(&self, nummer: u32) -> Option<&Ergebnis> {
        self.sitzung
            .as_ref()?
            .ergebnisse
            .iter()
            .find(|e| e.nummer == nummer)
    }

    /// Warum Rendern gerade nicht geht; `None` heißt: geht.
    #[must_use]
    pub fn render_sperre(&self) -> Option<&'static str> {
        let Some(s) = &self.sitzung else {
            return Some(self.t(T::SperreOrdner));
        };
        if self.lauf.is_some() {
            return Some(self.t(T::SperreRendertSchon));
        }
        if self.stapel.laeuft() {
            return Some(self.t(T::SperreStapelLaeuft));
        }
        if s.quellen.iter().filter(|q| q.aktiv).count() < 2 {
            return Some(self.t(T::SperreZweiQuellen));
        }
        None
    }

    /// Ein Lauf ist aktiv.
    #[must_use]
    pub fn rendert(&self) -> bool {
        self.lauf.is_some()
    }

    /// Noch nicht fertige Hintergrundarbeit (Laden, Speichern) oder ein Lauf.
    #[must_use]
    pub fn beschaeftigt(&self) -> bool {
        self.arbeiter.offen() > 0 || self.lauf.is_some() || self.texturen.wartet()
    }

    /// Ungespeicherte Änderung wartet auf das Entprellen.
    #[must_use]
    pub fn ungespeichert(&self) -> bool {
        self.geaendert_seit.is_some()
    }

    fn oeffnen(&mut self, ordner: &Path) {
        match Sitzung::oeffnen(ordner) {
            Ok(s) => self.geoeffnet(s),
            Err(e) => self.melden(
                Stufe::Halt,
                self.tf(
                    T::NichtGeoeffnet,
                    &[
                        ("pfad", &ordner.display()),
                        ("fehler", &self.fremd(&e.to_string())),
                    ],
                ),
            ),
        }
    }

    fn geoeffnet(&mut self, s: Sitzung) {
        let ordner = s.ordner.clone();
        let n = s.quellen.len();
        crate::protokoll::zeile(|| format!("reihe geöffnet: {n} quellbilder"));
        let abgebrochen = self.sitzung_setzen(s);
        self.vorlieben.merken(&ordner);
        let zusatz = if abgebrochen {
            self.t(T::VorigesAbgebrochen)
        } else {
            ""
        };
        // Nur der Ordnername: Der volle Pfad steht im Menü „Zuletzt geöffnet“ und
        // kürzt sonst bei 960 px gerade die Bildzahl weg (Cognitive load).
        self.melden(
            Stufe::Hinweis,
            self.tf(
                T::Geoeffnet,
                &[
                    ("name", &ordnername(&ordner)),
                    ("n", &n),
                    ("zusatz", &zusatz),
                ],
            ),
        );
        self.titel = Some(format!("{} – fokusstapel-studio", ordnername(&ordner)));
        if let Some(p) = &self.vorlieben_pfad {
            if let Err(e) = self.vorlieben.speichern(p) {
                self.melden(Stufe::Warnung, self.fremd(&e));
            }
        }
    }

    /// Abgelegte Pfade: ein Ordner öffnet ihn, sonst die Bilddateien als Liste.
    fn ablegen(&mut self, pfade: &[PathBuf]) {
        if let Some(o) = pfade.iter().find(|p| p.is_dir()) {
            let o = o.clone();
            self.oeffnen(&o);
            return;
        }
        let bilder: Vec<PathBuf> = pfade
            .iter()
            .filter(|p| arbeiter::ist_bild(p))
            .cloned()
            .collect();
        if bilder.is_empty() {
            self.melden(Stufe::Warnung, self.t(T::KeineBilddatei));
            return;
        }
        match Sitzung::aus_dateien(&bilder) {
            Ok(s) => self.geoeffnet(s),
            Err(e) => self.melden(
                Stufe::Halt,
                self.tf(
                    T::DateienNichtGeoeffnet,
                    &[("fehler", &self.fremd(&e.to_string()))],
                ),
            ),
        }
    }

    /// Zeichnet das ganze Fenster. eframe ruft das je Bild; Tests direkt.
    pub fn zeichnen(&mut self, ui: &mut egui::Ui) {
        let beginn = std::time::Instant::now();
        if crate::protokoll::an() {
            // Abstand zum vorigen Bild, während gezoomt oder gezogen wird: misst Ruckeln
            // samt Zerlegen und GPU, nicht nur die Zeit im eigenen Code.
            let (bewegt, abstand) = ui.ctx().input(|i| {
                (
                    i.smooth_scroll_delta != egui::Vec2::ZERO || i.pointer.is_decidedly_dragging(),
                    i.unstable_dt,
                )
            });
            if bewegt {
                crate::protokoll::zeile(|| {
                    format!("bildabstand bewegt: {:.1} ms", abstand * 1000.0)
                });
            }
        }
        self.zeichnen_innen(ui);
        let dauer = beginn.elapsed();
        if dauer >= crate::protokoll::LANGSAMES_BILD {
            crate::protokoll::zeile(|| format!("langsames bild: {}", crate::protokoll::ms(dauer)));
        }
    }

    fn zeichnen_innen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.zeit = ctx.input(|i| i.time);
        self.zeit_bezug = (self.zeit, std::time::Instant::now());
        self.bild_protokollieren(&ctx);
        self.empfangen(&ctx);
        // Kacheln nur hier, nie in `nebenher`: egui hebt Uploads ohne Bild bis zum nächsten
        // auf, und das Fenster schöbe sie beim Aufwachen alle auf einmal hoch.
        if self.texturen.hochladen(&ctx) {
            ctx.request_repaint();
        }
        self.lauf_pruefen();
        crate::stapel::nachfuehren(self, &ctx);
        self.tastatur(&ctx);
        crate::retusche::tastatur(&ctx, self);
        self.ziehen_und_ablegen(&ctx);

        egui::Panel::top("menue").show(ui, |ui| self.menue(ui));
        egui::Panel::bottom("meldungszeile")
            .resizable(false)
            .show(ui, |ui| self.meldungszeile(ui));
        if self.sitzung.is_some() {
            // Startbreiten folgen der Fenstergröße, damit die Mitte auch bei 960 px trägt.
            let breite = ctx.content_rect().width();
            egui::Panel::right("einstellungen")
                .default_size((breite * 0.2).clamp(240.0, 320.0))
                .size_range(240.0..=440.0)
                .show(ui, |ui| einstellungen::zeigen(ui, self));
            // Ohne Ergebnis trägt die Ausgabeliste nur einen Satz: schmal, damit das Bild
            // den Platz bekommt (Pareto). Mit Ergebnissen folgt die Starthöhe dem Fenster.
            let hoehe = ctx.content_rect().height();
            if self
                .sitzung
                .as_ref()
                .is_some_and(|s| s.ergebnisse.is_empty())
            {
                egui::Panel::bottom("ausgaben-leer")
                    .resizable(false)
                    .exact_size(ausgaben::HOEHE_LEER)
                    .show(ui, |ui| ausgaben::zeigen(ui, self));
            } else {
                egui::Panel::bottom("ausgaben")
                    .default_size((hoehe * 0.19).clamp(ausgaben::HOEHE_MIN, ausgaben::HOEHE))
                    .size_range(ausgaben::HOEHE_MIN..=320.0)
                    .show(ui, |ui| ausgaben::zeigen(ui, self));
            }
            egui::Panel::left("quellen")
                .default_size((breite * 0.17).clamp(200.0, 280.0))
                .size_range(200.0..=420.0)
                .show(ui, |ui| quellen::zeigen(ui, self));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if self.stapel.offen && matches!(self.mitte, Mitte::Bild) {
                crate::stapel::zeigen(ui, self);
            } else {
                self.mitte_zeigen(ui);
            }
        });
        Self::ablage_hinweis(&ctx, self.stapel.offen, self.sprache);
        if let Some(t) = self.titel.take() {
            // Name der offenen Reihe im Fenstertitel (Recognition over recall).
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(t));
        }
        crate::retusche::nachlauf(self, &ctx, true);

        for a in std::mem::take(&mut self.aktionen) {
            self.ausfuehren(a, &ctx);
        }
        self.entprellt_speichern();
        if self.lauf.is_some() || self.geaendert_seit.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Hält den Zustand ohne Zeichnen auf Stand: Ergebnisse der Arbeiter abholen, fertiges
    /// Rendern, Stapel und Retusche übernehmen, Änderungen entprellt speichern. Kacheln
    /// von Großbildern bleiben in der Warteschlange und gehen erst mit dem nächsten Bild
    /// gedrosselt auf die GPU.
    ///
    /// eframe ruft [`eframe::App::logic`] vor jedem Bild im selben Durchlauf wie `ui` und
    /// zusätzlich allein, wenn das Fenster verborgen ist (minimiert, Bildschirm aus) oder
    /// Wayland keine Bilder mehr anfordert. Nur im zweiten Fall ist hier etwas zu tun:
    /// Folgt ein Bild, übernimmt [`App::zeichnen`] alles, sonst liefe jede Arbeit (auch
    /// das gedrosselte Hochladen der Kacheln) je Bild doppelt. Unterschieden wird an der
    /// egui-Zeit: Ein Durchlauf mit Bild setzt sie neu, ein Aufruf ohne Bild nicht.
    pub fn nebenher(&mut self, ctx: &egui::Context) {
        let (bildzeit, uhr) = self.zeit_bezug;
        if ctx.input(|i| i.time).to_bits() != bildzeit.to_bits() {
            return;
        }
        // Ohne Bild steht `input.time` still; die Entprellung braucht laufende Zeit.
        self.zeit = self.zeit.max(bildzeit + uhr.elapsed().as_secs_f64());
        self.luecke_protokollieren(ctx);
        self.empfangen(ctx);
        self.lauf_pruefen();
        crate::stapel::nachfuehren(self, ctx);
        crate::retusche::nachlauf(self, ctx, false);
        // Nur „geändert“ und Exporte vorziehen: Ein Export, der auf das Schreiben der
        // Retusche wartete, kommt aus `retusche::nachlauf` hierher und ginge sonst beim
        // Schließen ohne weiteres Bild verloren. Alles andere stammt aus der Oberfläche
        // und wartet aufs nächste Bild.
        let (jetzt, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.aktionen)
            .into_iter()
            .partition(|a| matches!(a, Aktion::Geaendert | Aktion::Exportieren { .. }));
        self.aktionen = rest;
        for a in jetzt {
            self.ausfuehren(a, ctx);
        }
        self.entprellt_speichern();
        if self.lauf.is_some() || self.geaendert_seit.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Größe der ersten Bilder ins Zeitprotokoll: zeigt, ob das Fenster nach dem Start
    /// weiterzeichnet und welche Größe der Compositor vergeben hat. Nach einer Lücke ohne
    /// Bild meldet es das erste Bild wieder.
    fn bild_protokollieren(&mut self, ctx: &egui::Context) {
        let z = &mut self.bildzaehler;
        z.bilder += 1;
        let n = z.bilder;
        if std::mem::take(&mut z.luecke) {
            let r = ctx.content_rect();
            crate::protokoll::zeile(|| {
                format!("bild {n} nach lücke: {}×{}", r.width(), r.height())
            });
        } else if n <= 3 || n.is_power_of_two() {
            let r = ctx.content_rect();
            crate::protokoll::zeile(|| format!("bild {n}: {}×{}", r.width(), r.height()));
        }
    }

    /// Erster Aufruf ohne Bild seit dem letzten Bild ins Zeitprotokoll. Die Fensterflags
    /// stehen nur zur Auskunft dabei: Unter X11/XWayland meldet winit „minimiert“, unter
    /// nativem Wayland (`KWin`) weder „minimiert“ noch „verdeckt“, auch bei abgeschaltetem
    /// Bildschirm. Verlässlich ist allein, dass kein Bild kam.
    fn luecke_protokollieren(&mut self, ctx: &egui::Context) {
        let z = &mut self.bildzaehler;
        if z.luecke {
            return;
        }
        z.luecke = true;
        let n = z.bilder;
        let (minimiert, verdeckt) = ctx.input(|i| {
            let v = i.viewport();
            (v.minimized, v.occluded)
        });
        let flag = |f: Option<bool>| f.map_or("unbekannt", |b| if b { "ja" } else { "nein" });
        crate::protokoll::zeile(|| {
            format!(
                "nur logik, kein bild (zuletzt bild {n}; minimiert {}, verdeckt {})",
                flag(minimiert),
                flag(verdeckt)
            )
        });
    }

    fn empfangen(&mut self, ctx: &egui::Context) {
        while let Some(e) = self.arbeiter.abholen() {
            match e {
                Ereignis::Miniatur { pfad, ergebnis } => {
                    self.texturen.miniatur_einlegen(ctx, pfad, ergebnis);
                }
                Ereignis::Grossbild { pfad, ergebnis } => {
                    self.texturen.grossbild_einlegen(&pfad, ergebnis);
                }
                Ereignis::Schaerfe { pfad, ergebnis } => match ergebnis {
                    Ok(v) => {
                        if let Some(q) = self
                            .sitzung
                            .as_mut()
                            .and_then(|s| s.quellen.iter_mut().find(|q| q.pfad == pfad))
                        {
                            q.schaerfe = Some(v.clamp(0.0, 1.0));
                            self.aktionen.push(Aktion::Geaendert);
                        }
                    }
                    Err(e) => {
                        self.schaerfe_fehler.insert(pfad, e);
                    }
                },
                Ereignis::Verzeichnis { pfad, ergebnis } => {
                    if let Some(w) = &mut self.stapel.ordnerwahl {
                        w.inhalt_einlegen(&pfad, ergebnis.clone());
                    }
                    if let Mitte::Ordnerwahl(w) = &mut self.mitte {
                        w.inhalt_einlegen(&pfad, ergebnis);
                    }
                }
                Ereignis::Gespeichert(Ok(())) => self.speicherfehler_gemeldet = false,
                Ereignis::Gespeichert(Err(e)) => {
                    if !self.speicherfehler_gemeldet {
                        self.speicherfehler_gemeldet = true;
                        self.melden(
                            Stufe::Warnung,
                            self.tf(T::SitzungNichtGespeichert, &[("fehler", &self.fremd(&e))]),
                        );
                    }
                }
                Ereignis::Exportiert(Ok(p)) => {
                    self.melden(
                        Stufe::Hinweis,
                        self.tf(T::Gespeichert, &[("pfad", &p.display())]),
                    );
                }
                Ereignis::Exportiert(Err(e)) => {
                    self.melden(
                        Stufe::Halt,
                        self.tf(T::NichtGespeichert, &[("fehler", &self.fremd(&e))]),
                    );
                }
            }
        }
    }

    fn lauf_pruefen(&mut self) {
        let Some(lauf) = &mut self.lauf else {
            return;
        };
        let Some(ergebnis) = lauf.ergebnis() else {
            return;
        };
        self.lauf = None;
        let ordner = self.lauf_ordner.take();
        match ergebnis {
            Ok(e) => {
                let _ = self.ergebnis_einlegen(ordner.as_deref(), e);
            }
            Err(KernFehler::Abgebrochen) => {
                self.melden(Stufe::Hinweis, self.t(T::RendernAbgebrochen));
            }
            Err(e) => self.melden(
                Stufe::Halt,
                self.tf(
                    T::RendernGescheitert,
                    &[("fehler", &self.fremd(&e.to_string()))],
                ),
            ),
        }
    }

    /// Fertiges Ergebnis eines Laufs übernehmen, der für die Sitzung in `ordner` gestartet
    /// wurde. Gehört er zu einer anderen als der offenen Sitzung, wird nichts übernommen
    /// (`false`): Die offene Liste darf kein fremdes Ergebnis bekommen.
    pub fn ergebnis_einlegen(&mut self, ordner: Option<&Path>, e: Ergebnis) -> bool {
        let sprache = self.sprache;
        let Some(s) = &mut self.sitzung else {
            return false;
        };
        if ordner != Some(s.ordner.as_path()) {
            self.melden(
                Stufe::Warnung,
                T::FremdesErgebnis.f(sprache, &[("n", &e.nummer)]),
            );
            return false;
        }
        let mut text = T::ErgebnisFertig.f(
            sprache,
            &[("n", &e.nummer), ("kurz", &kurzname_in(sprache, &e))],
        );
        let stufe = if e.hinweise.is_empty() {
            Stufe::Hinweis
        } else {
            // Engine-Hinweise bleiben in `stapel.json` deutsch; übersetzt nur die Anzeige.
            text.push_str(T::EngineTrenner.in_(sprache));
            let hinweise: Vec<String> = e.hinweise.iter().map(|h| fremdtext(sprache, h)).collect();
            text.push_str(&hinweise.join(" · "));
            Stufe::Warnung
        };
        // Eine wiederverwendete Nummer darf keine alte Textur zeigen.
        self.texturen.vergessen(&e.vorschau);
        self.texturen.vergessen(&e.bild);
        self.aktiv = Some(e.nummer);
        self.anzeige = Anzeige::Ergebnis(e.nummer);
        s.ergebnisse.retain(|alt| alt.nummer != e.nummer);
        s.ergebnisse.push(e);
        self.aktionen.push(Aktion::Geaendert);
        self.melden(stufe, text);
        true
    }

    /// Tastenkürzel vor allen Panels verbrauchen, damit kein fokussierter Knopf sie sieht.
    fn tastatur(&mut self, ctx: &egui::Context) {
        let mut a = Vec::new();
        ctx.input_mut(|i| {
            if i.consume_shortcut(&STRG_O) {
                a.push(Aktion::OrdnerwahlZeigen);
            }
            if i.consume_shortcut(&STRG_S) {
                a.push(Aktion::SpeichernUnter(None));
            }
            if i.consume_shortcut(&STRG_R) {
                a.push(Aktion::Rendern);
            }
            if i.consume_shortcut(&STRG_Q) {
                a.push(Aktion::Beenden);
            }
        });
        // Esc schließt zuerst ein offenes Menü; erst danach gilt es der App.
        if !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            a.push(Aktion::Abbrechen);
        }
        if !ctx.egui_wants_keyboard_input() {
            ctx.input_mut(|i| {
                for (taste, aktion) in [
                    (Key::Num0, Aktion::Einpassen),
                    (Key::Num1, Aktion::Hundert),
                    (Key::Space, Aktion::VergleichUmschalten),
                    (Key::PageUp, Aktion::QuelleSchritt(-1)),
                    (Key::PageDown, Aktion::QuelleSchritt(1)),
                    (Key::F1, Aktion::MitteZeigen(MitteArt::Hilfe)),
                ] {
                    if i.consume_key(Modifiers::NONE, taste) {
                        a.push(aktion);
                    }
                }
            });
        }
        self.aktionen.extend(a);
    }

    fn ziehen_und_ablegen(&mut self, ctx: &egui::Context) {
        let pfade: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect()
        });
        if !pfade.is_empty() && self.stapel.offen {
            let (stufe, text) = self.stapel.ablegen_in(&pfade, self.sprache);
            self.melden(stufe, text);
        } else if !pfade.is_empty() {
            self.aktionen.push(Aktion::Ablegen(pfade));
        }
    }

    /// Hinweis über dem ganzen Fenster, solange Dateien darüber schweben. Bei offener
    /// Stapelansicht gehen abgelegte Pfade in die Warteschlange (siehe
    /// [`Self::ziehen_und_ablegen`]); der Text sagt das.
    fn ablage_hinweis(ctx: &egui::Context, stapel_offen: bool, sprache: Sprache) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let r = ctx.content_rect();
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("ablage"),
        ));
        let f = stil::farben(ctx);
        p.rect_filled(r, 0, stil::BILD_ABDUNKELN);
        p.rect_stroke(
            r.shrink(abstand::L),
            stil::RADIUS_GROSS,
            egui::Stroke::new(abstand::XXS, f.akzent),
            egui::StrokeKind::Inside,
        );
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            if stapel_offen {
                T::AblageWarteschlange.in_(sprache)
            } else {
                T::AblageOeffnen.in_(sprache)
            },
            egui::FontId::proportional(stil::SCHRIFT_TITEL),
            stil::BILD_TEXT,
        );
    }

    fn menue(&mut self, ui: &mut egui::Ui) {
        let s = self.sprache;
        let t = |k: T| k.in_(s);
        egui::MenuBar::new().ui(ui, |ui| {
            let fmt = |k: &KeyboardShortcut| kuerzel(ui.ctx(), s, k);
            let (strg_o, strg_s, strg_r, strg_q) =
                (fmt(&STRG_O), fmt(&STRG_S), fmt(&STRG_R), fmt(&STRG_Q));
            ui.menu_button(t(T::MenueDatei), |ui| {
                if ui
                    .add(egui::Button::new(t(T::OeffnenPunkte)).shortcut_text(strg_o))
                    .clicked()
                {
                    self.aktionen.push(Aktion::OrdnerwahlZeigen);
                }
                ui.menu_button(t(T::ZuletztGeoeffnet), |ui| {
                    if self.vorlieben.zuletzt.is_empty() {
                        ui.label(
                            RichText::new(t(T::NochNichts))
                                .color(stil::farben(ui.ctx()).text_leise),
                        );
                    }
                    for p in &self.vorlieben.zuletzt {
                        if ui.button(p.display().to_string()).clicked() {
                            self.aktionen.push(Aktion::Oeffnen(p.clone()));
                        }
                    }
                });
                let sperre = if self.aktiv.is_some() {
                    crate::retusche::ausgabe_sperre(self)
                } else {
                    Some(t(T::SperreErgebnis))
                };
                k::mit_grund(ui, sperre.is_none(), sperre.unwrap_or(""), |ui| {
                    ui.add(egui::Button::new(t(T::SpeichernUnterPunkte)).shortcut_text(strg_s))
                })
                .clicked()
                .then(|| self.aktionen.push(Aktion::SpeichernUnter(None)));
                ui.separator();
                if ui
                    .add(egui::Button::new(t(T::Beenden)).shortcut_text(strg_q))
                    .clicked()
                {
                    self.aktionen.push(Aktion::Beenden);
                }
            });
            ui.menu_button(t(T::MenueBearbeiten), |ui| crate::retusche::menue(ui, self));
            ui.menu_button(t(T::MenueAnsicht), |ui| self.menue_ansicht(ui));
            ui.menu_button(t(T::MenueStapel), |ui| {
                let sperre = self.render_sperre();
                k::mit_grund(ui, sperre.is_none(), sperre.unwrap_or_default(), |ui| {
                    ui.add(egui::Button::new(t(T::Rendern)).shortcut_text(strg_r))
                })
                .clicked()
                .then(|| self.aktionen.push(Aktion::Rendern));
                k::mit_grund(ui, self.rendert(), t(T::KeinRendernAktiv), |ui| {
                    ui.add(egui::Button::new(t(T::Abbrechen)).shortcut_text("Esc"))
                })
                .clicked()
                .then(|| self.aktionen.push(Aktion::Abbrechen));
                crate::stapel::menue(ui, self);
            });
            ui.menu_button(t(T::MenueHilfe), |ui| {
                if ui
                    .add(egui::Button::new(t(T::Tastenkuerzel)).shortcut_text("F1"))
                    .clicked()
                {
                    self.aktionen.push(Aktion::MitteZeigen(MitteArt::Hilfe));
                }
                if ui.button(t(T::Ueber)).clicked() {
                    self.aktionen.push(Aktion::MitteZeigen(MitteArt::Ueber));
                }
            });
        });
    }

    /// Menü „Ansicht“: Zoom, Vorher/Nachher und Sprache.
    fn menue_ansicht(&mut self, ui: &mut egui::Ui) {
        let s = self.sprache;
        let t = |k: T| k.in_(s);
        if ui
            .add(egui::Button::new(t(T::Einpassen)).shortcut_text("0"))
            .clicked()
        {
            self.aktionen.push(Aktion::Einpassen);
        }
        if ui
            .add(egui::Button::new(t(T::Hundert)).shortcut_text("1"))
            .clicked()
        {
            self.aktionen.push(Aktion::Hundert);
        }
        let (frei, grund) = self.vergleich_frei();
        k::mit_grund(ui, frei, grund, |ui| {
            ui.add(
                egui::Button::selectable(self.ansicht.vergleich, t(T::VorherNachher))
                    .shortcut_text(t(T::TasteLeertaste)),
            )
        })
        .clicked()
        .then(|| self.aktionen.push(Aktion::VergleichUmschalten));
        ui.separator();
        // Jede Sprache heißt in sich selbst. Der Wechsel wirkt sofort: Die Panels zeichnen
        // nach dem Menü, also schon in diesem Bild in der neuen Sprache.
        ui.menu_button(t(T::MenueSprache), |ui| {
            for sprache in Sprache::ALLE {
                if ui
                    .add(egui::Button::selectable(
                        self.sprache == sprache,
                        sprache.eigenname(),
                    ))
                    .clicked()
                {
                    self.sprache_setzen(sprache);
                    ui.close();
                }
            }
        });
    }

    /// Vorher/Nachher braucht ein aktives Ergebnis und ein gewähltes Quellbild.
    #[must_use]
    pub fn vergleich_frei(&self) -> (bool, &'static str) {
        if self.aktiv.and_then(|n| self.ergebnis(n)).is_none() {
            (false, self.t(T::SperreErgebnis))
        } else if self.auswahl.is_none() {
            (false, self.t(T::SperreQuellbild))
        } else {
            (true, "")
        }
    }

    fn meldungszeile(&mut self, ui: &mut egui::Ui) {
        let f = stil::farben(ui.ctx());
        ui.horizontal(|ui| {
            ui.set_min_height(stil::HOEHE_KLEIN);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(self.zustandstext()).color(f.text_leise));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if let Some(m) = self.meldung.clone() {
                        ui.label(
                            RichText::new(m.stufe.symbol())
                                .color(k::stufenfarbe(ui.ctx(), m.stufe)),
                        )
                        .on_hover_text(m.stufe.wort_in(self.sprache));
                        ui.add(egui::Label::new(&m.text).truncate())
                            .on_hover_text(&m.text);
                    }
                });
            });
        });
    }

    fn zustandstext(&self) -> String {
        if let Some(l) = &self.lauf {
            let st = l.stand();
            return format!(
                "{} · {}",
                schritt_wort_in(self.sprache, st.schritt),
                fokus_texte::fmt_prozent_in(self.sprache, f64::from(st.anteil), 0)
            );
        }
        let Some(s) = &self.sitzung else {
            return self.t(T::KeineReihe).into();
        };
        let aktiv = s.quellen.iter().filter(|q| q.aktiv).count();
        let mut t = self.tf(T::AktivVon, &[("aktiv", &aktiv), ("n", &s.quellen.len())]);
        if self.arbeiter.offen() > 0 {
            t.push_str(self.t(T::LaedtZusatz));
        }
        t
    }

    fn mitte_zeigen(&mut self, ui: &mut egui::Ui) {
        if matches!(self.mitte, Mitte::Bild) {
            if self.sitzung.is_some() {
                bild::zeigen(ui, self);
            } else {
                self.startseite(ui);
            }
            return;
        }
        let sperre = crate::retusche::ausgabe_sperre(self);
        let sprache = self.sprache;
        match &mut self.mitte {
            Mitte::Bild => {}
            Mitte::Ordnerwahl(w) => {
                match ordnerwahl::zeigen_in(
                    ui,
                    w,
                    &self.vorlieben.zuletzt,
                    &mut self.arbeiter,
                    sperre,
                    sprache,
                ) {
                    Some(Wahl::Abbrechen) => self.mitte = Mitte::Bild,
                    Some(Wahl::Oeffnen(p)) => self.aktionen.push(Aktion::Oeffnen(p)),
                    Some(Wahl::Speichern { nummer, ziel }) => {
                        self.aktionen.push(Aktion::Exportieren { nummer, ziel });
                    }
                    None => {}
                }
            }
            Mitte::Hilfe => {
                if hilfe(ui, sprache) {
                    self.mitte = Mitte::Bild;
                }
            }
            Mitte::Ueber => {
                if ueber(ui, sprache) {
                    self.mitte = Mitte::Bild;
                }
            }
        }
    }

    fn startseite(&mut self, ui: &mut egui::Ui) {
        let f = stil::farben(ui.ctx());
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 4.0).max(abstand::XL));
            ui.heading(self.t(T::StartTitel));
            ui.add_space(abstand::S);
            ui.label(RichText::new(self.t(T::StartText)).color(f.text_leise));
            ui.add_space(abstand::L);
            if k::knopf_primaer(ui, self.t(T::OrdnerOeffnen))
                .on_hover_text(self.tf(
                    T::OrdnerOeffnenTipp,
                    &[("kuerzel", &kuerzel(ui.ctx(), self.sprache, &STRG_O))],
                ))
                .clicked()
            {
                self.aktionen.push(Aktion::OrdnerwahlZeigen);
            }
            if !self.vorlieben.zuletzt.is_empty() {
                ui.add_space(abstand::XL);
                ui.label(RichText::new(self.t(T::Zuletzt)).font(stil::zahl(stil::SCHRIFT_BETONT)));
                ui.add_space(abstand::XS);
                for p in self.vorlieben.zuletzt.iter().take(5) {
                    if k::knopf_sekundaer(ui, &p.display().to_string()).clicked() {
                        self.aktionen.push(Aktion::Oeffnen(p.clone()));
                    }
                }
            }
        });
    }

    /// Führt eine Aktion aus (auch für Tests).
    pub fn ausfuehren(&mut self, a: Aktion, ctx: &egui::Context) {
        match a {
            Aktion::OrdnerwahlZeigen => self.ordnerwahl_zeigen(),
            Aktion::SpeichernUnter(n) => self.speichern_unter(n),
            Aktion::Oeffnen(p) => self.oeffnen(&p),
            Aktion::Ablegen(p) => self.ablegen(&p),
            Aktion::Exportieren { nummer, ziel } => self.exportieren(nummer, &ziel),
            Aktion::Rendern => self.rendern(),
            Aktion::Abbrechen => {
                // Esc schließt zuerst, was offen ist (Rückfrage, Hilfe, „Über“, Ordnerwahl
                // und „Speichern unter“, dann Ordnerwahl und Ansicht der
                // Stapelverarbeitung); erst wenn nichts mehr offen ist, bricht es das
                // Rendern ab.
                if self.loeschen_frage.is_some() {
                    self.loeschen_frage = None;
                } else if !matches!(self.mitte, Mitte::Bild) {
                    self.mitte = Mitte::Bild;
                } else if self.stapel.ordnerwahl.is_some() {
                    self.stapel.ordnerwahl = None;
                } else if self.stapel.offen {
                    self.stapel.offen = false;
                } else if let Some(l) = &self.lauf {
                    l.abbrechen();
                    self.melden(Stufe::Hinweis, self.t(T::BrecheAb));
                }
            }
            Aktion::QuelleWaehlen(i) => {
                self.auswahl = Some(i);
                // Mit Pinsel wählt der Klick die Quelle; die Fläche bleibt beim Ergebnis.
                if !self.retusche.an {
                    self.anzeige = Anzeige::Quelle(i);
                }
                self.mitte = Mitte::Bild;
            }
            Aktion::QuelleSchritt(d) => {
                let n = self.sitzung.as_ref().map_or(0, |s| s.quellen.len());
                if n > 0 {
                    let alt = self.auswahl.unwrap_or(0);
                    let neu = alt.saturating_add_signed(d).min(n - 1);
                    self.auswahl = Some(neu);
                    self.auswahl_neu = true;
                    if !self.ansicht.vergleich && !self.retusche.an {
                        self.anzeige = Anzeige::Quelle(neu);
                    }
                }
            }
            Aktion::ErgebnisAktiv(n) => {
                self.aktiv = Some(n);
                self.anzeige = Anzeige::Ergebnis(n);
                self.mitte = Mitte::Bild;
            }
            Aktion::EinstellungenUebernehmen(n) => self.einstellungen_uebernehmen(n),
            Aktion::ErgebnisLoeschen(n) => self.ergebnis_loeschen(n),
            Aktion::VergleichUmschalten => {
                let (frei, grund) = self.vergleich_frei();
                if frei || self.ansicht.vergleich {
                    self.ansicht.vergleich = !self.ansicht.vergleich;
                    self.mitte = Mitte::Bild;
                } else if self.sitzung.is_some() {
                    self.melden(Stufe::Hinweis, grund);
                }
            }
            Aktion::Einpassen => {
                self.ansicht.blick = fokus_gestaltung::bild::Blick {
                    lupe: self.ansicht.blick.lupe,
                    ..Default::default()
                }
            }
            Aktion::Hundert => {
                self.ansicht.blick.zoom = 1.0;
                self.ansicht.blick.versatz = egui::Vec2::ZERO;
            }
            Aktion::Geaendert => self.geaendert(),
            Aktion::MitteZeigen(m) => {
                self.mitte = match m {
                    MitteArt::Bild => Mitte::Bild,
                    MitteArt::Hilfe => Mitte::Hilfe,
                    MitteArt::Ueber => Mitte::Ueber,
                };
            }
            Aktion::Beenden => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn ordnerwahl_zeigen(&mut self) {
        let start = self
            .sitzung
            .as_ref()
            .and_then(|s| s.ordner.parent().map(Path::to_owned))
            .or_else(|| self.vorlieben.zuletzt.first().cloned())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        self.mitte = Mitte::Ordnerwahl(Ordnerwahl::oeffnen(start, &mut self.arbeiter));
    }

    fn speichern_unter(&mut self, nummer: Option<u32>) {
        // Frische Pinselstriche zuerst schreiben: Der Namensvorschlag hängt an `retuschiert`.
        // Das Schreiben läuft im Hintergrund; danach kommt diese Aktion erneut.
        if let Some(n) = nummer.or(self.aktiv) {
            // Mit fester Nummer: Bis zur Wiederholung kann ein anderes Ergebnis aktiv sein.
            if !crate::retusche::vor_ausgabe(self, n, Aktion::SpeichernUnter(Some(n))) {
                return;
            }
        }
        let Some(e) = nummer.or(self.aktiv).and_then(|n| self.ergebnis(n)) else {
            self.melden(Stufe::Hinweis, self.t(T::SperreErgebnis));
            return;
        };
        let Some(s) = &self.sitzung else { return };
        let name = dateiname(&s.ordner, e, s.einstellungen.format);
        let w = Ordnerwahl::speichern(s.ordner.clone(), e.nummer, name, &mut self.arbeiter);
        self.mitte = Mitte::Ordnerwahl(w);
    }

    fn exportieren(&mut self, nummer: u32, ziel: &Path) {
        // Vor dem Klonen: Der Export nimmt die Retuscheebene nur, wenn sie geschrieben ist.
        // Das Schreiben läuft im Hintergrund; danach kommt diese Aktion erneut, scheitert
        // es, unterbleibt der Export.
        // Wartet schon eine andere Ausgabe, bleibt der Dialog mit dem gewählten Ziel offen.
        if let Some(grund) = crate::retusche::ausgabe_sperre(self) {
            self.melden(Stufe::Hinweis, grund);
            return;
        }
        let danach = Aktion::Exportieren {
            nummer,
            ziel: ziel.to_owned(),
        };
        if !crate::retusche::vor_ausgabe(self, nummer, danach) {
            self.mitte = Mitte::Bild;
            return;
        }
        let Some(s) = &self.sitzung else { return };
        let Some(e) = self.ergebnis(nummer) else {
            return;
        };
        let (format, ziel) = format_fuer_ziel(ziel, s.einstellungen.format);
        let auftrag = Auftrag::Export {
            ergebnis: Box::new(e.clone()),
            format,
            ziel: ziel.clone(),
        };
        self.arbeiter.einreihen(auftrag);
        self.mitte = Mitte::Bild;
        self.melden(
            Stufe::Hinweis,
            self.tf(T::Speichere, &[("pfad", &ziel.display())]),
        );
    }

    fn einstellungen_uebernehmen(&mut self, n: u32) {
        let Some(e) = self.ergebnis(n).map(|e| e.einstellungen.clone()) else {
            return;
        };
        // Übernommene Regler gelten wie beim Öffnen als verstellt, wenn sie von der
        // Werkseinstellung ihrer Methode abweichen; sonst überschriebe der nächste
        // Methodenwechsel die gerade übernommenen Werte.
        self.regler_verstellt = e.regler != MethodenParameter::werkseinstellung(e.regler.methode);
        if let Some(s) = &mut self.sitzung {
            s.einstellungen = e;
        }
        self.melden(
            Stufe::Hinweis,
            self.tf(T::EinstellungenVonErgebnis, &[("n", &n)]),
        );
        self.geaendert();
    }

    fn ergebnis_loeschen(&mut self, n: u32) {
        self.loeschen_frage = None;
        crate::retusche::vergessen(self, n);
        let sprache = self.sprache;
        if let Some(s) = &mut self.sitzung {
            for e in s.ergebnisse.iter().filter(|e| e.nummer == n) {
                self.texturen.vergessen(&e.vorschau);
                self.texturen.vergessen(&e.bild);
            }
            // Der Kern prüft, dass nur `ergebnisse/<nnn>/` im Arbeitsordner gelöscht wird.
            if let Err(e) = s.ergebnis_loeschen(n) {
                self.melden(Stufe::Halt, fremdtext(sprache, &e.to_string()));
                return;
            }
            let letzte = s.ergebnisse.last().map(|e| e.nummer);
            if self.aktiv == Some(n) {
                self.aktiv = letzte;
                self.ansicht.vergleich &= letzte.is_some();
            }
            if self.anzeige == Anzeige::Ergebnis(n) {
                self.anzeige = Anzeige::Quelle(self.auswahl.unwrap_or(0));
            }
        }
        self.melden(Stufe::Hinweis, self.tf(T::ErgebnisGeloescht, &[("n", &n)]));
        self.geaendert();
    }

    pub(crate) fn geaendert(&mut self) {
        self.geaendert_seit = Some(self.zeit);
    }

    fn rendern(&mut self) {
        if let Some(grund) = self.render_sperre() {
            self.melden(
                Stufe::Hinweis,
                self.tf(T::RendernGesperrt, &[("grund", &grund)]),
            );
            return;
        }
        let Some(s) = &self.sitzung else { return };
        match Lauf::starten(s) {
            Ok(l) => {
                self.lauf = Some(l);
                self.lauf_ordner = Some(s.ordner.clone());
                self.lauf_beginn = self.zeit;
                self.melden(Stufe::Hinweis, self.t(T::RendernGestartet));
            }
            Err(e) => self.melden(
                Stufe::Halt,
                self.tf(
                    T::RendernNichtGestartet,
                    &[("fehler", &self.fremd(&e.to_string()))],
                ),
            ),
        }
    }

    fn entprellt_speichern(&mut self) {
        let Some(t) = self.geaendert_seit else {
            return;
        };
        if self.zeit - t < ENTPRELLEN_S {
            return;
        }
        self.geaendert_seit = None;
        if let Some(s) = &self.sitzung {
            self.arbeiter
                .einreihen(Auftrag::SitzungSpeichern(Box::new(s.clone())));
        }
    }
}

impl App {
    /// Beim Schließen erst den Arbeiter herunterfahren (eingereihte Sitzungsstände und
    /// Exporte laufen noch zu Ende), dann eine noch nicht eingereihte Änderung schreiben.
    /// Die Reihenfolge verhindert, dass ein älterer Stand den letzten überschreibt.
    /// Mehrfacher Aufruf schadet nicht.
    pub fn schliessen(&mut self) {
        crate::retusche::sichern(self);
        // Ein Export, der auf das Schreiben der Retusche wartete, wird jetzt eingereiht;
        // der Arbeiter schreibt ihn beim Beenden zu Ende. Ein wartender Dateidialog
        // entfällt.
        if let Some(Aktion::Exportieren { nummer, ziel }) = crate::retusche::wartende_ausgabe(self)
        {
            self.exportieren(nummer, &ziel);
        }
        self.arbeiter.beenden();
        if self.geaendert_seit.take().is_some() {
            if let Some(s) = &self.sitzung {
                if let Err(e) = (self.arbeiter.dienste().sitzung_speichern)(s) {
                    // Das Fenster ist schon zu; bleibt nur die Fehlerausgabe.
                    eprintln!(
                        "fokusstapel-studio: {}",
                        self.tf(
                            T::SitzungNichtGespeichert,
                            &[("fehler", &self.fremd(&e.to_string()))]
                        )
                    );
                }
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.nebenher(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.zeichnen(ui);
    }

    /// eframe ruft das beim Beenden; ob die App danach noch fallengelassen wird, sichert
    /// eframe nicht zu, darum hier und in `Drop`.
    fn on_exit(&mut self) {
        self.schliessen();
    }
}

impl Drop for App {
    /// Wie [`App::schliessen`]; ein Lauf bricht beim Fallenlassen von selbst ab.
    fn drop(&mut self) {
        self.schliessen();
    }
}

/// Stufe einer Meldung: Symbol und Wort in der Stufenfarbe, wie `k::stufe`, aber mit dem
/// Wort in der Sprache der Oberfläche.
pub fn stufe_zeigen(ui: &mut egui::Ui, stufe: Stufe, sprache: Sprache) -> egui::Response {
    let farbe = k::stufenfarbe(ui.ctx(), stufe);
    ui.label(RichText::new(format!("{} {}", stufe.symbol(), stufe.wort_in(sprache))).color(farbe))
}

/// Name der Methode in der gewählten Sprache, wie in der Oberfläche gezeigt.
#[must_use]
pub fn methode_name_in(sprache: Sprache, m: Methode) -> &'static str {
    match m {
        Methode::Gewichtet => T::MethodeGewichtet,
        Methode::Tiefenkarte => T::MethodeTiefenkarte,
        Methode::Pyramide => T::MethodePyramide,
    }
    .in_(sprache)
}

/// „Pyramide 8/4 · 52 s“ (Deutsch, siehe [`kurzname_in`]).
#[must_use]
pub fn kurzname(e: &Ergebnis) -> String {
    kurzname_in(Sprache::De, e)
}

/// „Pyramide 8/4 · 52 s“ in der gewählten Sprache: Methodenname übersetzt, Zahlen und
/// Dauer in beiden Sprachen gleich.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Dauer in ganzen Sekunden zur Anzeige; negative oder ungültige Werte werden 0"
)]
pub fn kurzname_in(sprache: Sprache, e: &Ergebnis) -> String {
    let r = e.einstellungen.regler;
    let s = if e.dauer_s.is_finite() {
        e.dauer_s.max(0.0).round() as u64
    } else {
        0
    };
    format!(
        "{} {}/{} · {}",
        methode_name_in(sprache, r.methode),
        r.radius,
        r.glaettung,
        dauer_text(s)
    )
}

/// Dauer für Ergebnisse und Fortschritt: „52 s“, „1:24 min“, ab einer Stunde „1:05 h“.
/// Minuten mit Sekunden, weil sich Läufe meist um Sekunden unterscheiden; gerundete
/// Minuten zeigten 83 s und 149 s beide als „2 min“ (Parkinson's law: Dauer klar nennen).
#[must_use]
pub fn dauer_text(sekunden: u64) -> String {
    if (60..3600).contains(&sekunden) {
        format!(
            "{}:{:02}{}min",
            sekunden / 60,
            sekunden % 60,
            fokus_texte::SCHMAL
        )
    } else {
        fokus_texte::fmt_dauer(sekunden)
    }
}

/// Letzter Pfadteil eines Ordners zur Anzeige, sonst der ganze Pfad.
#[must_use]
pub fn ordnername(ordner: &Path) -> String {
    ordner.file_name().map_or_else(
        || ordner.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Wort für den Arbeitsschritt (Deutsch, siehe [`schritt_wort_in`]).
#[must_use]
pub fn schritt_wort(s: Schritt) -> &'static str {
    schritt_wort_in(Sprache::De, s)
}

/// Wort für den Arbeitsschritt in der gewählten Sprache.
#[must_use]
pub fn schritt_wort_in(sprache: Sprache, s: Schritt) -> &'static str {
    match s {
        Schritt::Laden => T::SchrittLaden,
        Schritt::Ausrichten => T::SchrittAusrichten,
        Schritt::Schaerfe => T::SchrittSchaerfe,
        Schritt::Verschmelzen => T::SchrittVerschmelzen,
        Schritt::Schreiben => T::SchrittSchreiben,
    }
    .in_(sprache)
}

/// Dateiendung des Formats.
#[must_use]
pub fn endung(f: Format) -> &'static str {
    match f {
        Format::Tiff16 => "tiff",
        Format::Png16 => "png",
        Format::Jpeg { .. } => "jpg",
    }
}

/// Format und Ziel für „Speichern unter“: Eine bekannte Endung im Dateinamen
/// entscheidet das Format (bei JPEG mit der eingestellten Qualität, sonst
/// [`einstellungen::JPEG_STANDARD`]); ohne oder mit unbekannter Endung gilt `eingestellt`, und
/// dessen Endung wird angehängt. So passen Endung und Inhalt immer zusammen.
#[must_use]
pub fn format_fuer_ziel(ziel: &Path, eingestellt: Format) -> (Format, PathBuf) {
    let endung_klein = ziel
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let format = match endung_klein.as_deref() {
        Some("tif" | "tiff") => Some(Format::Tiff16),
        Some("png") => Some(Format::Png16),
        Some("jpg" | "jpeg") => Some(match eingestellt {
            Format::Jpeg { .. } => eingestellt,
            _ => Format::Jpeg {
                qualitaet: einstellungen::JPEG_STANDARD,
            },
        }),
        _ => None,
    };
    if let Some(f) = format {
        return (f, ziel.to_owned());
    }
    let mut name = ziel.as_os_str().to_owned();
    name.push(".");
    name.push(endung(eingestellt));
    (eingestellt, PathBuf::from(name))
}

/// Vorschlag des Kerns (`<ordnername>_<methode>-<radius>-<glaettung>.<ext>`) mit der
/// Endung der eingestellten Ausgabe.
#[must_use]
pub fn dateiname(ordner: &Path, e: &Ergebnis, format: Format) -> String {
    studio_kern::export::dateiname_fuer(ordner, e, format)
}

/// Tastenkürzel in Klartext; `true`, wenn „Zurück“ gedrückt wurde.
fn hilfe(ui: &mut egui::Ui, sprache: Sprache) -> bool {
    let f = stil::farben(ui.ctx());
    let t = |k: T| k.in_(sprache);
    let mut zurueck = false;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading(t(T::Tastenkuerzel));
            zurueck = k::knopf_sekundaer(ui, t(T::ZurueckZumBild))
                .on_hover_text(t(T::AuchEsc))
                .clicked();
        });
        ui.add_space(abstand::M);
        let gruppen: [(T, &[(&str, T)]); 4] = [
            (
                T::HilfeDateiStapel,
                &[
                    (t(T::TasteStrgO), T::OrdnerOeffnen),
                    (t(T::TasteStrgS), T::HilfeSpeichern),
                    (t(T::TasteStrgR), T::Rendern),
                    ("Esc", T::HilfeEsc),
                    (t(T::TasteStrgQ), T::Beenden),
                ],
            ),
            (
                T::HilfeBild,
                &[
                    ("0", T::Einpassen),
                    ("1", T::Hundert),
                    (t(T::TasteLeertaste), T::VorherNachher),
                    (t(T::TasteMausrad), T::HilfeZoom),
                    (t(T::TasteZiehen), T::HilfeVerschieben),
                ],
            ),
            (
                T::HilfeQuellbilder,
                &[
                    (t(T::TasteBildAuf), T::HilfeVoriges),
                    (t(T::TasteBildAb), T::HilfeNaechstes),
                    (t(T::TasteRechtsklick), T::HilfeRechtsklick),
                ],
            ),
            (
                T::HilfeRetusche,
                &[
                    ("B", T::HilfePinsel),
                    (t(T::TasteKlammern), T::HilfePinselGroesse),
                    (t(T::TasteStrgZ), T::Rueckgaengig),
                    (t(T::TasteStrgUmschaltZ), T::Wiederholen),
                ],
            ),
        ];
        for (titel, zeilen) in gruppen {
            ui.label(RichText::new(t(titel)).font(stil::zahl(stil::SCHRIFT_BETONT)));
            // Die Id hängt am Schlüssel, nicht am Text: gleich in beiden Sprachen.
            egui::Grid::new(titel)
                .num_columns(2)
                .spacing([abstand::XL, abstand::XS])
                .show(ui, |ui| {
                    for (taste, was) in zeilen {
                        ui.label(RichText::new(*taste).font(stil::tabellenzahl(stil::SCHRIFT)));
                        ui.label(RichText::new(t(*was)).color(f.text_leise));
                        ui.end_row();
                    }
                });
            ui.add_space(abstand::L);
        }
    });
    zurueck
}

/// Name, Version, Lizenz; `true`, wenn „Zurück“ gedrückt wurde.
fn ueber(ui: &mut egui::Ui, sprache: Sprache) -> bool {
    let f = stil::farben(ui.ctx());
    let t = |k: T| k.in_(sprache);
    ui.vertical_centered(|ui| {
        ui.add_space(abstand::XXL);
        ui.heading("fokusstapel-studio");
        ui.label(
            RichText::new(T::Version.f(sprache, &[("v", &env!("CARGO_PKG_VERSION"))]))
                .color(f.text_leise),
        );
        ui.add_space(abstand::M);
        ui.label(t(T::UeberText));
        ui.label(RichText::new(t(T::UeberSchrift)).color(f.text_leise));
        ui.add_space(abstand::L);
        k::knopf_sekundaer(ui, t(T::ZurueckZumBild)).clicked()
    })
    .inner
}
