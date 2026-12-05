//! Stapelverarbeitung: Warteschlange mehrerer Reihen mit denselben Einstellungen,
//! automatisches Teilen eines Ordners nach Zeitabstand oder Bildzahl.
//!
//! Ablauf je Reihe (nacheinander, nie parallel): Sitzung öffnen ([`Sitzung::oeffnen`] für
//! einen Ordner, [`Sitzung::aus_dateien`] für eine geteilte Reihe), mit den gemeinsamen
//! [`Einstellungen`] über [`render::Lauf`] rechnen, das Ergebnis in die Sitzung der Reihe
//! eintragen: zuerst das Bild per [`export::speichern`] ins Ziel schreiben, dann die
//! Sitzung frisch von der Platte laden, nur das Ergebnis eintragen und speichern. So
//! überschreibt der Stapel keine Änderung, die das Fenster während des Rechnens an
//! derselben Sitzung gespeichert hat. Die gespeicherten Einstellungen der Sitzung selbst
//! bleiben unverändert; das Ergebnis trägt die Einstellungen, mit denen es gerechnet wurde.
//!
//! Ein Zielordner wird vor dem Rechnen angelegt und auf Schreibrecht geprüft. Scheitert
//! der Export oder das Speichern der Sitzung trotzdem, wird der eben angelegte
//! Ergebnisordner wieder entfernt; die Sitzung bekommt dann kein Ergebnis, und ein neuer
//! Start erzeugt keine Dublette.
//!
//! Scheitert eine Reihe, geht es mit der nächsten weiter. Ein Abbruch beendet den
//! laufenden Lauf (der seinen Ergebnisordner selbst wegräumt) und lässt die übrigen Reihen
//! auf „wartet“ stehen; ein neuer Start nimmt alle Reihen, die noch nicht fertig sind.
//! Quellbilder werden nur gelesen. Ein vorhandenes Zielbild wird nie überschrieben: Ist
//! der Name belegt, bekommt das neue Bild einen Zähler (`…-2.tiff`).
use crate::{
    export,
    render::{self, Schritt},
    sitzung::{self, Einstellungen, Ergebnis, Format, Quellbild, Sitzung},
    KernFehler,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::Duration,
};

/// Abstand zwischen zwei Abfragen des laufenden Renderlaufs.
const TAKT: Duration = Duration::from_millis(20);

/// Wie ein Ordner oder eine Dateiliste in Reihen geteilt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Teilung {
    /// Alles eine Reihe.
    #[default]
    Keine,
    /// Neue Reihe, sobald zwei aufeinanderfolgende Aufnahmen mehr als `sekunden`
    /// auseinanderliegen.
    Zeit { sekunden: u64 },
    /// Feste Bildzahl je Reihe. Ein Rest von genau einem Bild kommt zur vorigen Reihe
    /// (die dann `n + 1` Bilder hat), denn ein einzelnes Bild lässt sich nicht stapeln.
    /// `n < 2` teilt nicht.
    Anzahl { n: usize },
}

/// Ergebnis von [`aufteilen`]: Reihen zu mindestens zwei Bildern und die einzelnen
/// Aufnahmen, die keiner Reihe angehören.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Aufteilung {
    pub reihen: Vec<Vec<PathBuf>>,
    /// Beim Teilen nach Zeit allein stehende Aufnahmen (etwa ein Testbild zwischen zwei
    /// Serien). Sie werden nicht gestapelt, sondern dem Benutzer als übersprungen gemeldet.
    pub einzeln: Vec<PathBuf>,
}

/// Teilt Quellbilder in Reihen; Kurzform von [`aufteilen`] ohne die einzelnen Aufnahmen.
#[must_use]
pub fn teilen(dateien: &[Quellbild], teilung: Teilung) -> Vec<Vec<PathBuf>> {
    aufteilen(dateien, teilung).reihen
}

