//! Sitzung: ein Quellordner mit Quellbildern, Einstellungen und Ausgabeliste.
//!
//! Vertrag für die Oberfläche. Felder und Signaturen nur erweitern, nicht umbenennen.
use crate::{KernFehler, MethodenParameter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering as Reihenfolge,
    collections::HashMap,
    ffi::OsString,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Ein Quellbild der Reihe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quellbild {
    pub pfad: PathBuf,
    /// Haken in der Quellbildliste; nur aktive Bilder werden gerendert.
    pub aktiv: bool,
    /// Anteil scharfer Fläche 0..1, `None` solange nicht gemessen (siehe [`crate::vorschau`]).
    pub schaerfe: Option<f32>,
    /// Aufnahmezeit aus EXIF oder Dateizeit, Sekunden seit 1970; für Sortierung und Teilen.
    pub zeit: Option<i64>,
}

/// Ausgabeformat beim Speichern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Tiff16,
    Png16,
    Jpeg {
        /// 1 bis 100.
        qualitaet: u8,
    },
}

/// Einstellungen rechts im Fenster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Einstellungen {
    pub regler: MethodenParameter,
    /// Ausrichten (Verschiebung, Drehung, Maßstab) vor dem Stapeln.
    pub ausrichten: bool,
    /// Korrektur der Ausgabehelligkeit in Blenden (EV), 0 = automatische Grundbelichtung.
    ///
    /// Die Engine rechnet linear. Wie hell das Ergebnis wird, hängt deshalb von der Art
    /// der Quellbilder ab; [`crate::render::grundbelichtung_ev`] wählt eine
    /// Grundbelichtung, und dieser Wert wird darauf addiert (Summe −20 bis +20 EV):
    /// - **Anzeigebezogene Quellen** (JPEG, PNG, TIFF): Die Engine nimmt die sRGB-Kennlinie
    ///   beim Lesen heraus und setzt sie beim Schreiben wieder auf, Grundbelichtung 0 EV.
    ///   Gemessen (Test `belichtung_jpeg_bleibt_so_hell_wie_die_quellen` in
    ///   `tests/kern_render.rs`): mittlere sRGB-Helligkeit des Ergebnisses weicht von der
    ///   der Quellen um weniger als 2 % ab; nur Lichter über linear 0,8 (sRGB ≈ 0,91)
    ///   werden vom weichen Knie der Engine leicht abgesenkt.
    /// - **RAW**: Die Entwicklung liefert lineare Sensorwerte ohne Kamerakurve. Die
    ///   Grundbelichtung ist der Engine-Standard `fokus_stapler::Ausgabe::default()`
    ///   (+2 EV), damit das Ergebnis ungefähr so hell wird wie die eingebettete
    ///   Kameravorschau. Gemessen an einer echten Reihe (61 Canon-CR3, Beispiel
    ///   `examples/echtdaten.rs`): Ergebnisvorschau +0,02 EV (Methode Pyramide) bzw. +0,03 EV
    ///   (Methode Tiefenkarte) gegenüber der Kameravorschau des mittleren Bildes, mittlere lineare
    ///   Helligkeit. Näherung: Das Ergebnis ist durch das Ausrichten leicht beschnitten.
    /// - **Gemischte Reihen**: Sobald ein RAW dabei ist, gilt die RAW-Grundbelichtung.
    pub belichtung_ev: f32,
    pub format: Format,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Self {
            regler: MethodenParameter::default(),
            ausrichten: true,
            belichtung_ev: 0.0,
            format: Format::Tiff16,
        }
    }
}

/// Eine Zeile der Ausgabeliste.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ergebnis {
    /// Laufende Nummer in dieser Sitzung, ab 1.
    pub nummer: u32,
    pub einstellungen: Einstellungen,
    /// Die beim Rendern aktiven Quellbilder, in Reihenfolge.
    pub quellen: Vec<PathBuf>,
    /// Ergebnisordner `ergebnisse/<nnn>/`.
    pub ordner: PathBuf,
    /// Das gerechnete Bild (16 Bit, lineares Arbeitsformat der Engine oder sRGB16).
    pub bild: PathBuf,
    /// Vorschau, lange Kante 1024 px.
    pub vorschau: PathBuf,
    pub tiefenkarte: Option<PathBuf>,
    pub dauer_s: f64,
    /// Sekunden seit 1970.
    pub erstellt: i64,
    /// Stern in der Ausgabeliste.
    pub favorit: bool,
    /// Wurde retuschiert (Retuscheebene liegt im Ergebnisordner).
    pub retuschiert: bool,
    /// Hinweise der Engine aus dem Lauf (`Fortschritt::hinweis`), ohne Dopplungen, in
    /// der Reihenfolge des ersten Auftretens. Ältere Sitzungen ohne das Feld laden leer.
    #[serde(default)]
    pub hinweise: Vec<String>,
}

/// Die geöffnete Sitzung.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sitzung {
    /// Quellordner (bei Dateilisten der Ordner des ersten Bildes).
    pub ordner: PathBuf,
    /// Hier liegen `sitzung.json` und `ergebnisse/`.
    pub arbeitsordner: PathBuf,
    pub quellen: Vec<Quellbild>,
    pub einstellungen: Einstellungen,
    pub ergebnisse: Vec<Ergebnis>,
}

