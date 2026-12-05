//! Hintergrundarbeit: Miniaturen, Schärfe, Großbilder, Verzeichnislisten, Sitzung speichern
//! und Export laufen nie im Zeichenpfad.
//!
//! Alle Platten- und Kernzugriffe gehen über [`Dienste`]; die Oberfläche kann sie für Tests
//! durch synthetische ersetzen. Im Modus [`Arbeiter::sofort`] laufen Aufträge beim
//! Einreihen im selben Thread (Tests, deterministische Schnappschüsse), sonst in wenigen
//! Arbeitsthreads mit gemeinsamer Warteschlange.
//!
//! Reihenfolge: vorrangige Aufträge in Ankunftsfolge vor Miniaturen, Miniaturen vor
//! Schärfe, alle FIFO. Eine Miniatur kostet bei RAW-Dateien etwa ein Zehntel einer
//! Schärfemessung (eingebettete kleine Vorschau gegen volle Auflösung); so steht die ganze
//! Liste mit Bildern da, bevor die Balken nachkommen. Sitzungsstände tragen eine Generation; ein wartender älterer Stand derselben
//! Sitzung fliegt beim Einreihen eines neueren raus, und geschrieben wird je Arbeitsordner
//! nie ein älterer Stand nach einem neueren. [`Arbeiter::beenden`] verwirft nur, was sich
//! neu laden lässt, und wartet auf Speichern und Export.
use egui::{Color32, ColorImage, Vec2};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Condvar, Mutex, PoisonError,
    },
    thread::JoinHandle,
};
use studio_kern::{
    sitzung::{Ergebnis, Format, Sitzung, ENDUNGEN},
    vorschau::Miniatur,
    KernFehler,
};

/// Gleichzeitige Arbeitsthreads (je Großbild bis zu einigen hundert MB im Speicher).
pub const ARBEITER: usize = 3;

type MiniaturFn = dyn Fn(&Path, u32) -> Result<Miniatur, KernFehler> + Send + Sync;
type VollbildFn = dyn Fn(&Path) -> Result<Miniatur, KernFehler> + Send + Sync;
type SchaerfeFn = dyn Fn(&Path) -> Result<f32, KernFehler> + Send + Sync;
type SpeichernFn = dyn Fn(&Sitzung) -> Result<(), KernFehler> + Send + Sync;
type ExportFn = dyn Fn(&Ergebnis, Format, &Path) -> Result<PathBuf, KernFehler> + Send + Sync;

/// Die Zugriffe der Oberfläche auf Kern und Platte. Standard: `studio_kern`.
#[derive(Clone)]
pub struct Dienste {
    /// Bild verkleinert auf lange Kante laden (8 Bit sRGB).
    pub miniatur: Arc<MiniaturFn>,
    /// Bild in voller Größe für die große Ansicht laden (8 Bit sRGB, ohne Cache).
    pub vollbild: Arc<VollbildFn>,
    /// Anteil scharfer Fläche 0..1.
    pub schaerfe: Arc<SchaerfeFn>,
    /// `sitzung.json` schreiben.
    pub sitzung_speichern: Arc<SpeichernFn>,
    /// Ergebnis im Format nach Ziel schreiben.
    pub export: Arc<ExportFn>,
}

impl Default for Dienste {
    fn default() -> Self {
        Self {
            miniatur: Arc::new(studio_kern::vorschau::miniatur),
            vollbild: Arc::new(studio_kern::vorschau::vollbild),
            schaerfe: Arc::new(studio_kern::vorschau::schaerfe),
            sitzung_speichern: Arc::new(Sitzung::speichern),
            export: Arc::new(studio_kern::export::speichern),
        }
    }
}

/// Inhalt eines Ordners für die Ordnerwahl.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verzeichnis {
    /// Unterordner ohne versteckte, nach Name sortiert.
    pub ordner: Vec<PathBuf>,
    /// Zahl der Dateien mit einer Bildendung aus [`ENDUNGEN`].
    pub bilder: usize,
}

/// Ein Großbild, in GPU-taugliche Kacheln geteilt.
pub struct Grossbild {
    pub groesse: Vec2,
    pub kacheln: Vec<(Vec2, ColorImage)>,
}

pub enum Auftrag {
    Miniatur {
        pfad: PathBuf,
        kante: u32,
    },
    Schaerfe {
        pfad: PathBuf,
    },
    Grossbild {
        pfad: PathBuf,
        kachelkante: u32,
    },
    Verzeichnis {
        pfad: PathBuf,
    },
    SitzungSpeichern(Box<Sitzung>),
    Export {
        ergebnis: Box<Ergebnis>,
        format: Format,
        ziel: PathBuf,
    },
}