/// Teilt Quellbilder in Reihen. Reihenfolge der Eingabe bleibt erhalten.
///
/// Zusage: Eine durch Teilen entstandene Reihe hat mindestens zwei Bilder. Nur wenn gar
/// nicht geteilt wird, kann die eine Reihe kürzer sein (dann ist die Eingabe so kurz).
///
/// - Abgehakte Bilder (`aktiv == false`) fallen weg; eine leere Liste ergibt keine Reihe.
/// - [`Teilung::Zeit`]: verglichen werden aufeinanderfolgende Bilder. Fehlt
///   [`Quellbild::zeit`], gilt die Aufnahmezeit der Datei ([`sitzung::aufnahmezeit`]: EXIF,
///   sonst Änderungszeit). Bleibt danach auch nur ein Bild ohne Zeit, wird nicht geteilt
///   (eine Reihe), denn ohne Zeit ist keine Grenze begründbar. Gleiche Zeiten bleiben
///   zusammen; Zeitsprünge rückwärts teilen nicht. Eine allein stehende Aufnahme kommt
///   nach [`Aufteilung::einzeln`]. Hat keine Gruppe zwei Bilder, wird nicht geteilt.
/// - [`Teilung::Anzahl`]: Stücke zu `n` Bildern, ein Rest von einem Bild geht an das
///   vorige Stück; `n < 2` teilt nicht.
#[must_use]
pub fn aufteilen(dateien: &[Quellbild], teilung: Teilung) -> Aufteilung {
    let aktiv: Vec<&Quellbild> = dateien.iter().filter(|q| q.aktiv).collect();
    if aktiv.is_empty() {
        return Aufteilung::default();
    }
    let alle = || Aufteilung {
        reihen: vec![aktiv.iter().map(|q| q.pfad.clone()).collect::<Vec<_>>()],
        einzeln: Vec::new(),
    };
    match teilung {
        Teilung::Keine => alle(),
        Teilung::Anzahl { n } if n < 2 => alle(),
        Teilung::Anzahl { n } => {
            let mut reihen: Vec<Vec<PathBuf>> = aktiv
                .chunks(n)
                .map(|c| c.iter().map(|q| q.pfad.clone()).collect())
                .collect();
            if reihen.len() > 1 && reihen.last().is_some_and(|r| r.len() < 2) {
                if let Some(rest) = reihen.pop() {
                    if let Some(vorige) = reihen.last_mut() {
                        vorige.extend(rest);
                    }
                }
            }
            Aufteilung {
                reihen,
                einzeln: Vec::new(),
            }
        }
        Teilung::Zeit { sekunden } => {
            let zeiten: Option<Vec<i64>> = aktiv
                .iter()
                .map(|q| q.zeit.or_else(|| sitzung::aufnahmezeit(&q.pfad)))
                .collect();
            let Some(zeiten) = zeiten else {
                return alle();
            };
            let schwelle = i64::try_from(sekunden).unwrap_or(i64::MAX);
            let mut gruppen: Vec<Vec<PathBuf>> = Vec::new();
            let mut vorige: Option<i64> = None;
            for (q, z) in aktiv.iter().zip(zeiten) {
                let neu = vorige.is_none_or(|v| z.saturating_sub(v) > schwelle);
                if neu {
                    gruppen.push(Vec::new());
                }
                if let Some(r) = gruppen.last_mut() {
                    r.push(q.pfad.clone());
                }
                vorige = Some(z);
            }
            let (reihen, einzeln): (Vec<_>, Vec<_>) =
                gruppen.into_iter().partition(|g| g.len() >= 2);
            if reihen.is_empty() {
                return alle();
            }
            Aufteilung {
                reihen,
                einzeln: einzeln.into_iter().flatten().collect(),
            }
        }
    }
}

/// Woher die Bilder einer Reihe kommen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quelle {
    /// Ganzer Ordner (seine Sitzung mit ihren Haken).
    Ordner(PathBuf),
    /// Feste Dateiliste, etwa ein Teil eines geteilten Ordners.
    Dateien(Vec<PathBuf>),
}

/// Wohin die fertigen Bilder geschrieben werden.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Ziel {
    /// In den Arbeitsordner der Reihe (`<quellordner>/.fokusstapel-studio/` bzw. der
    /// Rückfallordner), also neben die Quelle, ohne den Quellordner selbst zu berühren.
    #[default]
    Arbeitsordner,
    /// In diesen Ordner (wird bei Bedarf angelegt).
    Ordner(PathBuf),
}