impl Sitzung {
    /// Öffnet einen Ordner: liest unterstützte Bilder, sortiert nach Dateiname,
    /// lädt eine vorhandene `sitzung.json` und gleicht sie mit dem Ordner ab.
    ///
    /// Sortierung „natürlich“ (`bild-2` vor `bild-10`). Verschwundene Dateien fallen aus der
    /// Liste, neue kommen aktiv hinzu; Haken, Einstellungen und Ergebnisse bleiben erhalten.
    /// Der Arbeitsordner ist `<ordner>/.fokusstapel-studio/`, bei schreibgeschütztem Ordner
    /// `$XDG_DATA_HOME/fokusstapel-studio/sitzungen/<hash>/`. Liegt schon eine Sitzung in
    /// einem der beiden, gilt die jüngere, und sie bleibt dort, solange der Ordner
    /// schreibbar ist; Ergebnispfade zeigen weiter dorthin, wo die Ergebnisse liegen.
    /// Quellbilder werden nur gelesen.
    ///
    /// # Errors
    /// Ordner fehlt, ist leer oder nicht lesbar.
    pub fn oeffnen(ordner: &Path) -> Result<Self, KernFehler> {
        let meta = fs::metadata(ordner).map_err(|e| {
            KernFehler::Eingabe(format!("Ordner {} nicht lesbar: {e}", ordner.display()))
        })?;
        if !meta.is_dir() {
            return Err(KernFehler::Eingabe(format!(
                "{} ist kein Ordner",
                ordner.display()
            )));
        }
        let ordner = ordner.canonicalize()?;
        let mut dateien = bilder_im_ordner(&ordner)?;
        if dateien.is_empty() {
            return Err(KernFehler::Eingabe(format!(
                "In {} liegen keine unterstützten Bilder (JPEG, TIFF, PNG, RAW)",
                ordner.display()
            )));
        }
        sortieren(&mut dateien);
        Self::aufbauen(ordner, dateien, None)
    }