impl Auftrag {
    /// Vorrangige Aufträge kommen vor die Miniaturen in die Warteschlange.
    fn vorrang(&self) -> bool {
        !matches!(self, Self::Miniatur { .. } | Self::Schaerfe { .. })
    }

    /// Schärfemessungen kommen nach allen Miniaturen.
    fn zuletzt(&self) -> bool {
        matches!(self, Self::Schaerfe { .. })
    }

    /// Muss beim Beenden noch laufen (schreibt etwas, das sonst verloren wäre).
    fn bleibend(&self) -> bool {
        matches!(self, Self::SitzungSpeichern(_) | Self::Export { .. })
    }

    /// Kurzbeschreibung für das Zeitprotokoll (nur Dateinamen).
    fn beschreibung(&self) -> String {
        use crate::protokoll::name;
        match self {
            Self::Miniatur { pfad, kante } => format!("miniatur {} ({kante} px)", name(pfad)),
            Self::Schaerfe { pfad } => format!("schaerfe {}", name(pfad)),
            Self::Grossbild { pfad, .. } => format!("grossbild {}", name(pfad)),
            Self::Verzeichnis { .. } => "verzeichnis".into(),
            Self::SitzungSpeichern(_) => "sitzung speichern".into(),
            Self::Export { ziel, .. } => format!("export {}", name(ziel)),
        }
    }

    /// Arbeitsordner eines Sitzungsstands.
    fn speicherordner(&self) -> Option<&Path> {
        match self {
            Self::SitzungSpeichern(s) => Some(&s.arbeitsordner),
            _ => None,
        }
    }
}

pub enum Ereignis {
    Miniatur {
        pfad: PathBuf,
        ergebnis: Result<ColorImage, String>,
    },
    Schaerfe {
        pfad: PathBuf,
        ergebnis: Result<f32, String>,
    },
    Grossbild {
        pfad: PathBuf,
        ergebnis: Result<Grossbild, String>,
    },
    Verzeichnis {
        pfad: PathBuf,
        ergebnis: Result<Verzeichnis, String>,
    },
    Gespeichert(Result<(), String>),
    Exportiert(Result<PathBuf, String>),
}

/// Führt einen Auftrag aus; reine Funktion der Dienste, ohne Oberflächenzustand.
#[must_use]
pub fn ausfuehren(d: &Dienste, a: Auftrag) -> Ereignis {
    ausfuehren_mit(d, a, None)
}

/// Wie [`ausfuehren`]; Sitzungsstände gehen mit ihrer Generation durch das Buch der
/// geschriebenen Stände und werden übersprungen, wenn schon ein neuerer auf der Platte ist.
fn ausfuehren_mit(d: &Dienste, a: Auftrag, buch: Option<(&Speicherbuch, u64)>) -> Ereignis {
    if let (Auftrag::SitzungSpeichern(s), Some((buch, generation))) = (&a, buch) {
        // Die Sperre gilt über das Schreiben: zwei Stände laufen nie gleichzeitig.
        let mut b = buch.lock().unwrap_or_else(PoisonError::into_inner);
        let zuletzt = b.get(&s.arbeitsordner).copied().unwrap_or(0);
        if generation <= zuletzt {
            return Ereignis::Gespeichert(Ok(()));
        }
        let r = (d.sitzung_speichern)(s).map_err(|e| e.to_string());
        if r.is_ok() {
            b.insert(s.arbeitsordner.clone(), generation);
        }
        return Ereignis::Gespeichert(r);
    }
    match a {
        Auftrag::Miniatur { pfad, kante } => {
            let ergebnis = (d.miniatur)(&pfad, kante)
                .map(|m| farbbild(&m))
                .map_err(|e| e.to_string())
                .and_then(|b| b);
            Ereignis::Miniatur { pfad, ergebnis }
        }
        Auftrag::Schaerfe { pfad } => {
            let ergebnis = (d.schaerfe)(&pfad).map_err(|e| e.to_string());
            Ereignis::Schaerfe { pfad, ergebnis }
        }
        Auftrag::Grossbild { pfad, kachelkante } => {
            let ergebnis = (d.vollbild)(&pfad)
                .map_err(|e| e.to_string())
                .and_then(|m| kacheln(&m, kachelkante));
            Ereignis::Grossbild { pfad, ergebnis }
        }
        Auftrag::Verzeichnis { pfad } => {
            let ergebnis = verzeichnis(&pfad);
            Ereignis::Verzeichnis { pfad, ergebnis }
        }
        Auftrag::SitzungSpeichern(s) => {
            Ereignis::Gespeichert((d.sitzung_speichern)(&s).map_err(|e| e.to_string()))
        }
        Auftrag::Export {
            ergebnis,
            format,
            ziel,
        } => Ereignis::Exportiert((d.export)(&ergebnis, format, &ziel).map_err(|e| e.to_string())),
    }
}