/// Zustand einer Reihe.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Wartet,
    /// Rechnet gerade; `anteil` 0..1 dieser Reihe.
    Laeuft {
        schritt: Schritt,
        anteil: f32,
    },
    /// Fertig und gespeichert.
    Fertig {
        /// Das geschriebene Bild.
        datei: PathBuf,
        /// Nummer des Ergebnisses in der Sitzung der Reihe.
        nummer: u32,
        dauer_s: f64,
        /// Arbeitsordner der Sitzung, in die das Ergebnis eingetragen wurde. Daran erkennt
        /// das Fenster, ob es dieselbe Sitzung offen hat (der Quellordner allein reicht
        /// nicht: eine Teilreihe desselben Ordners hat einen eigenen Arbeitsordner).
        arbeitsordner: PathBuf,
        /// Das eingetragene Ergebnis, damit das Fenster es in seine offene Sitzung
        /// übernehmen kann, statt es beim nächsten Speichern zu überschreiben.
        ergebnis: Box<Ergebnis>,
    },
    /// Gescheitert; Text für Mensch und Kommandozeile.
    Fehler(String),
    /// Vom Benutzer abgebrochen.
    Abgebrochen,
}

impl Status {
    /// Fertig, gescheitert oder abgebrochen.
    #[must_use]
    pub fn beendet(&self) -> bool {
        matches!(
            self,
            Self::Fertig { .. } | Self::Fehler(_) | Self::Abgebrochen
        )
    }

    /// Anteil dieser Reihe am Fortschritt 0..1 (beendet zählt voll).
    #[must_use]
    pub fn anteil(&self) -> f32 {
        match self {
            Self::Wartet => 0.0,
            Self::Laeuft { anteil, .. } => anteil.clamp(0.0, 1.0),
            _ => 1.0,
        }
    }
}

/// Eine Zeile der Warteschlange.
#[derive(Debug, Clone, PartialEq)]
pub struct Reihe {
    /// Anzeigename, zugleich Stamm des Dateinamens (Ordnername, bei geteilten Reihen mit
    /// laufender Nummer `-01`, `-02` …).
    pub name: String,
    pub quelle: Quelle,
    pub status: Status,
}

/// Warteschlange: Reihen, gemeinsame Einstellungen, Ziel und Ausgabeformat.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Warteschlange {
    pub reihen: Vec<Reihe>,
    pub einstellungen: Einstellungen,
    pub ziel: Ziel,
    pub format: Format,
    /// Beim Teilen nach Zeit übersprungene Einzelaufnahmen (siehe [`Aufteilung::einzeln`]),
    /// in der Reihenfolge des Hinzufügens.
    pub uebersprungen: Vec<PathBuf>,
}

impl Warteschlange {
    /// Leere Warteschlange mit diesen Einstellungen; Format aus den Einstellungen.
    #[must_use]
    pub fn neu(einstellungen: Einstellungen) -> Self {
        Self {
            format: einstellungen.format,
            einstellungen,
            reihen: Vec::new(),
            ziel: Ziel::Arbeitsordner,
            uebersprungen: Vec::new(),
        }
    }

    /// Hängt einen Ordner an, bei [`Teilung::Keine`] als eine Reihe, sonst geteilt nach
    /// [`teilen`]. Liefert die Zahl neuer Reihen.
    ///
    /// Lässt sich der Ordner zum Teilen nicht öffnen oder ergibt das Teilen genau die
    /// aktiven Bilder des Ordners als eine Reihe, kommt er ungeteilt in die Schlange; ein
    /// Fehler zeigt sich dann beim Abarbeiten als Fehler dieser Reihe, ohne die anderen
    /// aufzuhalten. Fällt beim Teilen eine Einzelaufnahme heraus, wird auch eine einzige
    /// verbleibende Reihe als Dateiliste angehängt, damit die Aufnahme draußen bleibt.
    /// Herausgefallene Aufnahmen landen in [`Warteschlange::uebersprungen`].
    pub fn ordner_hinzufuegen(&mut self, ordner: &Path, teilung: Teilung) -> usize {
        let name = ordnername(ordner);
        if teilung != Teilung::Keine {
            if let Ok(s) = Sitzung::oeffnen(ordner) {
                let a = aufteilen(&s.quellen, teilung);
                if a.reihen.len() > 1 || !a.einzeln.is_empty() {
                    self.uebersprungen.extend(a.einzeln);
                    return self.teile_anhaengen(&name, a.reihen);
                }
            }
        }
        self.reihen.push(Reihe {
            name,
            quelle: Quelle::Ordner(ordner.to_path_buf()),
            status: Status::Wartet,
        });
        1
    }