    /// Öffnet eine freie Dateiliste (Drag-and-drop mehrerer Dateien).
    ///
    /// Nicht unterstützte Dateien werden übergangen. Ein einzelner Ordner wird wie
    /// [`Sitzung::oeffnen`] behandelt. Sitzungsordner ist der des ersten Bildes.
    ///
    /// Umfasst die Auswahl genau alle Bilder dieses Ordners, ist es die Sitzung des Ordners
    /// (wie [`Sitzung::oeffnen`]). Jede andere Auswahl (Teilmenge, mehrere Ordner) bekommt
    /// einen eigenen Arbeitsordner `<arbeitsordner des Ordners>/auswahl-<hash>/`, damit ihr
    /// Speichern Haken, Schärfewerte und Ergebnisse der Ordnersitzung nicht überschreibt.
    /// Dieselbe Auswahl findet ihre Sitzung beim nächsten Mal wieder.
    ///
    /// # Errors
    /// Liste leer oder Dateien nicht unterstützt.
    pub fn aus_dateien(dateien: &[PathBuf]) -> Result<Self, KernFehler> {
        if let [einzeln] = dateien {
            if einzeln.is_dir() {
                return Self::oeffnen(einzeln);
            }
        }
        let mut liste = Vec::new();
        for pfad in dateien {
            if unterstuetzt(pfad) && pfad.is_file() {
                let pfad = pfad.canonicalize()?;
                if !liste.contains(&pfad) {
                    liste.push(pfad);
                }
            }
        }
        if liste.is_empty() {
            return Err(KernFehler::Eingabe(if dateien.is_empty() {
                "Keine Dateien übergeben".into()
            } else {
                "Keine unterstützten Bilder in der Auswahl (JPEG, TIFF, PNG, RAW)".into()
            }));
        }
        sortieren(&mut liste);
        let ordner = liste[0]
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| KernFehler::Eingabe("Bild ohne Elternordner".into()))?;
        let mut alle = bilder_im_ordner(&ordner)?;
        sortieren(&mut alle);
        if alle == liste {
            return Self::aufbauen(ordner, liste, None);
        }
        let mut h = Sha256::new();
        for p in &liste {
            h.update(p.as_os_str().as_encoded_bytes());
            h.update(b"\0");
        }
        let unterordner = format!("auswahl-{}", hex_kurz(&h.finalize()));
        Self::aufbauen(ordner, liste, Some(&unterordner))
    }

    /// Schreibt `sitzung.json` atomar.
    ///
    /// Erst in eine temporäre Datei im Arbeitsordner, dann per `rename` an ihren Platz.
    ///
    /// Gleitkommawerte müssen endlich sein: JSON kennt kein NaN/∞, `serde_json` schriebe
    /// `null`, und die Datei ließe sich danach nicht mehr laden.
    ///
    /// # Errors
    /// Arbeitsordner nicht schreibbar oder ein Wert nicht endlich (dann bleibt die
    /// vorhandene `sitzung.json` unverändert).
    pub fn speichern(&self) -> Result<(), KernFehler> {
        self.endlich_pruefen()?;
        fs::create_dir_all(&self.arbeitsordner)?;
        let ziel = self.arbeitsordner.join(SITZUNGSDATEI);
        let temp = self.arbeitsordner.join(format!(
            ".{SITZUNGSDATEI}.{}-{}.tmp",
            std::process::id(),
            ZAEHLER.fetch_add(1, Ordering::Relaxed)
        ));
        let ergebnis = (|| -> Result<(), KernFehler> {
            let mut datei = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            // Ergebnisse, die ein anderer Prozess (Kommandozeile `stapeln`) inzwischen
            // eingetragen hat, nicht überschreiben.
            let fremde = self.fremde_ergebnisse();
            let text = if fremde.is_empty() {
                serde_json::to_vec_pretty(self)
            } else {
                let mut mit = self.clone();
                mit.ergebnisse.extend(fremde);
                mit.ergebnisse.sort_by_key(|e| e.nummer);
                serde_json::to_vec_pretty(&mit)
            }
            .map_err(|e| KernFehler::Eingabe(format!("Sitzung nicht speicherbar: {e}")))?;
            datei.write_all(&text)?;
            datei.write_all(b"\n")?;
            datei.sync_all()?;
            fs::rename(&temp, &ziel)?;
            Ok(())
        })();
        if ergebnis.is_err() {
            // Aufräumen nach einem Fehlschlag; die Ursache steht im eigentlichen Fehler.
            let _ = fs::remove_file(&temp);
        } else if let Ok(ordner) = fs::File::open(&self.arbeitsordner) {
            // Verzeichniseintrag dauerhaft machen; scheitert nur auf exotischen Dateisystemen.
            let _ = ordner.sync_all();
        }
        ergebnis
    }

    /// Ergebnisse, die in der gespeicherten `sitzung.json` stehen, aber nicht in dieser
    /// Sitzung, und deren Ordner und Bild noch vorhanden sind: Ein anderer Prozess (die
    /// Kommandozeile `stapeln`) hat sie eingetragen, während diese Sitzung offen war.
    /// Gelöschte Ergebnisse fallen heraus, weil ihr Ordner fehlt.
    #[must_use]
    pub fn fremde_ergebnisse(&self) -> Vec<Ergebnis> {
        let Gelesen::Gueltig(platte) = sitzung_lesen(&self.arbeitsordner.join(SITZUNGSDATEI))
        else {
            return Vec::new();
        };
        platte
            .ergebnisse
            .into_iter()
            .filter(|e| {
                !self.ergebnisse.iter().any(|x| x.nummer == e.nummer)
                    && e.ordner.starts_with(&self.arbeitsordner)
                    && e.ordner.is_dir()
                    && e.bild.is_file()
            })
            .collect()
    }

    /// Lehnt NaN und ±∞ ab, bevor sie als `null` in die Datei gelangen.
    fn endlich_pruefen(&self) -> Result<(), KernFehler> {
        let fehler = |was: &str| {
            Err(KernFehler::Eingabe(format!(
                "Sitzung nicht speicherbar: {was} ist keine endliche Zahl"
            )))
        };
        if !self.einstellungen.belichtung_ev.is_finite() {
            return fehler("Belichtung");
        }
        if let Some(q) = self
            .quellen
            .iter()
            .find(|q| q.schaerfe.is_some_and(|v| !v.is_finite()))
        {
            return fehler(&format!("Schärfe von {}", q.pfad.display()));
        }
        for e in &self.ergebnisse {
            if !e.dauer_s.is_finite() {
                return fehler(&format!("Dauer von Ergebnis {}", e.nummer));
            }
            if !e.einstellungen.belichtung_ev.is_finite() {
                return fehler(&format!("Belichtung von Ergebnis {}", e.nummer));
            }
        }
        Ok(())
    }

    /// Baut die Sitzung aus der sortierten Dateiliste und einer gespeicherten Sitzung.
    fn aufbauen(
        ordner: PathBuf,
        dateien: Vec<PathBuf>,
        unterordner: Option<&str>,
    ) -> Result<Self, KernFehler> {
        let (arbeitsordner, alt) = arbeitsordner_finden(&ordner, unterordner)?;
        let mut sitzung = Self {
            ordner,
            arbeitsordner,
            quellen: Vec::new(),
            einstellungen: Einstellungen::default(),
            ergebnisse: Vec::new(),
        };
        let mut bekannt = HashMap::new();
        if let Some((alt, fundort)) = alt {
            sitzung.einstellungen = alt.einstellungen;
            for mut e in alt.ergebnisse {
                // Ergebnisse liegen neben der Datei, aus der die Sitzung stammt. Umgehängt
                // wird also nur, wenn dieser Ordner mitsamt Quellordner verschoben wurde,
                // nicht beim Wechsel zwischen lokalem und Rückfall-Arbeitsordner.
                let von = &alt.arbeitsordner;
                let nach = &fundort;
                e.ordner = umhaengen(&e.ordner, von, nach);
                e.bild = umhaengen(&e.bild, von, nach);
                e.vorschau = umhaengen(&e.vorschau, von, nach);
                e.tiefenkarte = e.tiefenkarte.map(|t| umhaengen(&t, von, nach));
                e.quellen = e
                    .quellen
                    .iter()
                    .map(|q| umhaengen(q, &alt.ordner, &sitzung.ordner))
                    .collect();
                sitzung.ergebnisse.push(e);
            }
            for q in alt.quellen {
                bekannt.insert(schluessel(&q.pfad, &alt.ordner), q);
            }
        }
        sitzung.quellen = dateien
            .into_iter()
            .map(
                |pfad| match bekannt.remove(&schluessel(&pfad, &sitzung.ordner)) {
                    Some(alt) => Quellbild {
                        zeit: alt.zeit.or_else(|| aufnahmezeit(&pfad)),
                        aktiv: alt.aktiv,
                        schaerfe: alt.schaerfe,
                        pfad,
                    },
                    None => Quellbild {
                        zeit: aufnahmezeit(&pfad),
                        aktiv: true,
                        schaerfe: None,
                        pfad,
                    },
                },
            )
            .collect();
        Ok(sitzung)
    }

    /// Pfade der aktiven Quellbilder.
    #[must_use]
    pub fn aktive(&self) -> Vec<PathBuf> {
        self.quellen
            .iter()
            .filter(|q| q.aktiv)
            .map(|q| q.pfad.clone())
            .collect()
    }

    /// Nächste freie Ergebnisnummer: größer als jede Nummer der Liste, jeder belegte
    /// Ordner `ergebnisse/<nnn>/` im Arbeitsordner (auch aus der Liste genommene oder
    /// verwaiste Ordner zählen mit) und jede schon gelöschte Nummer (Marke
    /// `ergebnisse/.letzte-nummer`), damit keine Nummer doppelt vergeben wird. Die
    /// Retusche erkennt Momentaufnahmen anderer Ergebnisse nur an der Nummer.
    #[must_use]
    pub fn naechste_nummer(&self) -> u32 {
        let liste = self.ergebnisse.iter().map(|e| e.nummer).max().unwrap_or(0);
        let geloescht = self.letzte_geloeschte_nummer();
        let platte = fs::read_dir(self.arbeitsordner.join(ERGEBNISORDNER)).map_or(0, |eintraege| {
            eintraege
                .filter_map(Result::ok)
                .filter(|e| e.path().is_dir())
                .filter_map(|e| ergebnisnummer(&e.file_name()))
                .max()
                .unwrap_or(0)
        });
        liste.max(platte).max(geloescht).saturating_add(1)
    }

    /// Höchste je gelöschte Ergebnisnummer laut Marke, ohne Marke 0.
    fn letzte_geloeschte_nummer(&self) -> u32 {
        fs::read_to_string(self.arbeitsordner.join(ERGEBNISORDNER).join(LETZTE_NUMMER))
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Hält `nummer` als vergeben fest, bevor ihr Ordner gelöscht wird.
    fn nummer_merken(&self, nummer: u32) -> Result<(), KernFehler> {
        if nummer <= self.letzte_geloeschte_nummer() {
            return Ok(());
        }
        let basis = self.arbeitsordner.join(ERGEBNISORDNER);
        fs::create_dir_all(&basis)?;
        let tmp = basis.join(format!("{LETZTE_NUMMER}.tmp"));
        {
            let mut datei = fs::File::create(&tmp)?;
            std::io::Write::write_all(&mut datei, format!("{nummer}\n").as_bytes())?;
            datei.sync_all()?;
        }
        fs::rename(&tmp, basis.join(LETZTE_NUMMER))?;
        if let Ok(o) = fs::File::open(&basis) {
            // Wie in `speichern`: fsync auf Ordnern ist nicht überall möglich.
            let _ = o.sync_all();
        }
        Ok(())
    }

    /// Nimmt Ergebnis `nummer` aus der Liste und löscht seinen Ordner `ergebnisse/<nnn>/`.
    ///
    /// Gelöscht wird nur, wenn der Ordner nachweislich ein Ergebnisordner dieser Sitzung
    /// ist: echter Ordner (kein symbolischer Link), Name `<nnn>` passend zur Nummer, Eltern
    /// `ergebnisse`, und dieser liegt im Arbeitsordner der Sitzung, im lokalen
    /// `.fokusstapel-studio` des Quellordners oder im Rückfallordner. Liegt ein Quellbild
    /// darunter, wird nichts gelöscht. Fehlt der Ordner schon, wird nur der Listeneintrag
    /// entfernt. Die Sitzung wird nicht gespeichert; das macht der Aufrufer.
    ///
    /// # Errors
    /// Nummer unbekannt, Ordner besteht die Prüfung nicht oder lässt sich nicht löschen
    /// (dann bleibt der Eintrag in der Liste).
    pub fn ergebnis_loeschen(&mut self, nummer: u32) -> Result<(), KernFehler> {
        let i = self
            .ergebnisse
            .iter()
            .position(|e| e.nummer == nummer)
            .ok_or_else(|| KernFehler::Eingabe(format!("Ergebnis {nummer} gibt es nicht")))?;
        let ordner = self.ergebnisse[i].ordner.clone();
        match fs::symlink_metadata(&ordner) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Nach bestem Vermögen: Ist der Arbeitsordner nicht beschreibbar, kann dort
                // auch kein neues Ergebnis die Nummer bekommen.
                let _ = self.nummer_merken(nummer);
            }
            Err(e) => return Err(e.into()),
            Ok(meta) => {
                self.ergebnisordner_pruefen(&ordner, &meta, nummer)?;
                self.nummer_merken(nummer)?;
                fs::remove_dir_all(&ordner)?;
            }
        }
        self.ergebnisse.remove(i);
        Ok(())
    }

    /// Prüfung vor [`Sitzung::ergebnis_loeschen`]; siehe dort.
    fn ergebnisordner_pruefen(
        &self,
        ordner: &Path,
        meta: &fs::Metadata,
        nummer: u32,
    ) -> Result<(), KernFehler> {
        let abgelehnt = |grund: &str| {
            Err(KernFehler::Eingabe(format!(
                "Ergebnis {nummer} nicht gelöscht: {} {grund}",
                ordner.display()
            )))
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return abgelehnt("ist kein echter Ordner");
        }
        if ordner.file_name() != Some(std::ffi::OsStr::new(&format!("{nummer:03}"))) {
            return abgelehnt("passt nicht zur Nummer");
        }
        let voll = ordner.canonicalize()?;
        let Some(ergebnisse) = voll.parent() else {
            return abgelehnt("hat keinen Elternordner");
        };
        if ergebnisse.file_name() != Some(std::ffi::OsStr::new(ERGEBNISORDNER)) {
            return abgelehnt("liegt nicht in einem Ordner „ergebnisse“");
        }
        let Some(basis) = ergebnisse.parent() else {
            return abgelehnt("hat keinen Arbeitsordner");
        };
        let wurzeln = [
            Some(self.arbeitsordner.clone()),
            Some(self.ordner.join(ARBEITSORDNER)),
            rueckfall_ordner(&self.ordner),
        ];
        let erlaubt = wurzeln
            .into_iter()
            .flatten()
            .filter_map(|w| w.canonicalize().ok())
            .any(|w| basis.starts_with(&w));
        if !erlaubt {
            return abgelehnt("liegt nicht im Arbeitsordner der Sitzung");
        }
        let quelle_darin = self
            .quellen
            .iter()
            .map(|q| q.pfad.canonicalize().unwrap_or_else(|_| q.pfad.clone()))
            .any(|q| q.starts_with(&voll));
        if quelle_darin {
            return abgelehnt("enthält ein Quellbild");
        }
        Ok(())
    }
}