fn pixelzahl(m: &Miniatur) -> Result<[usize; 2], String> {
    let (b, h) = (m.breite as usize, m.hoehe as usize);
    if b == 0 || h == 0 || m.rgba.len() != b * h * 4 {
        return Err(format!(
            "Bilddaten unstimmig ({b} × {h}, {} Byte)",
            m.rgba.len()
        ));
    }
    Ok([b, h])
}

fn farbbild(m: &Miniatur) -> Result<ColorImage, String> {
    Ok(ColorImage::from_rgba_unmultiplied(pixelzahl(m)?, &m.rgba))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Pixelmaße unter 2^24 werden nur für die Anzeige in f32 umgerechnet"
)]
fn kacheln(m: &Miniatur, kachelkante: u32) -> Result<Grossbild, String> {
    let [b, h] = pixelzahl(m)?;
    let k = (kachelkante.max(64)) as usize;
    let mut aus = Vec::with_capacity(b.div_ceil(k) * h.div_ceil(k));
    for y in (0..h).step_by(k) {
        for x in (0..b).step_by(k) {
            let (kb, kh) = (k.min(b - x), k.min(h - y));
            // Direkt in Bildpunkte der Kachel, ohne Zwischenpuffer in Byte.
            let mut punkte = Vec::with_capacity(kb * kh);
            for zeile in y..y + kh {
                let start = (zeile * b + x) * 4;
                punkte.extend(
                    m.rgba[start..start + kb * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)),
                );
            }
            aus.push((
                Vec2::new(x as f32, y as f32),
                ColorImage::new([kb, kh], punkte),
            ));
        }
    }
    Ok(Grossbild {
        groesse: Vec2::new(b as f32, h as f32),
        kacheln: aus,
    })
}

/// Liest einen Ordner: Unterordner (ohne versteckte) und die Zahl der Bilddateien.
///
/// # Errors
/// Klartext, wenn der Ordner nicht lesbar ist.
pub fn verzeichnis(pfad: &Path) -> Result<Verzeichnis, String> {
    let eintraege = std::fs::read_dir(pfad)
        .map_err(|e| format!("Ordner nicht lesbar ({}): {e}", pfad.display()))?;
    let mut v = Verzeichnis::default();
    for e in eintraege.flatten() {
        let p = e.path();
        let versteckt = e.file_name().to_string_lossy().starts_with('.');
        if p.is_dir() {
            if !versteckt {
                v.ordner.push(p);
            }
        } else if ist_bild(&p) {
            v.bilder += 1;
        }
    }
    v.ordner.sort();
    Ok(v)
}

/// Hat die Datei eine Endung aus [`ENDUNGEN`]?
#[must_use]
pub fn ist_bild(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ENDUNGEN.contains(&e.to_ascii_lowercase().as_str()))
}

/// Ein Auftrag in der Warteschlange; `generation` zählt nur bei Sitzungsständen.
struct Eintrag {
    auftrag: Auftrag,
    generation: u64,
}

struct Schlange {
    /// Vorrangig, in Ankunftsfolge.
    vorrang: VecDeque<Eintrag>,
    /// Miniaturen, in Ankunftsfolge.
    rest: VecDeque<Eintrag>,
    /// Schärfemessungen, in Ankunftsfolge, nach allen Miniaturen.
    schaerfe: VecDeque<Eintrag>,
    /// Keine neuen Aufträge mehr; Threads arbeiten die Schlange leer und enden.
    ende: bool,
}

impl Schlange {
    fn naechster(&mut self) -> Option<Eintrag> {
        self.vorrang
            .pop_front()
            .or_else(|| self.rest.pop_front())
            .or_else(|| self.schaerfe.pop_front())
    }

    /// Entfernt wartende Aufträge, auf die `weg` zutrifft; liefert ihre Zahl.
    fn entfernen(&mut self, weg: impl Fn(&Auftrag) -> bool) -> usize {
        let vorher = self.laenge();
        self.vorrang.retain(|e| !weg(&e.auftrag));
        self.rest.retain(|e| !weg(&e.auftrag));
        self.schaerfe.retain(|e| !weg(&e.auftrag));
        vorher - self.laenge()
    }