    /// Hängt eine Dateiliste an, geteilt nach [`teilen`] (Zeiten aus den Dateien).
    /// Name nach dem Ordner des ersten Bildes. Liefert die Zahl neuer Reihen.
    pub fn dateien_hinzufuegen(&mut self, dateien: &[PathBuf], teilung: Teilung) -> usize {
        let Some(erstes) = dateien.first() else {
            return 0;
        };
        let name = erstes.parent().map_or_else(|| "reihe".into(), ordnername);
        let quellen: Vec<Quellbild> = dateien
            .iter()
            .map(|p| Quellbild {
                pfad: p.clone(),
                aktiv: true,
                schaerfe: None,
                zeit: if matches!(teilung, Teilung::Zeit { .. }) {
                    sitzung::aufnahmezeit(p)
                } else {
                    None
                },
            })
            .collect();
        let a = aufteilen(&quellen, teilung);
        self.uebersprungen.extend(a.einzeln);
        self.teile_anhaengen(&name, a.reihen)
    }

    /// Hängt die Teile an; bei mehreren mit laufender Nummer im Namen.
    fn teile_anhaengen(&mut self, name: &str, teile: Vec<Vec<PathBuf>>) -> usize {
        let n = teile.len();
        if n == 1 {
            self.reihen.push(Reihe {
                name: name.to_owned(),
                quelle: Quelle::Dateien(teile.into_iter().flatten().collect()),
                status: Status::Wartet,
            });
            return 1;
        }
        let stellen = n.to_string().len().max(2);
        for (i, teil) in teile.into_iter().enumerate() {
            self.reihen.push(Reihe {
                name: format!("{name}-{:0stellen$}", i + 1),
                quelle: Quelle::Dateien(teil),
                status: Status::Wartet,
            });
        }
        n
    }

    /// Indizes der Reihen, die ein Start abarbeitet (alle nicht fertigen).
    #[must_use]
    pub fn offene(&self) -> Vec<usize> {
        self.reihen
            .iter()
            .enumerate()
            .filter(|(_, r)| !matches!(r.status, Status::Fertig { .. }))
            .map(|(i, _)| i)
            .collect()
    }

    /// Gesamtfortschritt 0..1 über die Reihen `auswahl` (leer: 1).
    #[must_use]
    pub fn gesamt(&self, auswahl: &[usize]) -> f32 {
        if auswahl.is_empty() {
            return 1.0;
        }
        let summe: f32 = auswahl
            .iter()
            .filter_map(|&i| self.reihen.get(i))
            .map(|r| r.status.anteil())
            .sum();
        // Reihenzahlen sind klein; f32 reicht für die Anzeige.
        #[expect(clippy::cast_precision_loss, reason = "Reihenzahl weit unter 2^24")]
        let n = auswahl.len() as f32;
        (summe / n).clamp(0.0, 1.0)
    }

    /// Arbeitet alle offenen Reihen ([`Warteschlange::offene`]) nacheinander ab, blockiert
    /// bis zum Ende und trägt die Status in `self.reihen` ein. `melden(index, status)`
    /// wird bei jeder Änderung aufgerufen (auch für Zwischenstände beim Rechnen).
    ///
    /// Gesetztes `abbruch` beendet den laufenden Lauf; die Reihe wird „abgebrochen“, die
    /// übrigen bleiben „wartet“.
    pub fn abarbeiten(&mut self, abbruch: &AtomicBool, mut melden: impl FnMut(usize, &Status)) {
        for i in self.offene() {
            if abbruch.load(Ordering::Relaxed) {
                break;
            }
            let reihe = self.reihen[i].clone();
            let start = Status::Laeuft {
                schritt: Schritt::Laden,
                anteil: 0.0,
            };
            melden(i, &start);
            self.reihen[i].status = start;
            let ende = reihe_rechnen(
                &reihe,
                &self.einstellungen,
                self.format,
                &self.ziel,
                abbruch,
                &mut |s: Status| melden(i, &s),
            );
            let status = match ende {
                Ok(s) => s,
                Err(KernFehler::Abgebrochen) => Status::Abgebrochen,
                Err(e) => Status::Fehler(e.to_string()),
            };
            let abgebrochen = status == Status::Abgebrochen;
            melden(i, &status);
            self.reihen[i].status = status;
            if abgebrochen {
                break;
            }
        }
    }
}

/// Ordnername für Anzeige und Dateinamen.
fn ordnername(ordner: &Path) -> String {
    ordner
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "reihe".into())
}