/// Unterordner des Arbeitsordners mit den Ergebnissen.
pub const ERGEBNISORDNER: &str = "ergebnisse";
/// Marke in `ergebnisse/` mit der höchsten je gelöschten Ergebnisnummer.
const LETZTE_NUMMER: &str = ".letzte-nummer";

/// Nummer eines Ergebnisordners `<nnn>` (mindestens drei Ziffern), sonst `None`.
fn ergebnisnummer(name: &std::ffi::OsStr) -> Option<u32> {
    let name = name.to_str()?;
    if name.len() >= 3 && name.bytes().all(|b| b.is_ascii_digit()) {
        name.parse().ok()
    } else {
        None
    }
}

/// Dateiendungen, die als Quellbild gelten (Kleinschreibung).
///
/// Genau die Endungen, die die Engine liest (`fokus_stapler::reihe::BILD_ENDUNGEN` und
/// `ROH_ENDUNGEN`); ein Test hält beide Listen gleich.
pub const ENDUNGEN: &[&str] = &[
    "jpg", "jpeg", "tif", "tiff", "png", "cr3", "cr2", "nef", "arw", "orf", "rw2", "raf", "dng",
    "pef",
];

/// Name des Arbeitsordners im Quellordner.
pub const ARBEITSORDNER: &str = ".fokusstapel-studio";
/// Dateiname der Sitzung im Arbeitsordner.
pub const SITZUNGSDATEI: &str = "sitzung.json";