    fn laenge(&self) -> usize {
        self.vorrang.len() + self.rest.len() + self.schaerfe.len()
    }
}

/// Zuletzt geschriebene Generation je Arbeitsordner.
type Speicherbuch = Mutex<HashMap<PathBuf, u64>>;

struct Geteilt {
    schlange: Mutex<Schlange>,
    signal: Condvar,
    buch: Speicherbuch,
}

enum Modus {
    Sofort(VecDeque<Ereignis>),
    Threads {
        geteilt: Arc<Geteilt>,
        rx: Receiver<Ereignis>,
        tx: Sender<Ereignis>,
        gestartet: bool,
        griffe: Vec<JoinHandle<()>>,
        ctx: egui::Context,
    },
}

/// Warteschlange der Hintergrundaufträge.
pub struct Arbeiter {
    dienste: Dienste,
    modus: Modus,
    /// Eingereiht, aber noch nicht als Ereignis abgeholt.
    offen: usize,
    /// Zuletzt vergebene Generation eines Sitzungsstands.
    generation: u64,
    beendet: bool,
}

impl Arbeiter {
    /// Aufträge laufen in [`ARBEITER`] Threads; fertige wecken das Fenster.
    #[must_use]
    pub fn threads(dienste: Dienste, ctx: &egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            dienste,
            modus: Modus::Threads {
                geteilt: Arc::new(Geteilt {
                    schlange: Mutex::new(Schlange {
                        vorrang: VecDeque::new(),
                        rest: VecDeque::new(),
                        schaerfe: VecDeque::new(),
                        ende: false,
                    }),
                    signal: Condvar::new(),
                    buch: Mutex::new(HashMap::new()),
                }),
                rx,
                tx,
                gestartet: false,
                griffe: Vec::new(),
                ctx: ctx.clone(),
            },
            offen: 0,
            generation: 0,
            beendet: false,
        }
    }

    /// Aufträge laufen beim Einreihen im aufrufenden Thread.
    #[must_use]
    pub fn sofort(dienste: Dienste) -> Self {
        Self {
            dienste,
            modus: Modus::Sofort(VecDeque::new()),
            offen: 0,
            generation: 0,
            beendet: false,
        }
    }

    /// Dienste dieses Arbeiters (für kurze, synchrone Zugriffe beim Beenden).
    #[must_use]
    pub fn dienste(&self) -> &Dienste {
        &self.dienste
    }

    /// Noch nicht abgeholte Aufträge.
    #[must_use]
    pub fn offen(&self) -> usize {
        self.offen
    }

    /// Reiht einen Auftrag ein. Scheitert der Thread-Start oder ist der Arbeiter schon
    /// beendet, läuft er sofort im aufrufenden Thread.
    pub fn einreihen(&mut self, a: Auftrag) {
        self.offen += 1;
        let generation = if a.speicherordner().is_some() {
            self.generation += 1;
            self.generation
        } else {
            0
        };
        let beendet = self.beendet;
        match &mut self.modus {
            Modus::Sofort(fertig) => fertig.push_back(ausfuehren(&self.dienste, a)),
            Modus::Threads {
                geteilt,
                tx,
                gestartet,
                griffe,
                ctx,
                ..
            } => {
                if !*gestartet && !beendet {
                    *gestartet = true;
                    for i in 0..ARBEITER {
                        let (g, tx, ctx, d) = (
                            geteilt.clone(),
                            tx.clone(),
                            ctx.clone(),
                            self.dienste.clone(),
                        );
                        match std::thread::Builder::new()
                            .name(format!("studio-arbeiter-{i}"))
                            .spawn(move || arbeiten(&g, &tx, &ctx, &d))
                        {
                            Ok(griff) => griffe.push(griff),
                            // Ohne einen einzigen Thread bleibt nur der Zeichenpfad.
                            Err(_) if i == 0 => *gestartet = false,
                            Err(_) => {}
                        }
                    }
                }
                if !*gestartet || beendet {
                    let e = ausfuehren_mit(&self.dienste, a, Some((&geteilt.buch, generation)));
                    let _ = tx.send(e);
                    return;
                }
                let mut s = geteilt
                    .schlange
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if let Some(ordner) = a.speicherordner() {
                    // Ein wartender älterer Stand derselben Sitzung ist überholt.
                    let ersetzt = s.entfernen(|alt| alt.speicherordner() == Some(ordner));
                    self.offen -= ersetzt;
                }
                let eintrag = Eintrag {
                    generation,
                    auftrag: a,
                };
                if eintrag.auftrag.vorrang() {
                    s.vorrang.push_back(eintrag);
                } else if eintrag.auftrag.zuletzt() {
                    s.schaerfe.push_back(eintrag);
                } else {
                    s.rest.push_back(eintrag);
                }
                geteilt.signal.notify_one();
            }
        }
    }

    /// Nimmt noch wartende Großbild-Aufträge zu `pfad` zurück (Bild wurde verdrängt).
    /// Ein schon laufender Auftrag rechnet zu Ende; sein Ergebnis wird verworfen.
    pub fn grossbild_verwerfen(&mut self, pfad: &Path) {
        if let Modus::Threads { geteilt, .. } = &self.modus {
            let mut s = geteilt
                .schlange
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let weg = s.entfernen(|a| matches!(a, Auftrag::Grossbild { pfad: p, .. } if p == pfad));
            self.offen -= weg;
        }
    }

    /// Holt das nächste fertige Ereignis, ohne zu warten.
    pub fn abholen(&mut self) -> Option<Ereignis> {
        let e = match &mut self.modus {
            Modus::Sofort(fertig) => fertig.pop_front(),
            Modus::Threads { rx, .. } => rx.try_recv().ok(),
        };
        if e.is_some() {
            self.offen = self.offen.saturating_sub(1);
        }
        e
    }

    /// Fährt den Arbeiter herunter: wartende Lade-Aufträge (Miniatur, Schärfe, Großbild,
    /// Verzeichnis) fliegen raus, Sitzungsstände und Exporte laufen noch, dann enden die
    /// Threads. Wartet auf laufende Aufträge (ein Großbild kann einige Sekunden dauern).
    /// Mehrfacher Aufruf schadet nicht; spätere Aufträge laufen sofort.
    pub fn beenden(&mut self) {
        if self.beendet {
            return;
        }
        self.beendet = true;
        if let Modus::Threads {
            geteilt, griffe, ..
        } = &mut self.modus
        {
            {
                let mut s = geteilt
                    .schlange
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                s.ende = true;
                s.entfernen(|a| !a.bleibend());
                geteilt.signal.notify_all();
            }
            for g in griffe.drain(..) {
                // Ein abgestürzter Arbeiter hat nichts mehr zu schreiben.
                let _ = g.join();
            }
        }
    }
}