/// Öffnet die Sitzung einer Reihe.
fn sitzung_der_reihe(quelle: &Quelle) -> Result<Sitzung, KernFehler> {
    match quelle {
        Quelle::Ordner(o) => Sitzung::oeffnen(o),
        Quelle::Dateien(d) => Sitzung::aus_dateien(d),
    }
}

/// Legt den Zielordner an und prüft, ob sich darin schreiben lässt (`create_dir_all`
/// allein meldet für einen vorhandenen, schreibgeschützten Ordner kein Problem).
fn zielordner_pruefen(ordner: &Path) -> Result<(), KernFehler> {
    static ZAEHLER: AtomicU32 = AtomicU32::new(0);
    let fehler = |e: std::io::Error| {
        KernFehler::Eingabe(format!(
            "Zielordner {} nicht beschreibbar: {e}",
            ordner.display()
        ))
    };
    std::fs::create_dir_all(ordner).map_err(fehler)?;
    let probe = ordner.join(format!(
        ".fokusstapel-schreibprobe-{}-{}",
        std::process::id(),
        ZAEHLER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(fehler)?;
    // Die Probe ist eben selbst angelegt; bleibt sie liegen, stört sie nicht.
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// Rechnet eine Reihe Ende zu Ende.
fn reihe_rechnen(
    reihe: &Reihe,
    einstellungen: &Einstellungen,
    format: Format,
    ziel: &Ziel,
    abbruch: &AtomicBool,
    zwischen: &mut impl FnMut(Status),
) -> Result<Status, KernFehler> {
    let sitzung = sitzung_der_reihe(&reihe.quelle)?;
    let aktiv = sitzung.aktive().len();
    if aktiv < 2 {
        let zahl = if aktiv == 0 { "kein" } else { "nur ein" };
        return Err(KernFehler::Eingabe(format!(
            "Die Reihe hat {zahl} aktives Bild; zum Stapeln sind mindestens zwei nötig"
        )));
    }
    let ordner = match ziel {
        Ziel::Arbeitsordner => sitzung.arbeitsordner.clone(),
        Ziel::Ordner(o) => {
            zielordner_pruefen(o)?;
            o.clone()
        }
    };
    let mut rechnen = sitzung.clone();
    rechnen.einstellungen = einstellungen.clone();
    rechnen.einstellungen.format = format;
    let mut lauf = render::Lauf::starten(&rechnen)?;
    let mut letzter = -1.0_f32;
    let e = loop {
        if abbruch.load(Ordering::Relaxed) {
            lauf.abbrechen();
        }
        if let Some(r) = lauf.ergebnis() {
            break r?;
        }
        let st = lauf.stand();
        if st.anteil - letzter >= 0.01 {
            letzter = st.anteil;
            zwischen(Status::Laeuft {
                schritt: st.schritt,
                anteil: st.anteil,
            });
        }
        std::thread::sleep(TAKT);
    };
    // Ab hier gehört der Ergebnisordner niemandem außer dieser Reihe; scheitert ein
    // weiterer Schritt, kommt er wieder weg, damit kein verwaister Ordner und beim
    // nächsten Start keine Dublette entsteht. Quellbilder liegen nie darin.
    let wegraeumen = |fehler: KernFehler| {
        let _ = std::fs::remove_dir_all(&e.ordner);
        fehler
    };
    let name = export::dateiname_fuer(Path::new(&reihe.name), &e, format);
    let datei = export::speichern(&e, format, &freier_pfad(&ordner, &name)).map_err(wegraeumen)?;
    // Frisch laden: Das Fenster kann dieselbe Sitzung während des Rechnens geändert und
    // gespeichert haben. Nur das Ergebnis kommt dazu; scheitert das Neuladen (Ordner eben
    // verschwunden), gilt der Stand vom Beginn der Reihe.
    let mut sitzung = sitzung_der_reihe(&reihe.quelle).unwrap_or(sitzung);
    sitzung.ergebnisse.retain(|alt| alt.nummer != e.nummer);
    sitzung.ergebnisse.push(e.clone());
    sitzung.speichern().map_err(|f| {
        wegraeumen(KernFehler::Eingabe(format!(
            "Bild geschrieben nach {}, aber Sitzung nicht gespeichert: {f}",
            datei.display()
        )))
    })?;
    Ok(Status::Fertig {
        datei,
        nummer: e.nummer,
        dauer_s: e.dauer_s,
        arbeitsordner: sitzung.arbeitsordner,
        ergebnis: Box::new(e),
    })
}

/// `ordner/name`, bei belegtem Namen `stamm-2.ext`, `stamm-3.ext` … (erste freie Stelle).
#[must_use]
pub fn freier_pfad(ordner: &Path, name: &str) -> PathBuf {
    let erst = ordner.join(name);
    if erst.symlink_metadata().is_err() {
        return erst;
    }
    let (stamm, endung) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut k: u32 = 2;
    loop {
        let p = ordner.join(format!("{stamm}-{k}{endung}"));
        if p.symlink_metadata().is_err() || k == u32::MAX {
            return p;
        }
        k += 1;
    }
}

/// Abarbeitung im Hintergrund für die Oberfläche: eigener Thread, Stand abfragbar,
/// abbrechbar. Fallenlassen bricht ab und blockiert nicht.
pub struct Abarbeitung {
    abbruch: Arc<AtomicBool>,
    stand: Arc<Mutex<Warteschlange>>,
    auswahl: Vec<usize>,
    faden: Option<JoinHandle<()>>,
}

impl Abarbeitung {
    /// Startet die offenen Reihen einer Kopie der Warteschlange.
    ///
    /// # Errors
    /// Keine offene Reihe oder der Thread lässt sich nicht starten.
    pub fn starten(w: &Warteschlange) -> Result<Self, KernFehler> {
        let auswahl = w.offene();
        if auswahl.is_empty() {
            return Err(KernFehler::Eingabe(
                "Keine offene Reihe in der Warteschlange".into(),
            ));
        }
        let abbruch = Arc::new(AtomicBool::new(false));
        let mut start = w.clone();
        for &i in &auswahl {
            start.reihen[i].status = Status::Wartet;
        }
        let stand = Arc::new(Mutex::new(start.clone()));
        let (a, s) = (Arc::clone(&abbruch), Arc::clone(&stand));
        let faden = std::thread::Builder::new()
            .name("stapelverarbeitung".into())
            .spawn(move || {
                let mut arbeit = start;
                arbeit.abarbeiten(&a, |i, st| {
                    if let Ok(mut w) = s.lock() {
                        if let Some(r) = w.reihen.get_mut(i) {
                            r.status = st.clone();
                        }
                    }
                });
            })?;
        Ok(Self {
            abbruch,
            stand,
            auswahl,
            faden: Some(faden),
        })
    }

    /// Momentaufnahme: Status aller Reihen der Warteschlange beim Start.
    #[must_use]
    pub fn status(&self) -> Vec<Status> {
        self.stand
            .lock()
            .map(|w| w.reihen.iter().map(|r| r.status.clone()).collect())
            .unwrap_or_default()
    }

    /// Gesamtfortschritt 0..1 über die bei diesem Start offenen Reihen.
    #[must_use]
    pub fn gesamt(&self) -> f32 {
        self.stand.lock().map_or(0.0, |w| w.gesamt(&self.auswahl))
    }

    /// Indizes der Reihen, die dieser Start bearbeitet.
    #[must_use]
    pub fn auswahl(&self) -> &[usize] {
        &self.auswahl
    }

    /// Bittet um Abbruch der ganzen Schlange.
    pub fn abbrechen(&self) {
        self.abbruch.store(true, Ordering::Relaxed);
    }

    /// Abbruch angefordert.
    #[must_use]
    pub fn bricht_ab(&self) -> bool {
        self.abbruch.load(Ordering::Relaxed)
    }

    /// Thread beendet (alle Reihen abgearbeitet oder abgebrochen).
    #[must_use]
    pub fn fertig(&self) -> bool {
        self.faden.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Wartet blockierend auf das Ende und liefert die Status aller Reihen.
    #[must_use]
    pub fn warten(mut self) -> Vec<Status> {
        if let Some(f) = self.faden.take() {
            // Ein abgestürzter Thread hinterlässt den letzten gemeldeten Stand; den gibt
            // `status` zurück, laufende Reihen erscheinen dann als „läuft“.
            let _ = f.join();
        }
        self.status()
    }
}

impl Drop for Abarbeitung {
    fn drop(&mut self) {
        self.abbrechen();
        if let Some(f) = self.faden.take() {
            if f.is_finished() {
                // Ergebnis interessiert nach dem Fallenlassen nicht mehr.
                let _ = f.join();
            }
        }
    }
}