/// Zähler für eindeutige Namen temporärer Dateien innerhalb des Prozesses.
static ZAEHLER: AtomicU64 = AtomicU64::new(0);

/// `true`, wenn die Endung in [`ENDUNGEN`] steht (Groß-/Kleinschreibung egal).
#[must_use]
pub fn unterstuetzt(pfad: &Path) -> bool {
    pfad.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ENDUNGEN.iter().any(|u| u.eq_ignore_ascii_case(e)))
}

fn versteckt(pfad: &Path) -> bool {
    pfad.file_name()
        .is_some_and(|n| n.as_encoded_bytes().first() == Some(&b'.'))
}

/// Sortiert Pfade natürlich nach Dateiname, bei Gleichstand nach vollem Pfad.
fn sortieren(pfade: &mut [PathBuf]) {
    pfade.sort_by(|a, b| {
        let na = a.file_name().unwrap_or_default().to_string_lossy();
        let nb = b.file_name().unwrap_or_default().to_string_lossy();
        natuerliche_ordnung(&na, &nb).then_with(|| a.cmp(b))
    });
}

/// Vergleicht Namen „natürlich“: Ziffernfolgen als Zahl (`2` vor `10`), Text ohne
/// Groß-/Kleinschreibung. Beliebig lange Zahlen, ohne Überlauf.
#[must_use]
pub fn natuerliche_ordnung(links: &str, rechts: &str) -> Reihenfolge {
    let mut li = links.chars().peekable();
    let mut re = rechts.chars().peekable();
    loop {
        match (li.peek().copied(), re.peek().copied()) {
            (None, None) => return links.cmp(rechts),
            (None, Some(_)) => return Reihenfolge::Less,
            (Some(_), None) => return Reihenfolge::Greater,
            (Some(zl), Some(zr)) if zl.is_ascii_digit() && zr.is_ascii_digit() => {
                let ziff_l = ziffern(&mut li);
                let ziff_r = ziffern(&mut re);
                let kern_l = ziff_l.trim_start_matches('0');
                let kern_r = ziff_r.trim_start_matches('0');
                let v = kern_l
                    .len()
                    .cmp(&kern_r.len())
                    .then_with(|| kern_l.cmp(kern_r));
                if v != Reihenfolge::Equal {
                    return v;
                }
            }
            (Some(zl), Some(zr)) => {
                let v = zl.to_lowercase().cmp(zr.to_lowercase());
                if v != Reihenfolge::Equal {
                    return v;
                }
                li.next();
                re.next();
            }
        }
    }
}

fn ziffern(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut s = String::new();
    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
        s.push(c);
        it.next();
    }
    s
}

/// Schlüssel für den Abgleich: Dateiname, wenn die Datei direkt im Sitzungsordner liegt
/// (übersteht Verschieben des Ordners), sonst der volle Pfad.
#[derive(Debug, PartialEq, Eq, Hash)]
enum Schluessel {
    Name(OsString),
    Pfad(PathBuf),
}

fn schluessel(pfad: &Path, ordner: &Path) -> Schluessel {
    match (pfad.parent(), pfad.file_name()) {
        (Some(eltern), Some(name)) if eltern == ordner => Schluessel::Name(name.to_os_string()),
        _ => Schluessel::Pfad(pfad.to_path_buf()),
    }
}

/// Hängt einen Pfad von `von` nach `nach` um, falls er darunter liegt.
fn umhaengen(pfad: &Path, von: &Path, nach: &Path) -> PathBuf {
    pfad.strip_prefix(von)
        .map_or_else(|_| pfad.to_path_buf(), |rest| nach.join(rest))
}