impl Drop for Arbeiter {
    fn drop(&mut self) {
        self.beenden();
    }
}

fn arbeiten(g: &Geteilt, tx: &Sender<Ereignis>, ctx: &egui::Context, d: &Dienste) {
    loop {
        let eintrag = {
            let mut s = g.schlange.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(e) = s.naechster() {
                    break e;
                }
                if s.ende {
                    return;
                }
                s = g.signal.wait(s).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let was = crate::protokoll::an().then(|| eintrag.auftrag.beschreibung());
        let t = std::time::Instant::now();
        let e = ausfuehren_mit(d, eintrag.auftrag, Some((&g.buch, eintrag.generation)));
        if let Some(was) = was {
            crate::protokoll::zeile(|| {
                format!("arbeiter {was}: {}", crate::protokoll::ms(t.elapsed()))
            });
        }
        // Ist das Fenster schon weg, wird trotzdem weitergearbeitet: Speichern und
        // Export müssen auch dann auf die Platte.
        let _ = tx.send(e);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab"
    )]
    use super::*;

    fn bild(b: u32, h: u32) -> Miniatur {
        let rgba = (0..b * h)
            .flat_map(|i| {
                let [x, y, ..] = i.to_le_bytes();
                [x, y, 0, 255]
            })
            .collect();
        Miniatur {
            breite: b,
            hoehe: h,
            rgba,
        }
    }

    #[test]
    fn kacheln_decken_das_bild_lueckenlos_ab() {
        let g = kacheln(&bild(300, 130), 128).unwrap();
        assert_eq!(g.groesse, Vec2::new(300.0, 130.0));
        assert_eq!(g.kacheln.len(), 3 * 2);
        let flaeche: usize = g.kacheln.iter().map(|(_, k)| k.width() * k.height()).sum();
        assert_eq!(flaeche, 300 * 130);
        let (u, letzte) = g.kacheln.last().unwrap();
        assert_eq!(*u, Vec2::new(256.0, 128.0));
        assert_eq!(letzte.size, [44, 2]);
        // Pixel (256, 128) des Quellbilds ist das erste der letzten Kachel.
        let i = (128 * 300 + 256u32).to_le_bytes();
        assert_eq!(letzte.pixels[0], egui::Color32::from_rgb(i[0], i[1], 0));
    }

    #[test]
    fn unstimmige_bilddaten_sind_ein_fehler_kein_absturz() {
        let mut m = bild(4, 4);
        m.rgba.pop();
        assert!(farbbild(&m).is_err());
        assert!(kacheln(&m, 64).is_err());
    }

    #[test]
    fn sofort_modus_liefert_in_reihenfolge() {
        let d = Dienste {
            schaerfe: Arc::new(|p| Ok(if p.ends_with("a") { 0.25 } else { 0.5 })),
            ..Dienste::default()
        };
        let mut a = Arbeiter::sofort(d);
        a.einreihen(Auftrag::Schaerfe { pfad: "a".into() });
        a.einreihen(Auftrag::Schaerfe { pfad: "b".into() });
        assert_eq!(a.offen(), 2);
        let werte: Vec<f32> = std::iter::from_fn(|| a.abholen())
            .map(|e| match e {
                Ereignis::Schaerfe { ergebnis, .. } => ergebnis.unwrap(),
                _ => f32::NAN,
            })
            .collect();
        assert_eq!(werte, [0.25, 0.5]);
        assert_eq!(a.offen(), 0);
    }

    /// Wie die Quellbildliste einreiht: je Zeile Miniatur, dann Schärfe. Abgearbeitet
    /// werden erst alle Miniaturen, dann die Schärfe; Vorrangiges kommt davor.
    #[test]
    fn miniaturen_vor_schaerfe_vorrang_vor_allem() {
        let mut s = Schlange {
            vorrang: VecDeque::new(),
            rest: VecDeque::new(),
            schaerfe: VecDeque::new(),
            ende: false,
        };
        let mut rein = |a: Auftrag| {
            let e = Eintrag {
                auftrag: a,
                generation: 0,
            };
            if e.auftrag.vorrang() {
                s.vorrang.push_back(e);
            } else if e.auftrag.zuletzt() {
                s.schaerfe.push_back(e);
            } else {
                s.rest.push_back(e);
            }
        };
        for p in ["a", "b", "c"] {
            rein(Auftrag::Miniatur {
                pfad: p.into(),
                kante: 128,
            });
            rein(Auftrag::Schaerfe { pfad: p.into() });
        }
        rein(Auftrag::Grossbild {
            pfad: "a".into(),
            kachelkante: 2048,
        });
        let folge: Vec<String> = std::iter::from_fn(|| s.naechster())
            .map(|e| e.auftrag.beschreibung())
            .collect();
        assert_eq!(
            folge,
            [
                "grossbild a",
                "miniatur a (128 px)",
                "miniatur b (128 px)",
                "miniatur c (128 px)",
                "schaerfe a",
                "schaerfe b",
                "schaerfe c"
            ]
        );
    }

    #[test]
    fn threads_liefern_ergebnis_und_wecken() {
        let d = Dienste {
            schaerfe: Arc::new(|_| Ok(0.75)),
            ..Dienste::default()
        };
        let ctx = egui::Context::default();
        let mut a = Arbeiter::threads(d, &ctx);
        a.einreihen(Auftrag::Schaerfe { pfad: "x".into() });
        let start = std::time::Instant::now();
        let e = loop {
            if let Some(e) = a.abholen() {
                break e;
            }
            assert!(start.elapsed().as_secs() < 10, "Arbeiter antwortet nicht");
            std::thread::yield_now();
        };
        assert!(matches!(e, Ereignis::Schaerfe { ergebnis: Ok(v), .. } if (v - 0.75).abs() < 1e-6));
    }

    /// Schranke, an der Großbild-Aufträge warten, bis der Test sie freigibt.
    #[derive(Clone, Default)]
    struct Schranke(Arc<(Mutex<(bool, usize)>, Condvar)>);

    impl Schranke {
        fn warten(&self) {
            let (m, c) = &*self.0;
            let mut z = m.lock().unwrap();
            z.1 += 1;
            c.notify_all();
            while !z.0 {
                z = c.wait(z).unwrap();
            }
        }
        /// Wartet, bis `n` Aufträge an der Schranke stehen.
        fn bis_wartend(&self, n: usize) {
            let (m, c) = &*self.0;
            let mut z = m.lock().unwrap();
            while z.1 < n {
                z = c.wait(z).unwrap();
            }
        }
        fn oeffnen(&self) {
            let (m, c) = &*self.0;
            m.lock().unwrap().0 = true;
            c.notify_all();
        }
    }

    /// Alle Threads hängen in einem Großbild; Speicher- und Exportaufrufe werden notiert.
    struct Aufbau {
        schranke: Schranke,
        gespeichert: Arc<Mutex<Vec<(PathBuf, u32)>>>,
        exportiert: Arc<Mutex<Vec<PathBuf>>>,
        miniaturen: Arc<Mutex<Vec<PathBuf>>>,
        arbeiter: Arbeiter,
    }

    fn aufbau() -> Aufbau {
        let schranke = Schranke::default();
        let gespeichert = Arc::new(Mutex::new(Vec::new()));
        let exportiert = Arc::new(Mutex::new(Vec::new()));
        let miniaturen = Arc::new(Mutex::new(Vec::new()));
        let (sch, ges, exp, min) = (
            schranke.clone(),
            gespeichert.clone(),
            exportiert.clone(),
            miniaturen.clone(),
        );
        let (min_voll, sch_voll) = (min.clone(), sch.clone());
        let d = Dienste {
            miniatur: Arc::new(move |p, _| {
                min.lock().unwrap().push(p.to_owned());
                if p.starts_with("/gross") {
                    sch.warten();
                }
                Ok(bild(2, 2))
            }),
            vollbild: Arc::new(move |p| {
                min_voll.lock().unwrap().push(p.to_owned());
                if p.starts_with("/gross") {
                    sch_voll.warten();
                }
                Ok(bild(2, 2))
            }),
            schaerfe: Arc::new(|_| Ok(0.5)),
            sitzung_speichern: Arc::new(move |s| {
                // Langsames Schreiben macht gleichzeitiges Schreiben sichtbar.
                std::thread::sleep(std::time::Duration::from_millis(5));
                ges.lock()
                    .unwrap()
                    .push((s.arbeitsordner.clone(), s.einstellungen.regler.radius));
                Ok(())
            }),
            export: Arc::new(move |_, _, z| {
                exp.lock().unwrap().push(z.to_owned());
                Ok(z.to_owned())
            }),
        };
        let mut arbeiter = Arbeiter::threads(d, &egui::Context::default());
        for i in 0..ARBEITER {
            arbeiter.einreihen(Auftrag::Grossbild {
                pfad: format!("/gross/{i}").into(),
                kachelkante: 64,
            });
        }
        schranke.bis_wartend(ARBEITER);
        Aufbau {
            schranke,
            gespeichert,
            exportiert,
            miniaturen,
            arbeiter,
        }
    }

    fn stand(ordner: &str, radius: u32) -> Auftrag {
        let mut s = Sitzung {
            ordner: ordner.into(),
            arbeitsordner: format!("{ordner}/.fokusstapel-studio").into(),
            quellen: Vec::new(),
            einstellungen: studio_kern::sitzung::Einstellungen::default(),
            ergebnisse: Vec::new(),
        };
        s.einstellungen.regler.radius = radius;
        Auftrag::SitzungSpeichern(Box::new(s))
    }

    fn leeren(a: &mut Arbeiter) {
        let start = std::time::Instant::now();
        while a.offen() > 0 {
            let _ = a.abholen();
            assert!(start.elapsed().as_secs() < 10, "Arbeiter wird nicht fertig");
            std::thread::yield_now();
        }
    }

    #[test]
    fn neuerer_sitzungsstand_gewinnt_und_alter_wartender_entfaellt() {
        let mut t = aufbau();
        // Reihenfolge, die früher den alten Stand zuletzt schrieb: S1, dann
        // Großbilder (vorrangig), dann S2.
        t.arbeiter.einreihen(stand("/a", 1));
        t.arbeiter.einreihen(Auftrag::Grossbild {
            pfad: "/weiter".into(),
            kachelkante: 64,
        });
        t.arbeiter.einreihen(stand("/b", 7));
        t.arbeiter.einreihen(stand("/a", 2));
        // Wartender Stand 1 von /a ist überholt und wird nicht mehr abgeholt.
        assert_eq!(t.arbeiter.offen(), ARBEITER + 3);
        t.schranke.oeffnen();
        leeren(&mut t.arbeiter);
        let g = t.gespeichert.lock().unwrap().clone();
        let a: Vec<u32> = g
            .iter()
            .filter(|(o, _)| o.starts_with("/a"))
            .map(|(_, r)| *r)
            .collect();
        assert_eq!(a, [2], "nur der neueste Stand von /a");
        // Ein Stand von /b macht den von /a nicht alt: beide Sitzungen bekommen ihren.
        assert!(g.iter().any(|(o, r)| o.starts_with("/b") && *r == 7));
    }

    #[test]
    fn laufender_alter_stand_ueberschreibt_den_neueren_nicht() {
        let schranke = Schranke::default();
        let reihenfolge = Arc::new(Mutex::new(Vec::new()));
        let (sch, rf) = (schranke.clone(), reihenfolge.clone());
        let d = Dienste {
            sitzung_speichern: Arc::new(move |s| {
                // Stand 1 hängt beim Schreiben, bis Stand 2 eingereiht ist.
                if s.einstellungen.regler.radius == 1 {
                    sch.warten();
                }
                rf.lock().unwrap().push(s.einstellungen.regler.radius);
                Ok(())
            }),
            ..Dienste::default()
        };
        let mut a = Arbeiter::threads(d, &egui::Context::default());
        a.einreihen(stand("/a", 1));
        schranke.bis_wartend(1);
        a.einreihen(stand("/a", 2));
        // Ein zweiter Thread darf Stand 2 nicht neben Stand 1 schreiben.
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(reihenfolge.lock().unwrap().is_empty());
        schranke.oeffnen();
        leeren(&mut a);
        assert_eq!(*reihenfolge.lock().unwrap(), [1, 2]);
    }

    #[test]
    fn beenden_verwirft_laden_aber_schreibt_speichern_und_export() {
        let mut t = aufbau();
        t.arbeiter.einreihen(Auftrag::Miniatur {
            pfad: "/klein".into(),
            kante: 2,
        });
        t.arbeiter.einreihen(stand("/a", 3));
        t.arbeiter.einreihen(Auftrag::Export {
            ergebnis: Box::new(Ergebnis {
                nummer: 1,
                einstellungen: studio_kern::sitzung::Einstellungen::default(),
                quellen: Vec::new(),
                ordner: PathBuf::new(),
                bild: PathBuf::new(),
                vorschau: PathBuf::new(),
                tiefenkarte: None,
                dauer_s: 0.0,
                erstellt: 0,
                favorit: false,
                retuschiert: false,
                hinweise: Vec::new(),
            }),
            format: Format::Png16,
            ziel: "/ziel.png".into(),
        });
        let s = t.schranke.clone();
        let oeffner = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.oeffnen();
        });
        t.arbeiter.beenden();
        oeffner.join().unwrap();
        assert_eq!(*t.exportiert.lock().unwrap(), [PathBuf::from("/ziel.png")]);
        assert_eq!(t.gespeichert.lock().unwrap().len(), 1);
        assert!(
            !t.miniaturen
                .lock()
                .unwrap()
                .contains(&PathBuf::from("/klein")),
            "Laden wird beim Beenden verworfen"
        );
        // Nach dem Beenden läuft ein Auftrag sofort, statt verloren zu gehen.
        t.arbeiter.einreihen(stand("/a", 4));
        assert_eq!(t.gespeichert.lock().unwrap().len(), 2);
        t.arbeiter.beenden();
    }

    #[test]
    fn verdraengtes_grossbild_wird_nicht_mehr_dekodiert() {
        let mut t = aufbau();
        t.arbeiter.einreihen(Auftrag::Grossbild {
            pfad: "/weg".into(),
            kachelkante: 64,
        });
        assert_eq!(t.arbeiter.offen(), ARBEITER + 1);
        t.arbeiter.grossbild_verwerfen(Path::new("/weg"));
        assert_eq!(t.arbeiter.offen(), ARBEITER);
        t.schranke.oeffnen();
        leeren(&mut t.arbeiter);
        assert!(!t
            .miniaturen
            .lock()
            .unwrap()
            .contains(&PathBuf::from("/weg")));
    }

    #[test]
    fn verzeichnis_listet_ordner_ohne_versteckte_und_zaehlt_bilder() {
        let o = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp/studio-app-verzeichnis")
            .join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&o);
        for d in ["b-reihe", "a-reihe", ".versteckt"] {
            std::fs::create_dir_all(o.join(d)).unwrap();
        }
        for f in ["x.JPG", "y.cr3", "notiz.txt"] {
            std::fs::write(o.join(f), b"").unwrap();
        }
        let v = verzeichnis(&o).unwrap();
        assert_eq!(v.ordner, [o.join("a-reihe"), o.join("b-reihe")]);
        assert_eq!(v.bilder, 2);
        assert!(verzeichnis(&o.join("fehlt")).is_err());
        let _ = std::fs::remove_dir_all(&o);
    }
}