/// Rückfall-Arbeitsordner für schreibgeschützte Quellordner:
/// `$XDG_DATA_HOME/fokusstapel-studio/sitzungen/<sha256-kurz des Ordnerpfads>/`
/// (ohne `XDG_DATA_HOME` unter `~/.local/share`).
#[must_use]
pub fn rueckfall_ordner(ordner: &Path) -> Option<PathBuf> {
    let daten = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".local/share"))
        })?;
    let kurz = hex_kurz(&Sha256::digest(ordner.as_os_str().as_encoded_bytes()));
    Some(daten.join("fokusstapel-studio/sitzungen").join(kurz))
}

/// Die ersten 8 Bytes eines Hashwerts als 16 Hexziffern.
fn hex_kurz(hash: &[u8]) -> String {
    hash.iter().take(8).fold(String::new(), |mut s, b| {
        use std::fmt::Write as _;
        // Schreiben in einen String kann nicht scheitern.
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Unterstützte, nicht versteckte Bilddateien direkt im Ordner (unsortiert).
fn bilder_im_ordner(ordner: &Path) -> Result<Vec<PathBuf>, KernFehler> {
    let mut dateien = Vec::new();
    for eintrag in fs::read_dir(ordner)? {
        let pfad = eintrag?.path();
        if !versteckt(&pfad) && unterstuetzt(&pfad) && pfad.is_file() {
            dateien.push(pfad);
        }
    }
    Ok(dateien)
}

/// Prüft, ob im Ordner geschrieben werden kann (legt ihn bei Bedarf an).
fn schreibbar(ordner: &Path) -> bool {
    if fs::create_dir_all(ordner).is_err() {
        return false;
    }
    let probe = ordner.join(format!(
        ".schreibprobe-{}-{}",
        std::process::id(),
        ZAEHLER.fetch_add(1, Ordering::Relaxed)
    ));
    let ok = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    if ok {
        // Probedatei wieder weg; bleibt sie liegen, stört sie nicht.
        let _ = fs::remove_file(&probe);
    }
    ok
}

/// Inhalt einer gefundenen `sitzung.json`.
enum Gelesen {
    Gueltig(Box<Sitzung>),
    Defekt,
}

/// Wählt den Arbeitsordner und lädt eine vorhandene Sitzung samt dem Ordner, in dem ihre
/// Datei lag (lokal oder im Rückfallordner).
///
/// Liegt in beiden Kandidaten eine `sitzung.json`, gilt die jüngere: Wurde der Quellordner
/// zwischendurch schreibgeschützt und die Sitzung im Rückfallordner weitergeführt, bleibt
/// eine ältere lokale Datei liegen und darf sie nicht verdrängen. Bevorzugter Arbeitsordner
/// ist der Fundort, solange er schreibbar ist, sonst lokal, sonst der Rückfallordner.
fn arbeitsordner_finden(
    ordner: &Path,
    unterordner: Option<&str>,
) -> Result<(PathBuf, Option<(Sitzung, PathBuf)>), KernFehler> {
    let mit_unter = |p: PathBuf| match unterordner {
        Some(u) => p.join(u),
        None => p,
    };
    let lokal = mit_unter(ordner.join(ARBEITSORDNER));
    let rueckfall = rueckfall_ordner(ordner).map(mit_unter);

    let mut fundort: Option<(PathBuf, std::time::SystemTime)> = None;
    for k in std::iter::once(&lokal).chain(rueckfall.iter()) {
        let Ok(meta) = fs::metadata(k.join(SITZUNGSDATEI)) else {
            continue;
        };
        let zeit = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        // Bei gleicher Zeit gewinnt der zuerst geprüfte lokale Ordner.
        if fundort.as_ref().is_none_or(|(_, z)| zeit > *z) {
            fundort = Some((k.clone(), zeit));
        }
    }
    let fundort = fundort.map(|(k, _)| k);
    let gelesen = fundort
        .as_ref()
        .map(|k| (k.clone(), sitzung_lesen(&k.join(SITZUNGSDATEI))));

    let arbeitsordner = if let Some(k) = fundort.filter(|k| schreibbar(k)) {
        k
    } else if schreibbar(&lokal) {
        lokal
    } else {
        let r = rueckfall.ok_or_else(|| {
            KernFehler::Eingabe(
                "Quellordner ist schreibgeschützt und weder XDG_DATA_HOME noch HOME ist gesetzt"
                    .into(),
            )
        })?;
        fs::create_dir_all(&r)?;
        r
    };
    match gelesen {
        Some((k, Gelesen::Gueltig(s))) => Ok((arbeitsordner, Some((*s, k)))),
        Some((k, Gelesen::Defekt)) => {
            defekt_sichern(&k.join(SITZUNGSDATEI), &arbeitsordner);
            Ok((arbeitsordner, None))
        }
        None => Ok((arbeitsordner, None)),
    }
}

/// Liest eine gespeicherte Sitzung; `Defekt`, wenn die Datei nicht lesbar oder kaputt ist.
fn sitzung_lesen(datei: &Path) -> Gelesen {
    fs::read(datei)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .map_or(Gelesen::Defekt, |s| Gelesen::Gueltig(Box::new(s)))
}

/// Kopiert eine beschädigte Sitzung als `sitzung.defekt-<zeit>[-n].json` in den
/// Arbeitsordner, ohne eine frühere Sicherung zu überschreiben.
fn defekt_sichern(datei: &Path, arbeitsordner: &Path) {
    let zeit = jetzt();
    for n in 0..100u32 {
        let name = if n == 0 {
            format!("sitzung.defekt-{zeit}.json")
        } else {
            format!("sitzung.defekt-{zeit}-{n}.json")
        };
        let Ok(mut ziel) = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(arbeitsordner.join(name))
        else {
            continue;
        };
        // Sicherung ist Hilfe zur Diagnose; scheitert sie, geht nichts weiter verloren
        // als die ohnehin unlesbare Datei, die beim nächsten Speichern ersetzt wird.
        if let Ok(mut quelle) = fs::File::open(datei) {
            let _ = std::io::copy(&mut quelle, &mut ziel);
        }
        return;
    }
}

/// Sekunden seit 1970 (0, falls die Uhr davor steht).
pub(crate) fn jetzt() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Aufnahmezeit in Sekunden seit 1970: EXIF `DateTimeOriginal` (mit `OffsetTimeOriginal`,
/// sonst als UTC gelesen), ersatzweise die Änderungszeit der Datei.
#[must_use]
pub fn aufnahmezeit(pfad: &Path) -> Option<i64> {
    exif_zeit(pfad).or_else(|| {
        let zeit = fs::metadata(pfad).ok()?.modified().ok()?;
        let d = zeit.duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(d.as_secs()).ok()
    })
}

/// EXIF-Zeit ohne zusätzliche Abhängigkeit: TIFF-basierte Dateien (TIFF, CR2, NEF, ARW,
/// DNG, ORF, RW2, PEF) direkt; JPEG, RAF und CR3 über die eingebettete TIFF-Struktur
/// (`Exif\0\0`-Block bzw. CR3-Box `CMT2`) in den ersten 2 MiB.
fn exif_zeit(pfad: &Path) -> Option<i64> {
    let mut datei = fs::File::open(pfad).ok()?;
    let mut kopf = [0u8; 4];
    datei.read_exact(&mut kopf).ok()?;
    if tiff_kopf(&kopf) {
        return tiff_datum(&mut datei, 0);
    }
    let mut puffer = Vec::new();
    datei.seek(SeekFrom::Start(0)).ok()?;
    datei.take(2 * 1024 * 1024).read_to_end(&mut puffer).ok()?;
    for (marke, versatz) in [(&b"Exif\0\0"[..], 6), (&b"CMT2"[..], 4)] {
        let mut start = 0;
        while let Some(pos) = finden(&puffer[start..], marke) {
            let basis = start + pos + versatz;
            if puffer.len() >= basis + 4 && tiff_kopf(&puffer[basis..basis + 4]) {
                let mut cursor = std::io::Cursor::new(&puffer[basis..]);
                if let Some(z) = tiff_datum(&mut cursor, 0) {
                    return Some(z);
                }
            }
            start += pos + 1;
        }
    }
    None
}

fn finden(heu: &[u8], nadel: &[u8]) -> Option<usize> {
    heu.windows(nadel.len()).position(|w| w == nadel)
}

fn tiff_kopf(k: &[u8]) -> bool {
    // Magische Zahl 42 (TIFF), 0x55 (RW2), "RO"/"RS" (ORF).
    matches!(
        k,
        [b'I', b'I', 42 | 0x55, 0] | [b'M', b'M', 0, 42 | 0x55] | [b'I', b'I', b'R', b'O' | b'S']
    )
}

/// Kleinster TIFF-Leser: sucht `DateTimeOriginal` (0x9003) in IFD0 und im EXIF-IFD (0x8769),
/// ersatzweise `DateTime` (0x0132). Alle Längen und Versätze begrenzt geprüft.
fn tiff_datum<R: Read + Seek>(r: &mut R, basis: u64) -> Option<i64> {
    let mut kopf = [0u8; 8];
    r.seek(SeekFrom::Start(basis)).ok()?;
    r.read_exact(&mut kopf).ok()?;
    let le = kopf[0] == b'I';
    let u16_aus = |b: &[u8]| {
        if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    };
    let u32_aus = |b: &[u8]| {
        if le {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        }
    };
    let lies_ifd = |r: &mut R, versatz: u32| -> Option<Vec<[u8; 12]>> {
        r.seek(SeekFrom::Start(basis + u64::from(versatz))).ok()?;
        let mut n = [0u8; 2];
        r.read_exact(&mut n).ok()?;
        let anzahl = u16_aus(&n);
        if anzahl == 0 || anzahl > 1000 {
            return None;
        }
        let mut eintraege = Vec::with_capacity(usize::from(anzahl));
        for _ in 0..anzahl {
            let mut e = [0u8; 12];
            r.read_exact(&mut e).ok()?;
            eintraege.push(e);
        }
        Some(eintraege)
    };
    let text = |r: &mut R, e: &[u8; 12]| -> Option<String> {
        // Typ 2 = ASCII; bis 4 Bytes stehen im Eintrag selbst.
        if u16_aus(&e[2..4]) != 2 {
            return None;
        }
        let n = usize::try_from(u32_aus(&e[4..8])).ok()?;
        if n == 0 || n > 64 {
            return None;
        }
        let bytes = if n <= 4 {
            e[8..8 + n].to_vec()
        } else {
            let mut b = vec![0u8; n];
            r.seek(SeekFrom::Start(basis + u64::from(u32_aus(&e[8..12]))))
                .ok()?;
            r.read_exact(&mut b).ok()?;
            b
        };
        let ende = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
        String::from_utf8(bytes[..ende].to_vec()).ok()
    };
    let ifd0 = lies_ifd(r, u32_aus(&kopf[4..8]))?;
    let mut original = None;
    let mut versatz = None;
    let mut aenderung = None;
    let mut exif_zeiger = None;
    for e in &ifd0 {
        match u16_aus(&e[0..2]) {
            0x9003 => original = text(r, e),
            0x9011 => versatz = text(r, e),
            0x0132 => aenderung = text(r, e),
            // Zeiger als LONG (4) oder IFD (13).
            0x8769 if matches!(u16_aus(&e[2..4]), 4 | 13) => exif_zeiger = Some(u32_aus(&e[8..12])),
            _ => {}
        }
    }
    if let Some(z) = exif_zeiger {
        for e in lies_ifd(r, z).unwrap_or_default() {
            match u16_aus(&e[0..2]) {
                0x9003 => original = original.or_else(|| text(r, &e)),
                0x9011 => versatz = versatz.or_else(|| text(r, &e)),
                _ => {}
            }
        }
    }
    let datum = original
        .as_deref()
        .and_then(exif_datum)
        .or_else(|| aenderung.as_deref().and_then(exif_datum))?;
    Some(datum - versatz.as_deref().and_then(zeitversatz).unwrap_or(0))
}

/// `"JJJJ:MM:TT HH:MM:SS"` als Sekunden seit 1970 (UTC).
fn exif_datum(text: &str) -> Option<i64> {
    let text = text.trim();
    let zahl = |von: usize, bis: usize| text.get(von..bis)?.parse::<i64>().ok();
    let (jahr, monat, tag) = (zahl(0, 4)?, zahl(5, 7)?, zahl(8, 10)?);
    let (stunde, minute, sekunde) = (zahl(11, 13)?, zahl(14, 16)?, zahl(17, 19)?);
    if !(1..=12).contains(&monat)
        || !(1..=31).contains(&tag)
        || stunde > 23
        || minute > 59
        || sekunde > 60
        || jahr < 1
    {
        return None;
    }
    // Tage seit 1970 nach H. Hinnant, „days_from_civil“.
    let jahr_m = if monat <= 2 { jahr - 1 } else { jahr };
    let aera = jahr_m.div_euclid(400);
    let jahr_der_aera = jahr_m - aera * 400;
    let tag_im_jahr = (153 * (monat + if monat > 2 { -3 } else { 9 }) + 2) / 5 + tag - 1;
    let tag_der_aera = jahr_der_aera * 365 + jahr_der_aera / 4 - jahr_der_aera / 100 + tag_im_jahr;
    let tage = aera * 146_097 + tag_der_aera - 719_468;
    Some(tage * 86_400 + stunde * 3600 + minute * 60 + sekunde)
}

/// `"+01:00"` als Sekunden.
fn zeitversatz(s: &str) -> Option<i64> {
    let s = s.trim();
    let vorzeichen = match s.get(0..1)? {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let h = s.get(1..3)?.parse::<i64>().ok()?;
    let m = s.get(4..6)?.parse::<i64>().ok()?;
    Some(vorzeichen * (h * 3600 + m * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `dauer_s` und alle anderen f64 der Sitzung überstehen das Speichern bitgenau.
    /// `serde_json` liest Gleitkommazahlen ohne die Funktion `float_roundtrip` mit einem
    /// schnellen, nicht immer korrekt gerundeten Verfahren: Der von ryu geschriebene
    /// kürzeste Text `1.2108815019999999` kam als 1.210881502 zurück (ein ULP daneben),
    /// und der Vergleich eines frischen mit einem gespeicherten Ergebnis schlug sporadisch
    /// fehl (`tests/batch_ende.rs`, `aenderung_waehrend_des_rechnens_geht_nicht_verloren`).
    #[test]
    fn gleitkomma_uebersteht_json_bitgenau() -> Result<(), serde_json::Error> {
        let werte = [
            1.210_881_501_999_999_9_f64,
            0.1,
            52.0,
            1e-300,
            123.456_789_012_345_67,
        ];
        for w in werte {
            let text = serde_json::to_string(&w)?;
            let zurueck: f64 = serde_json::from_str(&text)?;
            assert_eq!(zurueck.to_bits(), w.to_bits(), "{w:?} als {text}");
        }
        Ok(())
    }

    #[test]
    fn natuerlich_sortiert() {
        let mut v = vec!["b10.jpg", "B2.jpg", "b1.jpg", "a.jpg", "b02.jpg"];
        v.sort_by(|a, b| natuerliche_ordnung(a, b));
        // Gleichstand (b02 = B2) entscheidet der Bytevergleich: stabil, nicht zufällig.
        assert_eq!(v, ["a.jpg", "b1.jpg", "B2.jpg", "b02.jpg", "b10.jpg"]);
        let lang = "x99999999999999999999999999.png";
        assert_eq!(natuerliche_ordnung("x3.png", lang), Reihenfolge::Less);
    }

    #[test]
    fn endungen_wie_in_der_engine() {
        let mut kern: Vec<&str> = ENDUNGEN.to_vec();
        let mut engine: Vec<&str> = fokus_stapler::reihe::BILD_ENDUNGEN
            .iter()
            .chain(fokus_stapler::reihe::ROH_ENDUNGEN)
            .copied()
            .collect();
        kern.sort_unstable();
        engine.sort_unstable();
        assert_eq!(kern, engine);
    }

    #[test]
    fn ergebnisnummer_nur_aus_ziffern() {
        let n = |s: &str| ergebnisnummer(std::ffi::OsStr::new(s));
        assert_eq!(n("007"), Some(7));
        assert_eq!(n("1234"), Some(1234));
        assert_eq!(n("07"), None);
        assert_eq!(n("00a"), None);
        assert_eq!(n(".arbeit"), None);
    }

    #[test]
    fn exif_datum_und_versatz() {
        assert_eq!(exif_datum("1970:01:01 00:00:00"), Some(0));
        assert_eq!(exif_datum("2000:03:01 00:00:00"), Some(951_868_800));
        assert_eq!(exif_datum("0000:00:00 00:00:00"), None);
        assert_eq!(zeitversatz("+01:30"), Some(5400));
        assert_eq!(zeitversatz("-02:00"), Some(-7200));
    }
}
