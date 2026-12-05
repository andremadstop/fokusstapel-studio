//! Retusche-Pinsel: malt Bereiche aus einer Quelle (ausgerichtetes Quellbild oder anderes
//! Ergebnis) in das aktive Ergebnis. Nicht zerstörend, mit Rückgängig/Wiederholen.
//!
//! # Modell
//! - **Grundbild**: `stapel.tiff` des Ergebnisses, wird nie verändert.
//! - **Ebene**: das retuschierte Bild (16 Bit RGB) und eine Maske (16 Bit, Deckung der
//!   Retusche je Pixel, 0 = Grundbild).
//! - **Striche**: Liste aus Quelle, Punkten, Größe und Härte. Ein Strich deckt jedes Pixel
//!   mit `a = Abfall(kleinster Abstand der Pixelmitte zum Linienzug)` und mischt
//!   `neu = alt + (Quelle − alt) · a` einmal je Strich; überlappende Tupfer desselben
//!   Strichs dunkeln also nicht nach. Härte 1 kopiert die Pixel im Kreis exakt.
//! - **Rückgängig** rechnet nur die Kacheln ([`KACHEL`] Pixel Kante) neu, die der
//!   zurückgenommene Strich berührt: Grundbild und alle übrigen Striche, die diese Kacheln
//!   berühren, in derselben Reihenfolge. Die Rechnung ist ganzzahlig und je Pixel
//!   unabhängig vom Ausschnitt, darum ist das Ergebnis bitgenau derselbe Stand wie vor dem
//!   Strich. Gespeichert werden nur die Striche selbst (wenige Byte je Punkt), keine
//!   Bildkopien; die Zahl der Schritte ist nicht begrenzt. Der Aufwand je Strich ist die
//!   Fläche seiner Strecken (wie beim Malen), verteilt auf mehrere Threads.
//! - **Zweitpuffer zum Speichern**: Eine feste zusätzliche Kopie von Ebene und Maske, die
//!   [`Retusche::speicherstand_geteilt`] an den Schreibthread weitergibt; abgeglichen
//!   werden nur die seit dem letzten Speicherstand veränderten Kacheln. Sie wächst nicht
//!   mit den Schritten.
//! - **Quellen im Speicher**: Der Zwischenspeicher hält höchstens
//!   [`QUELLEN_IM_SPEICHER`] Quellen. Ein Rückgängig braucht kurzzeitig jede Quelle, deren
//!   Striche die betroffenen Kacheln berühren, zugleich (je eine Ergebnisgröße); nicht
//!   zwischengespeicherte liest es aus [`QUELLEN`].
//!
//! # Dateien im Ergebnisordner
//! - [`crate::export::RETUSCHE_ERGEBNIS`] (`retusche/ergebnis.tiff`, 16 Bit RGB): das
//!   retuschierte Bild, das der Export vorrangig nimmt.
//! - [`MASKE`] (`retusche/maske.png`, 16 Bit Grau) und [`STRICHE`] (`retusche/striche.json`).
//! - [`QUELLEN`] (`retusche/quellen/`): ausgerichtete Quellbilder (`quelle-<iii>.tiff`,
//!   Index in `Ergebnis::quellen`, ab 0) und Momentaufnahmen anderer Ergebnisse
//!   (`ergebnis-<nnn>.tiff`). Beides wird beim ersten Gebrauch angelegt.
use crate::{export::RETUSCHE_ERGEBNIS, render, sitzung::Ergebnis, KernFehler};
use image::{ImageBuffer, Luma, Rgb};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

/// Unterordner der Retusche im Ergebnisordner.
pub const ORDNER: &str = "retusche";
/// Liste der Striche.
pub const STRICHE: &str = "retusche/striche.json";
/// Maske der Ebene (16 Bit Grau).
pub const MASKE: &str = "retusche/maske.png";
/// Zwischenspeicher der Quellen in Ergebnisgeometrie.
pub const QUELLEN: &str = "retusche/quellen";
/// So viele Rückgängig-Schritte sind mindestens zugesagt (tatsächlich unbegrenzt).
pub const SCHRITTE_MIN: usize = 50;
/// Quellen, die der Zwischenspeicher höchstens hält; der Rest liegt in [`QUELLEN`]. Während
/// eines Rückgängig können kurzzeitig mehr im Speicher sein (siehe Modulkopf).
pub const QUELLEN_IM_SPEICHER: usize = 4;
/// Bereich der Pinselgröße (Durchmesser in Bildpixeln).
pub const GROESSE: std::ops::RangeInclusive<f32> = 1.0..=4000.0;
/// Format von `striche.json`.
const VERSION: u32 = 1;
/// Kachelkante der Sicherung eines offenen Strichs und des Nachrechnens.
pub const KACHEL: usize = 64;
const VOLL: u64 = 65535;

/// 16-Bit-RGB-Bild, Kanäle verschränkt (`rgb.len() == 3 · breite · hoehe`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bild16 {
    pub breite: usize,
    pub hoehe: usize,
    pub rgb: Vec<u16>,
}

impl Bild16 {
    /// Einfarbiges Bild.
    #[must_use]
    pub fn neu(breite: usize, hoehe: usize, farbe: [u16; 3]) -> Self {
        let mut rgb = Vec::with_capacity(breite * hoehe * 3);
        for _ in 0..breite * hoehe {
            rgb.extend_from_slice(&farbe);
        }
        Self { breite, hoehe, rgb }
    }

    /// Liest ein Bild beliebigen Formats als 16-Bit-RGB.
    ///
    /// # Errors
    /// Datei fehlt oder ist kein lesbares Bild.
    pub fn laden(pfad: &Path) -> Result<Self, KernFehler> {
        let fehler =
            |t: String| KernFehler::Eingabe(format!("{} nicht lesbar: {t}", pfad.display()));
        // Einheitliche Grenzen der Engine (`reihe::bild_grenzen`, 400 MP): Große Stapel
        // überschreiten die Standardgrenze von 512 MiB, ganz ohne Grenze liest es aber nicht.
        let b = fokus_stapler::reihe::bildleser(pfad)
            .map_err(|e| fehler(e.to_string()))?
            .decode()
            .map_err(|e| fehler(e.to_string()))?
            .into_rgb16();
        Ok(Self {
            breite: b.width() as usize,
            hoehe: b.height() as usize,
            rgb: b.into_raw(),
        })
    }

    /// Schreibt das Bild als 16-Bit-TIFF, atomar (temporäre Datei, dann Umbenennen).
    ///
    /// # Errors
    /// Maße zu groß oder Schreibfehler.
    pub fn speichern_tiff(&self, pfad: &Path) -> Result<(), KernFehler> {
        let (b, h) = masse_u32(self.breite, self.hoehe)?;
        let puffer: ImageBuffer<Rgb<u16>, &[u16]> = ImageBuffer::from_raw(b, h, &self.rgb[..])
            .ok_or_else(|| KernFehler::Eingabe("Bilddaten unstimmig".into()))?;
        atomar_schreiben(pfad, |tmp| {
            puffer
                .save_with_format(tmp, image::ImageFormat::Tiff)
                .map_err(|e| KernFehler::Eingabe(format!("TIFF nicht schreibbar: {e}")))
        })
    }

    /// Pixel `(x, y)`.
    #[must_use]
    pub fn pixel(&self, x: usize, y: usize) -> [u16; 3] {
        let i = (y * self.breite + x) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// Speicherbedarf der Pixel in Byte.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.rgb.len() * 2
    }
}

fn masse_u32(b: usize, h: usize) -> Result<(u32, u32), KernFehler> {
    match (u32::try_from(b), u32::try_from(h)) {
        (Ok(b), Ok(h)) => Ok((b, h)),
        _ => Err(KernFehler::Eingabe("Bild zu groß".into())),
    }
}

/// Stellt sicher, dass `ordner` existiert. Angelegt werden höchstens die eigenen
/// Unterordner `retusche/` und `retusche/quellen/`; alles darüber (der Ergebnisordner)
/// muss schon da sein. Sonst könnte ein spätes Speichern einen eben gelöschten
/// Ergebnisordner wieder anlegen.
fn ordner_sicher(ordner: &Path) -> Result<(), KernFehler> {
    if ordner.is_dir() {
        return Ok(());
    }
    let eigener = ordner
        .file_name()
        .is_some_and(|n| n == ORDNER || n == "quellen");
    match ordner.parent() {
        Some(oben) if eigener => ordner_sicher(oben)?,
        _ => {
            return Err(KernFehler::Eingabe(format!(
                "Ergebnisordner fehlt: {}",
                ordner.display()
            )))
        }
    }
    match fs::create_dir(ordner) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Schreibt über eine temporäre Datei im selben Ordner und benennt dann um. Vor dem
/// Umbenennen kommt die Datei per `fsync` auf die Platte, danach der Ordner (wie
/// `Sitzung::speichern`): Nicht jedes Dateisystem (etwa XFS) schreibt beim Umbenennen über
/// eine vorhandene Datei deren Daten vorher heraus; nach einem Stromausfall könnte sonst
/// eine leere neue Datei die vorige Fassung ersetzt haben.
fn atomar_schreiben(
    ziel: &Path,
    schreiben: impl FnOnce(&Path) -> Result<(), KernFehler>,
) -> Result<(), KernFehler> {
    static ZAEHLER: AtomicU64 = AtomicU64::new(0);
    let ordner = ziel
        .parent()
        .ok_or_else(|| KernFehler::Eingabe("Ziel ohne Ordner".into()))?;
    ordner_sicher(ordner)?;
    let name = ziel
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let tmp = ordner.join(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        ZAEHLER.fetch_add(1, Ordering::Relaxed)
    ));
    let r = schreiben(&tmp)
        .and_then(|()| fs::File::open(&tmp)?.sync_all().map_err(KernFehler::from))
        .and_then(|()| fs::rename(&tmp, ziel).map_err(KernFehler::from));
    if r.is_err() {
        // Halbe Datei wegräumen; der eigentliche Fehler wird zurückgegeben.
        let _ = fs::remove_file(&tmp);
    } else if let Ok(o) = fs::File::open(ordner) {
        // Verzeichniseintrag dauerhaft machen; manche Dateisysteme (Netz, FUSE) lehnen
        // fsync auf Ordnern ab, das macht das Schreiben nicht ungültig.
        let _ = o.sync_all();
    }
    r
}

/// Woher ein Strich malt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "lowercase")]
pub enum Quelle {
    /// Quellbild mit Index in `Ergebnis::quellen` (ab 0), ausgerichtet in Ergebnisgröße.
    Quellbild { index: usize },
    /// Anderes Ergebnis derselben Sitzung (Momentaufnahme beim ersten Gebrauch).
    Ergebnis { nummer: u32 },
}

impl Quelle {
    /// Dateiname im Zwischenspeicher [`QUELLEN`].
    #[must_use]
    pub fn dateiname(self) -> String {
        match self {
            Self::Quellbild { index } => format!("quelle-{index:03}.tiff"),
            Self::Ergebnis { nummer } => format!("ergebnis-{nummer:03}.tiff"),
        }
    }
}

/// Pinseleinstellung.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pinsel {
    /// Durchmesser in Bildpixeln.
    pub groesse: f32,
    /// 1 = harte Kante, 0 = weich bis zur Mitte.
    pub haerte: f32,
}

impl Default for Pinsel {
    fn default() -> Self {
        Self {
            groesse: 60.0,
            haerte: 0.5,
        }
    }
}

impl Pinsel {
    /// Prüft Größe und Härte.
    ///
    /// # Errors
    /// Größe außerhalb [`GROESSE`] oder Härte außerhalb 0..=1.
    pub fn pruefen(&self) -> Result<(), KernFehler> {
        if !GROESSE.contains(&self.groesse) || !(0.0..=1.0).contains(&self.haerte) {
            return Err(KernFehler::Eingabe(format!(
                "Pinsel: Größe {} bis {} Pixel, Härte 0 bis 1",
                GROESSE.start(),
                GROESSE.end()
            )));
        }
        Ok(())
    }
}

/// Ein Pinselstrich. Punkte in Bildpixeln; Pixel `(x, y)` hat seine Mitte bei
/// `(x + 0,5, y + 0,5)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Strich {
    pub quelle: Quelle,
    pub groesse: f32,
    pub haerte: f32,
    pub punkte: Vec<[f32; 2]>,
}

impl Strich {
    fn pinsel(&self) -> Pinsel {
        Pinsel {
            groesse: self.groesse,
            haerte: self.haerte,
        }
    }

    /// Strecken des Linienzugs. Die erste ist immer der Anfangspunkt allein, damit der
    /// offene Strich und das Nachrechnen dieselben Strecken sehen.
    fn strecken(&self) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
        let erster = self.punkte.first().map(|p| (*p, *p));
        erster
            .into_iter()
            .chain(self.punkte.windows(2).map(|w| (w[0], w[1])))
    }
}

/// Pixelrechteck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rechteck {
    pub x: usize,
    pub y: usize,
    pub breite: usize,
    pub hoehe: usize,
}

impl Rechteck {
    /// Kleinstes Rechteck um beide.
    #[must_use]
    pub fn vereinigt(self, o: Self) -> Self {
        if self.leer() {
            return o;
        }
        if o.leer() {
            return self;
        }
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        let x1 = (self.x + self.breite).max(o.x + o.breite);
        let y1 = (self.y + self.hoehe).max(o.y + o.hoehe);
        Self {
            x,
            y,
            breite: x1 - x,
            hoehe: y1 - y,
        }
    }

    /// Schnittmenge (leer, wenn keine).
    #[must_use]
    pub fn geschnitten(self, o: Self) -> Self {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let x1 = (self.x + self.breite).min(o.x + o.breite);
        let y1 = (self.y + self.hoehe).min(o.y + o.hoehe);
        if x1 <= x || y1 <= y {
            return Self::LEER;
        }
        Self {
            x,
            y,
            breite: x1 - x,
            hoehe: y1 - y,
        }
    }

    /// Kein Pixel.
    #[must_use]
    pub fn leer(self) -> bool {
        self.breite == 0 || self.hoehe == 0
    }

    pub const LEER: Self = Self {
        x: 0,
        y: 0,
        breite: 0,
        hoehe: 0,
    };
}

// ------------------------------------------------------------------ Pinselrechnung

/// Abstand von `p` zur Strecke `a`–`b`.
fn abstand(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (a[0] + t * dx, a[1] + t * dy);
    ((p[0] - cx) * (p[0] - cx) + (p[1] - cy) * (p[1] - cy)).sqrt()
}

/// Deckung 0..=65535 im Abstand `d` von der Pinselmitte. Härte h: voll bis `r·h`, dann
/// weicher Abfall (smoothstep) bis `r`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Wert ist auf 0..=65535 begrenzt"
)]
fn deckung(d: f32, pinsel: Pinsel) -> u16 {
    let r = pinsel.groesse / 2.0;
    let innen = r * pinsel.haerte;
    if d <= innen {
        return u16::MAX;
    }
    if d >= r {
        return 0;
    }
    let t = (r - d) / (r - innen);
    let s = t * t * (3.0 - 2.0 * t);
    (s * 65535.0).round().clamp(0.0, 65535.0) as u16
}

/// Pixel, die eine Strecke berühren kann (begrenzt auf das Bild).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "Bildkoordinaten, auf 0..Bildmaß begrenzt"
)]
fn huelle(a: [f32; 2], b: [f32; 2], p: Pinsel, breite: usize, hoehe: usize) -> Rechteck {
    let r = p.groesse / 2.0 + 1.0;
    let x0 = (a[0].min(b[0]) - r).floor().max(0.0);
    let y0 = (a[1].min(b[1]) - r).floor().max(0.0);
    let x1 = (a[0].max(b[0]) + r).ceil().min(breite as f32);
    let y1 = (a[1].max(b[1]) + r).ceil().min(hoehe as f32);
    if !(x1 > x0 && y1 > y0) {
        return Rechteck::LEER;
    }
    Rechteck {
        x: x0 as usize,
        y: y0 as usize,
        breite: x1 as usize - x0 as usize,
        hoehe: y1 as usize - y0 as usize,
    }
}

#[expect(clippy::cast_precision_loss, reason = "Pixelkoordinaten unter 2^24")]
fn mitte(x: usize, y: usize) -> [f32; 2] {
    [x as f32 + 0.5, y as f32 + 0.5]
}

#[expect(clippy::cast_possible_truncation, reason = "Ergebnis ≤ 65535")]
fn mischen(alt: u16, neu: u16, a: u16) -> u16 {
    let a = u64::from(a);
    ((u64::from(alt) * (VOLL - a) + u64::from(neu) * a + VOLL / 2) / VOLL) as u16
}

#[expect(clippy::cast_possible_truncation, reason = "Ergebnis ≤ 65535")]
fn maske_mischen(m: u16, a: u16) -> u16 {
    let m64 = u64::from(m);
    (m64 + ((VOLL - m64) * u64::from(a) + VOLL / 2) / VOLL) as u16
}

fn huelle_strich(s: &Strich, breite: usize, hoehe: usize) -> Rechteck {
    s.strecken().fold(Rechteck::LEER, |r, (a, b)| {
        r.vereinigt(huelle(a, b, s.pinsel(), breite, hoehe))
    })
}

/// Auswahl von Kacheln (Kante [`KACHEL`]) im Bildraster.
struct Kachelwahl {
    /// Kacheln je Zeile und Spalte.
    spalten: usize,
    zeilen: usize,
    an: Vec<bool>,
}

impl Kachelwahl {
    fn leer(breite: usize, hoehe: usize) -> Self {
        let spalten = breite.div_ceil(KACHEL);
        let zeilen = hoehe.div_ceil(KACHEL);
        Self {
            spalten,
            zeilen,
            an: vec![false; spalten * zeilen],
        }
    }

    /// Kachelbereich `(kx0..kx1, ky0..ky1)`, den ein Pixelrechteck berührt.
    fn spanne(r: Rechteck) -> (usize, usize, usize, usize) {
        (
            r.x / KACHEL,
            (r.x + r.breite).div_ceil(KACHEL),
            r.y / KACHEL,
            (r.y + r.hoehe).div_ceil(KACHEL),
        )
    }

    /// Alle Kacheln, die die Strecken des Strichs berühren können.
    fn fuer_strich(s: &Strich, breite: usize, hoehe: usize) -> Self {
        let mut w = Self::leer(breite, hoehe);
        for (a, b) in s.strecken() {
            let r = huelle(a, b, s.pinsel(), breite, hoehe);
            if r.leer() {
                continue;
            }
            let (kx0, kx1, ky0, ky1) = Self::spanne(r);
            for ky in ky0..ky1 {
                w.an[ky * w.spalten + kx0..ky * w.spalten + kx1].fill(true);
            }
        }
        w
    }

    fn rechteck_beruehrt(&self, r: Rechteck) -> bool {
        if r.leer() {
            return false;
        }
        let (kx0, kx1, ky0, ky1) = Self::spanne(r);
        (ky0..ky1)
            .any(|ky| self.an[ky * self.spalten + kx0..ky * self.spalten + kx1].contains(&true))
    }

    fn strich_beruehrt(&self, s: &Strich, breite: usize, hoehe: usize) -> bool {
        s.strecken()
            .any(|(a, b)| self.rechteck_beruehrt(huelle(a, b, s.pinsel(), breite, hoehe)))
    }

    /// Pixelrechteck um alle gewählten Kacheln (für das Neuladen der Anzeige).
    fn huelle(&self, breite: usize, hoehe: usize) -> Rechteck {
        let mut r = Rechteck::LEER;
        for ky in 0..self.zeilen {
            for kx in 0..self.spalten {
                if self.an[ky * self.spalten + kx] {
                    r = r.vereinigt(kachel_rechteck(kx, ky, breite, hoehe));
                }
            }
        }
        r
    }
}

fn kachel_rechteck(kx: usize, ky: usize, breite: usize, hoehe: usize) -> Rechteck {
    Rechteck {
        x: kx * KACHEL,
        y: ky * KACHEL,
        breite: KACHEL.min(breite - kx * KACHEL),
        hoehe: KACHEL.min(hoehe - ky * KACHEL),
    }
}

/// Eine Kachelzeile: Nummer, Bildzeilen (RGB) und Maskenzeilen.
type Band<'a> = (usize, &'a mut [u16], &'a mut [u16]);

/// Verteilt die Kachelzeilen auf Threads; jede Zeile gehört genau einem.
fn baender_verteilen<'a>(
    bild: &'a mut Bild16,
    maske: &'a mut [u16],
    nimm: impl Fn(usize) -> bool,
    arbeit: impl Fn(Band<'_>) + Sync,
) {
    let breite = bild.breite;
    let baender: Vec<Band<'a>> = bild
        .rgb
        .chunks_mut(KACHEL * breite * 3)
        .zip(maske.chunks_mut(KACHEL * breite))
        .enumerate()
        .filter(|(ky, _)| nimm(*ky))
        .map(|(ky, (rgb, m))| (ky, rgb, m))
        .collect();
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, 16)
        .min(baender.len());
    if threads <= 1 {
        baender.into_iter().for_each(&arbeit);
        return;
    }
    // Reihum verteilt, damit lange Striche nicht alle Arbeit in einem Thread landen.
    let mut je_thread: Vec<Vec<Band<'a>>> = (0..threads).map(|_| Vec::new()).collect();
    for (i, b) in baender.into_iter().enumerate() {
        je_thread[i % threads].push(b);
    }
    let arbeit = &arbeit;
    std::thread::scope(|scope| {
        for teil in je_thread {
            scope.spawn(move || teil.into_iter().for_each(arbeit));
        }
    });
}

/// Wendet einen ganzen Strich in den gewählten Kacheln an. Je Strecke werden nur die
/// Pixel ihrer Hülle besucht; die Deckung je Pixel ist das Maximum über die Strecken
/// (genau wie beim Malen), gemischt wird einmal je Pixel.
fn anwenden(bild: &mut Bild16, maske: &mut [u16], s: &Strich, quelle: &Bild16, wahl: &Kachelwahl) {
    let (breite, hoehe) = (bild.breite, bild.hoehe);
    let pinsel = s.pinsel();
    let strecken: Vec<_> = s
        .strecken()
        .map(|(von, bis)| (von, bis, huelle(von, bis, pinsel, breite, hoehe)))
        .filter(|(_, _, r)| wahl.rechteck_beruehrt(*r))
        .collect();
    if strecken.is_empty() {
        return;
    }
    let band_beruehrt = |ky: usize| {
        let (y0, y1) = (ky * KACHEL, ((ky + 1) * KACHEL).min(hoehe));
        strecken
            .iter()
            .any(|(_, _, r)| r.y < y1 && r.y + r.hoehe > y0)
    };
    baender_verteilen(bild, maske, band_beruehrt, |(ky, rgb, m)| {
        let mut deckung_kachel = vec![0u16; KACHEL * KACHEL];
        let y0 = ky * KACHEL;
        for kx in 0..wahl.spalten {
            if !wahl.an[ky * wahl.spalten + kx] {
                continue;
            }
            let kachel = kachel_rechteck(kx, ky, breite, hoehe);
            let mut getroffen = false;
            deckung_kachel.fill(0);
            for (von, bis, r) in &strecken {
                let t = r.geschnitten(kachel);
                if t.leer() {
                    continue;
                }
                getroffen = true;
                for y in t.y..t.y + t.hoehe {
                    for x in t.x..t.x + t.breite {
                        let d = deckung(abstand(mitte(x, y), *von, *bis), pinsel);
                        let j = (y - kachel.y) * KACHEL + (x - kachel.x);
                        if d > deckung_kachel[j] {
                            deckung_kachel[j] = d;
                        }
                    }
                }
            }
            if !getroffen {
                continue;
            }
            for y in kachel.y..kachel.y + kachel.hoehe {
                for x in kachel.x..kachel.x + kachel.breite {
                    let a = deckung_kachel[(y - kachel.y) * KACHEL + (x - kachel.x)];
                    if a == 0 {
                        continue;
                    }
                    let i = y * breite + x;
                    let lokal = (y - y0) * breite + x;
                    for c in 0..3 {
                        rgb[lokal * 3 + c] = mischen(rgb[lokal * 3 + c], quelle.rgb[i * 3 + c], a);
                    }
                    m[lokal] = maske_mischen(m[lokal], a);
                }
            }
        }
    });
}

/// Setzt die gewählten Kacheln auf das Grundbild und Maske 0 zurück.
fn zuruecksetzen(bild: &mut Bild16, maske: &mut [u16], grund: &Bild16, wahl: &Kachelwahl) {
    let (breite, hoehe) = (bild.breite, bild.hoehe);
    let nimm = |ky: usize| wahl.an[ky * wahl.spalten..(ky + 1) * wahl.spalten].contains(&true);
    baender_verteilen(bild, maske, nimm, |(ky, rgb, m)| {
        let y0 = ky * KACHEL;
        for kx in 0..wahl.spalten {
            if !wahl.an[ky * wahl.spalten + kx] {
                continue;
            }
            let k = kachel_rechteck(kx, ky, breite, hoehe);
            for y in k.y..k.y + k.hoehe {
                let lokal = (y - y0) * breite + k.x;
                let global = y * breite + k.x;
                rgb[lokal * 3..(lokal + k.breite) * 3]
                    .copy_from_slice(&grund.rgb[global * 3..(global + k.breite) * 3]);
                m[lokal..lokal + k.breite].fill(0);
            }
        }
    });
}

/// Ab dieser Hüllenfläche (Pixel) malt [`Retusche::strecke_malen`] auf mehreren Threads;
/// darunter kostet das Starten der Threads mehr, als es spart.
const PARALLEL_AB: usize = 256 * 256;

/// Halbe Diagonale einer Kachel: Liegt die Kachelmitte weiter als Pinselradius plus diese
/// von der Strecke entfernt, erreicht der Pinsel keinen ihrer Pixel.
#[expect(clippy::cast_precision_loss, reason = "kleine Konstante")]
const KACHEL_HALBE_DIAGONALE: f32 = KACHEL as f32 * std::f32::consts::FRAC_1_SQRT_2 + 1.0;

/// Eine Kachelzeile beim Malen: Bild- und Maskenzeilen, die Sicherungen der erreichbaren
/// Kacheln (Spalte, Sicherung) und die Hülle der veränderten Pixel.
struct Malband<'a> {
    ky: usize,
    rgb: &'a mut [u16],
    maske: &'a mut [u16],
    kacheln: Vec<(usize, Sicherung)>,
    veraendert: Rechteck,
}

/// Eine Strecke des offenen Strichs mit Pinsel und Hülle.
#[derive(Clone, Copy)]
struct Strecke {
    von: [f32; 2],
    bis: [f32; 2],
    pinsel: Pinsel,
    huelle: Rechteck,
}

/// Malt die Strecke in die Kacheln eines Bands (wie das frühere serielle Malen, Pixel für
/// Pixel gleich).
fn band_malen(
    band: &mut Malband<'_>,
    quelle: &Bild16,
    strecke: Strecke,
    breite: usize,
    hoehe: usize,
) {
    let y0 = band.ky * KACHEL;
    let mut veraendert = Rechteck::LEER;
    for (kx, kachel) in &mut band.kacheln {
        let rechteck = kachel_rechteck(*kx, band.ky, breite, hoehe);
        let schnitt = rechteck.geschnitten(strecke.huelle);
        let (mut x_min, mut x_max, mut y_min, mut y_max) = (usize::MAX, 0, usize::MAX, 0);
        for y in schnitt.y..schnitt.y + schnitt.hoehe {
            for x in schnitt.x..schnitt.x + schnitt.breite {
                let j = (y - rechteck.y) * rechteck.breite + (x - rechteck.x);
                // Schon voll gedeckt: keine Strecke kann mehr geben (spart im Inneren
                // eines Strichs die Abstandsrechnung).
                if kachel.deckung[j] == u16::MAX {
                    continue;
                }
                let deckt = deckung(
                    abstand(mitte(x, y), strecke.von, strecke.bis),
                    strecke.pinsel,
                );
                if deckt <= kachel.deckung[j] {
                    continue;
                }
                kachel.deckung[j] = deckt;
                let i = y * breite + x;
                let lokal = (y - y0) * breite + x;
                for c in 0..3 {
                    band.rgb[lokal * 3 + c] =
                        mischen(kachel.rgb[j * 3 + c], quelle.rgb[i * 3 + c], deckt);
                }
                band.maske[lokal] = maske_mischen(kachel.maske[j], deckt);
                x_min = x_min.min(x);
                x_max = x_max.max(x);
                y_min = y_min.min(y);
                y_max = y_max.max(y);
            }
        }
        if x_min <= x_max && y_min <= y_max {
            veraendert = veraendert.vereinigt(Rechteck {
                x: x_min,
                y: y_min,
                breite: x_max - x_min + 1,
                hoehe: y_max - y_min + 1,
            });
        }
    }
    band.veraendert = veraendert;
}

#[expect(clippy::cast_precision_loss, reason = "Pixelkoordinaten unter 2^24")]
fn kachelmitte(k: Rechteck) -> [f32; 2] {
    [
        k.x as f32 + k.breite as f32 / 2.0,
        k.y as f32 + k.hoehe as f32 / 2.0,
    ]
}

/// Sicherung einer Kachel vor dem offenen Strich und dessen bisherige Deckung.
struct Sicherung {
    rgb: Vec<u16>,
    maske: Vec<u16>,
    deckung: Vec<u16>,
}

struct OffenerStrich {
    strich: Strich,
    quelle: Arc<Bild16>,
    kacheln: HashMap<(usize, usize), Sicherung>,
}

/// Datei `striche.json`. Die Prüfsummen verbinden die Strichliste mit Ebene und Maske:
/// Die drei Dateien werden nacheinander geschrieben, `striche.json` zuletzt. Bricht das
/// Schreiben dazwischen ab, passen die Prüfsummen nicht, und [`Retusche::oeffnen`] rechnet
/// die Ebene aus den Strichen neu, statt einer neueren Ebene mit älteren Strichen zu trauen.
#[derive(Serialize, Deserialize)]
struct Strichdatei {
    version: u32,
    breite: usize,
    hoehe: usize,
    striche: Vec<Strich>,
    /// FNV-1a (64 Bit) über die Kanäle der Ebene.
    #[serde(default)]
    pruefsumme_ebene: Option<u64>,
    /// FNV-1a (64 Bit) über die Maske.
    #[serde(default)]
    pruefsumme_maske: Option<u64>,
}

/// FNV-1a über 16-Bit-Werte (je zwei Byte, kleines Ende zuerst). Festes, dokumentiertes
/// Verfahren, damit die Prüfsumme über Rust-Versionen gleich bleibt.
fn fnv1a(werte: &[u16]) -> u64 {
    const START: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIM: u64 = 0x0100_0000_01b3;
    let mut h = START;
    for v in werte {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(PRIM);
        }
    }
    h
}

// ------------------------------------------------------------------ Quellen laden

/// Ausgerichtetes Quellbild `index` (Reihenfolge `Ergebnis::quellen`) des Ergebnisses in
/// `ergebnisordner`, 16 Bit in Ergebnisgröße. Liegt es noch nicht in [`QUELLEN`], rechnet
/// die Engine es aus `stapel.json` nach (Entwickeln, Ausrichten, Tonwerte wie das
/// Ergebnis) und legt es dort ab. Kann bei großen RAW-Reihen Sekunden dauern.
///
/// # Errors
/// Sidecar fehlt, Quellbild fehlt oder wurde seit dem Rendern verändert, Schreibfehler.
pub fn ausgerichtete_quelle(ergebnisordner: &Path, index: usize) -> Result<Bild16, KernFehler> {
    let pfad = ergebnisordner
        .join(QUELLEN)
        .join(Quelle::Quellbild { index }.dateiname());
    if pfad.is_file() {
        return Bild16::laden(&pfad);
    }
    ordner_sicher(&ergebnisordner.join(QUELLEN))?;
    let sidecar = ergebnisordner.join("stapel.json");
    match fokus_stapler::pipeline::ausgerichtet::ablegen(&sidecar, index, &pfad) {
        Ok(()) => {}
        // Ein paralleler Aufruf hat dieselbe Datei inzwischen fertig abgelegt.
        Err(_) if pfad.is_file() => {}
        Err(e) => return Err(e.into()),
    }
    Bild16::laden(&pfad)
}

/// Bild eines anderen Ergebnisses als Quelle: die Retuscheebene, wenn es retuschiert ist,
/// sonst das gerechnete Bild.
///
/// # Errors
/// Bild nicht lesbar.
pub fn ergebnis_bild(e: &Ergebnis) -> Result<Bild16, KernFehler> {
    let r = e.ordner.join(RETUSCHE_ERGEBNIS);
    if e.retuschiert && r.is_file() {
        Bild16::laden(&r)
    } else {
        Bild16::laden(&e.bild)
    }
}

/// Momentaufnahme eines anderen Ergebnisses als Quelle für die Retusche des Ergebnisses
/// in `ergebnisordner`, zum Vorbereiten außerhalb des Zeichenthreads. `benutzt`
/// ([`Retusche::quelle_benutzt`]): Verweisen schon Striche auf diese Quelle und liegt ihre
/// Aufnahme in [`QUELLEN`], gilt die alte Aufnahme (damit Rückgängig bitgenau bleibt);
/// sonst wird das aktuelle Bild des Ergebnisses ([`ergebnis_bild`]) dort abgelegt. Danach
/// [`Retusche::quelle_bereitlegen`]; das Ergebnis entspricht [`Retusche::quelle_einlegen`].
///
/// # Errors
/// Bild nicht lesbar oder Schreibfehler.
pub fn momentaufnahme(
    ergebnisordner: &Path,
    e: &Ergebnis,
    benutzt: bool,
) -> Result<Bild16, KernFehler> {
    let pfad = ergebnisordner
        .join(QUELLEN)
        .join(Quelle::Ergebnis { nummer: e.nummer }.dateiname());
    if benutzt && pfad.is_file() {
        return Bild16::laden(&pfad);
    }
    let bild = ergebnis_bild(e)?;
    bild.speichern_tiff(&pfad)?;
    Ok(bild)
}

/// Entfernt die Retusche eines Ergebnisses (Ebene, Maske, Striche, Zwischenspeicher der
/// Quellen) und setzt `retuschiert` zurück. Berührt nur `<ergebnis>/retusche/` und
/// erzeugt `vorschau.png` aus dem Grundbild neu.
///
/// # Errors
/// Löschen scheitert, oder die Vorschau ließ sich nicht erneuern (die Retusche ist dann
/// trotzdem verworfen, `retuschiert` ist zurückgesetzt).
pub fn verwerfen(e: &mut Ergebnis) -> Result<(), KernFehler> {
    // `striche.json` zuerst, siehe `Speicherstand::ebene_schreiben`.
    for name in [STRICHE, MASKE, RETUSCHE_ERGEBNIS] {
        entfernen(&e.ordner.join(name))?;
    }
    let quellen = e.ordner.join(QUELLEN);
    if quellen
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
    {
        fs::remove_dir_all(&quellen)?;
    }
    // Nur, wenn leer; sonst bleibt der Ordner.
    let _ = fs::remove_dir(e.ordner.join(ORDNER));
    e.retuschiert = false;
    // Die Vorschau zeigte die Retusche; zurück auf das Grundbild.
    render::vorschau_schreiben(&e.bild, &e.vorschau).map_err(|f| {
        KernFehler::Eingabe(format!("Retusche verworfen, Vorschau nicht erneuert: {f}"))
    })
}

fn entfernen(p: &Path) -> Result<(), KernFehler> {
    match fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

// ------------------------------------------------------------------ Retusche

/// Zu schreibender Stand (Kopie), damit das Schreiben außerhalb des Zeichenthreads läuft.
pub struct Speicherstand {
    ordner: PathBuf,
    bild: Arc<Bild16>,
    maske: Arc<Vec<u16>>,
    striche: Vec<Strich>,
    stand: u64,
}

impl Speicherstand {
    /// Änderungszähler der Retusche zum Zeitpunkt der Kopie (für
    /// [`Retusche::als_gespeichert_markieren_bis`]).
    #[must_use]
    pub fn stand(&self) -> u64 {
        self.stand
    }

    /// Schreibt Ebene, Maske und Striche (in dieser Reihenfolge, je atomar). Ohne Striche
    /// werden die Dateien entfernt. Danach wird `vorschau.png` des Ergebnisses aus dem
    /// geschriebenen Stand neu erzeugt, damit die Ausgabeliste die Retusche zeigt. Liefert,
    /// ob das Ergebnis danach retuschiert ist.
    ///
    /// # Errors
    /// Schreibfehler.
    pub fn schreiben(&self) -> Result<bool, KernFehler> {
        let retuschiert = self.ebene_schreiben()?;
        let (b, h) = masse_u32(self.bild.breite, self.bild.hoehe)?;
        let puffer: ImageBuffer<Rgb<u16>, &[u16]> = ImageBuffer::from_raw(b, h, &self.bild.rgb[..])
            .ok_or_else(|| KernFehler::Eingabe("Bilddaten unstimmig".into()))?;
        render::vorschau_aus_puffer(&puffer, &self.ordner.join(render::VORSCHAU))?;
        Ok(retuschiert)
    }

    fn ebene_schreiben(&self) -> Result<bool, KernFehler> {
        if self.striche.is_empty() {
            // `striche.json` zuerst: Sie macht die Retusche gültig (beim Schreiben kommt
            // sie zuletzt). Bricht der Prozess danach ab, liegen höchstens Ebene oder
            // Maske ohne Striche herum, die `Retusche::oeffnen` und der Export übergehen.
            for name in [STRICHE, MASKE, RETUSCHE_ERGEBNIS] {
                entfernen(&self.ordner.join(name))?;
            }
            return Ok(false);
        }
        self.bild
            .speichern_tiff(&self.ordner.join(RETUSCHE_ERGEBNIS))?;
        let (b, h) = masse_u32(self.bild.breite, self.bild.hoehe)?;
        let m: ImageBuffer<Luma<u16>, &[u16]> = ImageBuffer::from_raw(b, h, &self.maske[..])
            .ok_or_else(|| KernFehler::Eingabe("Maske unstimmig".into()))?;
        atomar_schreiben(&self.ordner.join(MASKE), |tmp| {
            m.save_with_format(tmp, image::ImageFormat::Png)
                .map_err(|e| KernFehler::Eingabe(format!("Maske nicht schreibbar: {e}")))
        })?;
        let datei = Strichdatei {
            version: VERSION,
            breite: self.bild.breite,
            hoehe: self.bild.hoehe,
            striche: self.striche.clone(),
            pruefsumme_ebene: Some(fnv1a(&self.bild.rgb)),
            pruefsumme_maske: Some(fnv1a(&self.maske)),
        };
        let json = serde_json::to_vec_pretty(&datei)
            .map_err(|e| KernFehler::Eingabe(format!("striche.json: {e}")))?;
        atomar_schreiben(&self.ordner.join(STRICHE), |tmp| {
            fs::write(tmp, &json).map_err(KernFehler::from)
        })?;
        Ok(true)
    }
}

/// Retusche eines Ergebnisses.
pub struct Retusche {
    ordner: PathBuf,
    grund: Bild16,
    bild: Bild16,
    maske: Vec<u16>,
    striche: Vec<Strich>,
    wiederholen: Vec<Strich>,
    offen: Option<OffenerStrich>,
    /// Zuletzt benutzte zuletzt.
    quellen: Vec<(Quelle, Arc<Bild16>)>,
    /// Änderungszähler; jede abgeschlossene Änderung erhöht ihn.
    aenderung: u64,
    /// Stand des letzten erfolgreichen Speicherns.
    gespeichert_bei: u64,
    /// Zweitpuffer für [`Retusche::speicherstand_geteilt`].
    schatten: Schatten,
    /// Veränderte Pixel der letzten gemalten Strecke, je Kachelzeile ein Rechteck.
    zuletzt: Vec<Rechteck>,
}

/// Zweitpuffer von Ebene und Maske, den ein [`Speicherstand`] mitnimmt, statt beide ganz
/// zu kopieren (bei 24 MP rund 200 MB; die ganze Kopie kostete 97–117 ms im Zeichenthread,
/// Protokollzeile „retusche speicherstand kopiert“ aus `FOKUSSTAPEL_PROTOKOLL=1 cargo test
/// --release -p studio-app --test retusche_tempo_app -- --ignored`, unter Last ≈ 55; mit
/// dem Zweitpuffer 1,2–2,3 ms). Zwischen zwei
/// Speicherständen merkt er sich die veränderten Kacheln ([`KACHEL`]) und gleicht nur
/// diese ab.
///
/// Speicher: Er hält dauerhaft eine weitere Kopie von Ebene (6 Byte je Pixel) und Maske
/// (2 Byte), solange die Retusche offen ist, also 8 Byte je Pixel: ≈ 192 MB bei 24 MP,
/// ≈ 363 MB bei 45 MP. Eine zweite Kopie entstünde nur, wenn ein neuer Speicherstand
/// verlangt wird, solange ein älterer noch geschrieben wird; die Oberfläche reiht dann
/// keinen ein (`schreibt_fuer` in `studio-app`), sondern wartet. Nach dem Schließen lebt
/// der Puffer weiter, bis sein letzter Schreibauftrag fertig ist. Gemessen in der
/// Gegenprobe am Tempotest der Oberfläche mit 8256 × 5504 (45 MP): Spitzenbedarf des
/// Testprozesses (`VmHWM`) 2,57 GB, davon ≈ 363 MB dieser Puffer.
struct Schatten {
    bild: Arc<Bild16>,
    maske: Arc<Vec<u16>>,
    /// Je Kachel: seit dem letzten Abgleich verändert.
    schmutzig: Vec<bool>,
    spalten: usize,
}

impl Schatten {
    fn von(bild: &Bild16, maske: &[u16]) -> Self {
        let spalten = bild.breite.div_ceil(KACHEL);
        let zeilen = bild.hoehe.div_ceil(KACHEL);
        Self {
            bild: Arc::new(bild.clone()),
            maske: Arc::new(maske.to_vec()),
            schmutzig: vec![false; spalten * zeilen],
            spalten,
        }
    }

    fn rechteck_markieren(&mut self, r: Rechteck) {
        if r.leer() {
            return;
        }
        let (kx0, kx1, ky0, ky1) = Kachelwahl::spanne(r);
        for ky in ky0..ky1 {
            self.schmutzig[ky * self.spalten + kx0..ky * self.spalten + kx1].fill(true);
        }
    }

    fn wahl_markieren(&mut self, wahl: &Kachelwahl) {
        for (s, w) in self.schmutzig.iter_mut().zip(&wahl.an) {
            *s |= *w;
        }
    }

    /// Bringt den Zweitpuffer auf den Stand von `bild`/`maske` und liefert ihn geteilt;
    /// `None`, wenn ein früherer Speicherstand ihn noch hält.
    fn abgleichen(&mut self, bild: &Bild16, maske: &[u16]) -> Option<(Arc<Bild16>, Arc<Vec<u16>>)> {
        let (Some(sb), Some(sm)) = (Arc::get_mut(&mut self.bild), Arc::get_mut(&mut self.maske))
        else {
            return None;
        };
        let zeilen = self.schmutzig.len() / self.spalten.max(1);
        for ky in 0..zeilen {
            for kx in 0..self.spalten {
                let i = ky * self.spalten + kx;
                if !self.schmutzig[i] {
                    continue;
                }
                self.schmutzig[i] = false;
                let k = kachel_rechteck(kx, ky, bild.breite, bild.hoehe);
                for y in k.y..k.y + k.hoehe {
                    let a = y * bild.breite + k.x;
                    sb.rgb[a * 3..(a + k.breite) * 3]
                        .copy_from_slice(&bild.rgb[a * 3..(a + k.breite) * 3]);
                    sm[a..a + k.breite].copy_from_slice(&maske[a..a + k.breite]);
                }
            }
        }
        Some((Arc::clone(&self.bild), Arc::clone(&self.maske)))
    }
}

/// Liest eine Datei der gespeicherten Retusche, falls sie da ist. Ein Lesefehler sagt,
/// wie es weitergeht: Ohne die Datei rechnet [`Retusche::oeffnen`] die Striche neu.
fn vorhanden_lesen<T>(
    pfad: &Path,
    lesen: impl FnOnce(&Path) -> Result<T, KernFehler>,
) -> Result<Option<T>, KernFehler> {
    if !pfad.exists() {
        return Ok(None);
    }
    lesen(pfad).map(Some).map_err(|f| {
        KernFehler::Eingabe(format!(
            "{f}. Ohne diese Datei werden die Striche aus den Quellen neu gerechnet: \
             Datei {} entfernen und erneut öffnen",
            pfad.display()
        ))
    })
}

impl Retusche {
    /// Neue, leere Retusche über `grund` mit Ergebnisordner `ordner` (für Tests und
    /// [`Retusche::oeffnen`]).
    #[must_use]
    pub fn neu(ordner: &Path, grund: Bild16) -> Self {
        let maske = vec![0; grund.breite * grund.hoehe];
        Self {
            ordner: ordner.to_owned(),
            schatten: Schatten::von(&grund, &maske),
            zuletzt: Vec::new(),
            bild: grund.clone(),
            grund,
            maske,
            striche: Vec::new(),
            wiederholen: Vec::new(),
            offen: None,
            quellen: Vec::new(),
            aenderung: 0,
            gespeichert_bei: 0,
        }
    }

    /// Öffnet die Retusche eines Ergebnisses: Grundbild `stapel.tiff`, dazu eine
    /// gespeicherte Retusche ([`STRICHE`], Ebene, Maske), falls vorhanden. Fehlen Ebene
    /// oder Maske, werden die Striche aus den Quellen neu gerechnet.
    ///
    /// # Errors
    /// Bild nicht lesbar, `striche.json` unlesbar oder passt nicht zum Grundbild, Ebene
    /// oder Maske vorhanden, aber nicht lesbar.
    pub fn oeffnen(e: &Ergebnis) -> Result<Self, KernFehler> {
        let grund = Bild16::laden(&e.bild)?;
        let mut r = Self::neu(&e.ordner, grund);
        let pfad = e.ordner.join(STRICHE);
        if !pfad.is_file() {
            return Ok(r);
        }
        let datei: Strichdatei = serde_json::from_slice(&fs::read(&pfad)?)
            .map_err(|f| KernFehler::Eingabe(format!("{} unlesbar: {f}", pfad.display())))?;
        if datei.version != VERSION
            || datei.breite != r.grund.breite
            || datei.hoehe != r.grund.hoehe
        {
            return Err(KernFehler::Eingabe(format!(
                "{} passt nicht zu diesem Ergebnis (Version oder Bildmaße)",
                pfad.display()
            )));
        }
        for s in &datei.striche {
            s.pinsel().pruefen()?;
        }
        // Fehlen Ebene oder Maske, werden die Striche neu gerechnet. Liegt eine da, ist
        // aber nicht lesbar, wird das gemeldet statt still neu zu rechnen.
        let ebene = vorhanden_lesen(&e.ordner.join(RETUSCHE_ERGEBNIS), Bild16::laden)?;
        let maske = vorhanden_lesen(&e.ordner.join(MASKE), |p| {
            fokus_stapler::reihe::bildleser(p)
                .map_err(KernFehler::Datei)?
                .decode()
                .map(image::DynamicImage::into_luma16)
                .map_err(|f| KernFehler::Eingabe(format!("{} nicht lesbar: {f}", p.display())))
        })?;
        match (ebene, maske) {
            (Some(b), Some(m))
                if b.breite == r.grund.breite
                    && b.hoehe == r.grund.hoehe
                    && m.width() as usize == r.grund.breite
                    && m.height() as usize == r.grund.hoehe
                    && datei.pruefsumme_ebene == Some(fnv1a(&b.rgb))
                    && datei.pruefsumme_maske == Some(fnv1a(m.as_raw())) =>
            {
                r.bild = b;
                r.maske = m.into_raw();
                r.striche = datei.striche;
                r.schatten = Schatten::von(&r.bild, &r.maske);
            }
            _ => {
                for s in &datei.striche {
                    r.strich(s)?;
                }
                r.aenderung += 1;
            }
        }
        Ok(r)
    }

    /// Ergebnisordner.
    #[must_use]
    pub fn ordner(&self) -> &Path {
        &self.ordner
    }
    /// Grundbild (unverändert).
    #[must_use]
    pub fn grund(&self) -> &Bild16 {
        &self.grund
    }
    /// Retuschiertes Bild (Ebene).
    #[must_use]
    pub fn bild(&self) -> &Bild16 {
        &self.bild
    }
    /// Maske der Ebene, eine Deckung je Pixel.
    #[must_use]
    pub fn maske(&self) -> &[u16] {
        &self.maske
    }
    /// Angewendete Striche, ältester zuerst.
    #[must_use]
    pub fn striche(&self) -> &[Strich] {
        &self.striche
    }
    /// Ein Strich ist zurückzunehmen.
    #[must_use]
    pub fn kann_rueckgaengig(&self) -> bool {
        !self.striche.is_empty() || self.offen.is_some()
    }
    /// Ein zurückgenommener Strich ist wiederherzustellen.
    #[must_use]
    pub fn kann_wiederholen(&self) -> bool {
        !self.wiederholen.is_empty()
    }
    /// Seit dem letzten Speichern verändert.
    #[must_use]
    pub fn geaendert(&self) -> bool {
        self.aenderung != self.gespeichert_bei
    }
    /// Ein Strich ist gerade offen (Maustaste gedrückt).
    #[must_use]
    pub fn malt(&self) -> bool {
        self.offen.is_some()
    }

    /// Speicher der Rückgängig-/Wiederholen-Daten in Byte: Striche samt Punkten und die
    /// Kachelsicherung eines offenen Strichs. Bildkopien gibt es nicht.
    #[must_use]
    pub fn rueckgaengig_bytes(&self) -> usize {
        let strich = |s: &Strich| std::mem::size_of::<Strich>() + s.punkte.len() * 8;
        let offen = self.offen.as_ref().map_or(0, |o| {
            strich(&o.strich)
                + o.kacheln
                    .values()
                    .map(|k| (k.rgb.len() + k.maske.len() + k.deckung.len()) * 2)
                    .sum::<usize>()
        });
        self.striche.iter().map(strich).sum::<usize>()
            + self.wiederholen.iter().map(strich).sum::<usize>()
            + offen
    }

    /// Quelle steht im Speicher bereit.
    #[must_use]
    pub fn hat_quelle(&self, q: Quelle) -> bool {
        self.quellen.iter().any(|(k, _)| *k == q)
    }

    /// Legt eine Quelle bereit (aus [`ausgerichtete_quelle`] oder [`ergebnis_bild`]).
    /// Ein anderes Ergebnis wird beim ersten Gebrauch als Momentaufnahme in [`QUELLEN`]
    /// abgelegt; verweisen schon Striche darauf, bleibt die alte Aufnahme gültig, damit
    /// Rückgängig bitgenau bleibt.
    ///
    /// # Errors
    /// Maße passen nicht zum Ergebnis (Quelle gesperrt) oder Schreibfehler.
    pub fn quelle_einlegen(&mut self, q: Quelle, bild: Arc<Bild16>) -> Result<(), KernFehler> {
        self.masse_pruefen(q, &bild)?;
        if let Quelle::Ergebnis { .. } = q {
            let pfad = self.ordner.join(QUELLEN).join(q.dateiname());
            if self.quelle_benutzt(q) && pfad.is_file() {
                let alt = Arc::new(Bild16::laden(&pfad)?);
                self.merken(q, alt);
                return Ok(());
            }
            bild.speichern_tiff(&pfad)?;
        }
        self.merken(q, bild);
        Ok(())
    }

    /// Legt eine schon fertig vorbereitete Quelle in den Speicher, ohne zu lesen oder zu
    /// schreiben: ein ausgerichtetes Quellbild ([`ausgerichtete_quelle`]) oder die bereits
    /// abgelegte Momentaufnahme eines Ergebnisses ([`momentaufnahme`]). So bleibt der
    /// Zeichenthread frei von Plattenzugriffen.
    ///
    /// # Errors
    /// Maße passen nicht zum Ergebnis (Quelle gesperrt).
    pub fn quelle_bereitlegen(&mut self, q: Quelle, bild: Arc<Bild16>) -> Result<(), KernFehler> {
        self.masse_pruefen(q, &bild)?;
        self.merken(q, bild);
        Ok(())
    }

    /// Verweist ein angewendeter, zurückgenommener oder offener Strich auf `q`?
    #[must_use]
    pub fn quelle_benutzt(&self, q: Quelle) -> bool {
        self.striche
            .iter()
            .chain(&self.wiederholen)
            .chain(self.offen.as_ref().map(|o| &o.strich))
            .any(|s| s.quelle == q)
    }

    fn masse_pruefen(&self, q: Quelle, bild: &Bild16) -> Result<(), KernFehler> {
        if bild.breite != self.grund.breite || bild.hoehe != self.grund.hoehe {
            let wer = match q {
                Quelle::Quellbild { index } => format!("Quellbild {}", index + 1),
                Quelle::Ergebnis { nummer } => format!("Ergebnis {nummer}"),
            };
            return Err(KernFehler::Eingabe(format!(
                "{wer} hat {} × {} Pixel, dieses Ergebnis {} × {}; als Retuschequelle gesperrt",
                bild.breite, bild.hoehe, self.grund.breite, self.grund.hoehe
            )));
        }
        Ok(())
    }

    fn merken(&mut self, q: Quelle, bild: Arc<Bild16>) {
        self.quellen.retain(|(k, _)| *k != q);
        self.quellen.push((q, bild));
        while self.quellen.len() > QUELLEN_IM_SPEICHER {
            self.quellen.remove(0);
        }
    }

    /// Quelle aus dem Speicher, sonst aus [`QUELLEN`], sonst (Quellbild) von der Engine.
    fn quelle_holen(&mut self, q: Quelle) -> Result<Arc<Bild16>, KernFehler> {
        if let Some(i) = self.quellen.iter().position(|(k, _)| *k == q) {
            let e = self.quellen.remove(i);
            let b = Arc::clone(&e.1);
            self.quellen.push(e);
            return Ok(b);
        }
        let bild = match q {
            Quelle::Quellbild { index } => ausgerichtete_quelle(&self.ordner, index)?,
            Quelle::Ergebnis { .. } => {
                let pfad = self.ordner.join(QUELLEN).join(q.dateiname());
                if !pfad.is_file() {
                    return Err(KernFehler::Eingabe(format!(
                        "Momentaufnahme der Quelle fehlt: {}",
                        pfad.display()
                    )));
                }
                Bild16::laden(&pfad)?
            }
        };
        if bild.breite != self.grund.breite || bild.hoehe != self.grund.hoehe {
            return Err(KernFehler::Eingabe(
                "Zwischengespeicherte Quelle passt nicht zur Ergebnisgröße".into(),
            ));
        }
        let b = Arc::new(bild);
        self.merken(q, Arc::clone(&b));
        Ok(b)
    }

    /// Wendet einen ganzen Strich an (wie Beginnen, Weiter, Beenden).
    ///
    /// # Errors
    /// Pinsel ungültig, Strich ohne Punkte, Quelle nicht verfügbar.
    pub fn strich(&mut self, s: &Strich) -> Result<Rechteck, KernFehler> {
        let Some((erster, rest)) = s.punkte.split_first() else {
            return Err(KernFehler::Eingabe("Strich ohne Punkte".into()));
        };
        let mut r = self.strich_beginnen(s.quelle, s.pinsel(), *erster)?;
        for p in rest {
            r = r.vereinigt(self.strich_weiter(*p));
        }
        self.strich_beenden();
        Ok(r)
    }

    /// Beginnt einen Strich am Punkt `p`. Ein noch offener Strich wird zuvor beendet.
    ///
    /// # Errors
    /// Pinsel ungültig, Punkt nicht endlich, Quelle nicht verfügbar.
    pub fn strich_beginnen(
        &mut self,
        quelle: Quelle,
        pinsel: Pinsel,
        p: [f32; 2],
    ) -> Result<Rechteck, KernFehler> {
        pinsel.pruefen()?;
        if !p.iter().all(|v| v.is_finite()) {
            return Err(KernFehler::Eingabe("Pinselpunkt ungültig".into()));
        }
        self.strich_beenden();
        let q = self.quelle_holen(quelle)?;
        self.offen = Some(OffenerStrich {
            strich: Strich {
                quelle,
                groesse: pinsel.groesse,
                haerte: pinsel.haerte,
                punkte: vec![p],
            },
            quelle: q,
            kacheln: HashMap::new(),
        });
        Ok(self.strecke_malen(p, p))
    }

    /// Setzt den offenen Strich bis `p` fort; liefert die veränderten Pixel.
    pub fn strich_weiter(&mut self, p: [f32; 2]) -> Rechteck {
        let Some(o) = &mut self.offen else {
            return Rechteck::LEER;
        };
        if !p.iter().all(|v| v.is_finite()) {
            return Rechteck::LEER;
        }
        let Some(&letzter) = o.strich.punkte.last() else {
            return Rechteck::LEER;
        };
        // Derselbe Punkt bitgleich noch einmal: keine neue Strecke.
        if letzter.map(f32::to_bits) == p.map(f32::to_bits) {
            return Rechteck::LEER;
        }
        o.strich.punkte.push(p);
        self.strecke_malen(letzter, p)
    }

    /// Schließt den offenen Strich ab; er wird ein Rückgängig-Schritt.
    pub fn strich_beenden(&mut self) -> Option<Rechteck> {
        let o = self.offen.take()?;
        let r = huelle_strich(&o.strich, self.grund.breite, self.grund.hoehe);
        self.striche.push(o.strich);
        self.wiederholen.clear();
        self.aenderung += 1;
        Some(r)
    }

    /// Malt eine Strecke des offenen Strichs: Deckung je Pixel = Maximum über die Strecken,
    /// gemischt aus dem gesicherten Stand vor dem Strich. Liefert die Hülle der tatsächlich
    /// veränderten Pixel.
    ///
    /// Läuft im Zeichenthread. Damit auch große Pinsel flüssig bleiben, werden nur Kacheln
    /// besucht, die die Kapsel der Strecke erreichen kann, und ab [`PARALLEL_AB`] Pixeln
    /// Hülle auf Kachelzeilen in mehreren Threads verteilt (jede Zeile gehört genau einem).
    /// Das Ergebnis ist bitgleich zum seriellen Malen und zum Nachrechnen ([`anwenden`]).
    fn strecke_malen(&mut self, von: [f32; 2], bis: [f32; 2]) -> Rechteck {
        let (breite, hoehe) = (self.grund.breite, self.grund.hoehe);
        self.zuletzt.clear();
        let Some(offen) = &mut self.offen else {
            return Rechteck::LEER;
        };
        let pinsel = offen.strich.pinsel();
        let bereich = huelle(von, bis, pinsel, breite, hoehe);
        if bereich.leer() {
            return Rechteck::LEER;
        }
        // Kacheln, die die Kapsel erreichen kann, mit ihrer Sicherung. Eine noch nicht
        // gesicherte Kachel ist in diesem Strich unberührt, ihr Stand jetzt also der vor
        // dem Strich.
        let reichweite = pinsel.groesse / 2.0 + KACHEL_HALBE_DIAGONALE;
        let (kx0, kx1, ky0, ky1) = Kachelwahl::spanne(bereich);
        let mut zeilen: Vec<(usize, Vec<(usize, Sicherung)>)> = Vec::new();
        for ky in ky0..ky1 {
            let mut zeile = Vec::new();
            for kx in kx0..kx1 {
                let k = kachel_rechteck(kx, ky, breite, hoehe);
                if abstand(kachelmitte(k), von, bis) >= reichweite {
                    continue;
                }
                let s = offen
                    .kacheln
                    .remove(&(kx, ky))
                    .unwrap_or_else(|| sichern(&self.bild, &self.maske, kx * KACHEL, ky * KACHEL));
                zeile.push((kx, s));
            }
            if !zeile.is_empty() {
                zeilen.push((ky, zeile));
            }
        }
        let quelle = &offen.quelle;
        let strecke = Strecke {
            von,
            bis,
            pinsel,
            huelle: bereich,
        };
        let mut baender: Vec<Malband<'_>> = Vec::with_capacity(zeilen.len());
        let mut zeilen = zeilen.into_iter().peekable();
        for (ky, (rgb, m)) in self
            .bild
            .rgb
            .chunks_mut(KACHEL * breite * 3)
            .zip(self.maske.chunks_mut(KACHEL * breite))
            .enumerate()
        {
            if zeilen.peek().is_some_and(|(k, _)| *k == ky) {
                if let Some((_, kacheln)) = zeilen.next() {
                    baender.push(Malband {
                        ky,
                        rgb,
                        maske: m,
                        kacheln,
                        veraendert: Rechteck::LEER,
                    });
                }
            }
        }
        let malen = |b: &mut Malband<'_>| {
            band_malen(b, quelle, strecke, breite, hoehe);
        };
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .clamp(1, 16)
            .min(baender.len());
        if threads <= 1 || bereich.breite * bereich.hoehe < PARALLEL_AB {
            baender.iter_mut().for_each(malen);
        } else {
            // Reihum verteilt, damit die Kapsel nicht nur in einem Thread landet.
            let mut je_thread: Vec<Vec<&mut Malband<'_>>> =
                (0..threads).map(|_| Vec::new()).collect();
            for (i, b) in baender.iter_mut().enumerate() {
                je_thread[i % threads].push(b);
            }
            let malen = &malen;
            // Ein abgestürzter Thread lässt `scope` mit Panik enden, wie seriell auch.
            std::thread::scope(|scope| {
                for teil in je_thread {
                    scope.spawn(move || teil.into_iter().for_each(malen));
                }
            });
        }
        let mut veraendert = Rechteck::LEER;
        for b in baender {
            veraendert = veraendert.vereinigt(b.veraendert);
            if !b.veraendert.leer() {
                self.schatten.rechteck_markieren(b.veraendert);
                self.zuletzt.push(b.veraendert);
            }
            for (kx, s) in b.kacheln {
                offen.kacheln.insert((kx, b.ky), s);
            }
        }
        veraendert
    }

    /// Veränderte Pixel der zuletzt gemalten Strecke ([`Retusche::strich_beginnen`],
    /// [`Retusche::strich_weiter`]), je Kachelzeile ([`KACHEL`]) ein Rechteck. Genauer als
    /// die Hülle, die diese liefern: Bei großem Pinsel ändert eine kurze Bewegung nur eine
    /// schmale Sichel, deren Hülle aber fast den ganzen Pinselkreis umfasst. Für das
    /// Neuhochladen der Anzeige.
    #[must_use]
    pub fn zuletzt_veraendert(&self) -> &[Rechteck] {
        &self.zuletzt
    }

    /// Nimmt den letzten Strich zurück; liefert die veränderten Pixel.
    ///
    /// # Errors
    /// Eine für das Nachrechnen nötige Quelle ist nicht verfügbar; der Stand bleibt dann
    /// unverändert.
    pub fn rueckgaengig(&mut self) -> Result<Option<Rechteck>, KernFehler> {
        self.strich_beenden();
        let Some(letzter) = self.striche.last() else {
            return Ok(None);
        };
        let (breite, hoehe) = (self.grund.breite, self.grund.hoehe);
        let wahl = Kachelwahl::fuer_strich(letzter, breite, hoehe);
        let n = self.striche.len() - 1;
        // Erst alle Quellen holen, dann verändern: scheitert eine, bleibt alles, wie es war.
        let mut noetig = HashMap::new();
        for i in 0..n {
            let s = &self.striche[i];
            if !noetig.contains_key(&s.quelle) && wahl.strich_beruehrt(s, breite, hoehe) {
                let q = s.quelle;
                noetig.insert(q, self.quelle_holen(q)?);
            }
        }
        if let Some(s) = self.striche.pop() {
            self.wiederholen.push(s);
        }
        zuruecksetzen(&mut self.bild, &mut self.maske, &self.grund, &wahl);
        self.schatten.wahl_markieren(&wahl);
        for s in &self.striche {
            if let Some(q) = noetig.get(&s.quelle) {
                anwenden(&mut self.bild, &mut self.maske, s, q, &wahl);
            }
        }
        self.aenderung += 1;
        Ok(Some(wahl.huelle(breite, hoehe)))
    }

    /// Stellt den zuletzt zurückgenommenen Strich wieder her.
    ///
    /// # Errors
    /// Quelle nicht verfügbar; der Strich bleibt dann zum Wiederholen liegen.
    pub fn wiederholen(&mut self) -> Result<Option<Rechteck>, KernFehler> {
        // Ein offener Strich ist ein neuer Schritt und leert den Wiederholen-Stapel.
        self.strich_beenden();
        let Some(s) = self.wiederholen.last() else {
            return Ok(None);
        };
        let q = self.quelle_holen(s.quelle)?;
        let Some(s) = self.wiederholen.pop() else {
            return Ok(None);
        };
        let (breite, hoehe) = (self.grund.breite, self.grund.hoehe);
        let wahl = Kachelwahl::fuer_strich(&s, breite, hoehe);
        anwenden(&mut self.bild, &mut self.maske, &s, &q, &wahl);
        self.schatten.wahl_markieren(&wahl);
        self.striche.push(s);
        self.aenderung += 1;
        Ok(Some(wahl.huelle(breite, hoehe)))
    }

    /// Kopie des aktuellen Stands zum Schreiben (auch in einem anderen Thread).
    #[must_use]
    pub fn speicherstand(&self) -> Speicherstand {
        let mut striche = self.striche.clone();
        if let Some(o) = &self.offen {
            striche.push(o.strich.clone());
        }
        Speicherstand {
            ordner: self.ordner.clone(),
            bild: Arc::new(self.bild.clone()),
            maske: Arc::new(self.maske.clone()),
            striche,
            stand: self.aenderung,
        }
    }

    /// Wie [`Retusche::speicherstand`], aber ohne Ebene und Maske ganz zu kopieren: Der
    /// Stand teilt sich einen Zweitpuffer, in den nur die seit dem letzten Speicherstand
    /// veränderten Kacheln kopiert werden. Hält ein früherer Stand den Puffer noch (sein
    /// Schreiben läuft), wird wie bisher ganz kopiert. Für den Zeichenthread.
    pub fn speicherstand_geteilt(&mut self) -> Speicherstand {
        let mut striche = self.striche.clone();
        if let Some(o) = &self.offen {
            striche.push(o.strich.clone());
        }
        let (bild, maske) = if let Some(x) = self.schatten.abgleichen(&self.bild, &self.maske) {
            x
        } else {
            self.schatten = Schatten::von(&self.bild, &self.maske);
            (
                Arc::clone(&self.schatten.bild),
                Arc::clone(&self.schatten.maske),
            )
        };
        Speicherstand {
            ordner: self.ordner.clone(),
            bild,
            maske,
            striche,
            stand: self.aenderung,
        }
    }

    /// Schreibt den Stand und setzt `e.retuschiert` (falsch, wenn keine Striche bleiben).
    ///
    /// # Errors
    /// Schreibfehler.
    pub fn speichern(&mut self, e: &mut Ergebnis) -> Result<(), KernFehler> {
        let stand = self.speicherstand();
        e.retuschiert = stand.schreiben()?;
        self.als_gespeichert_markieren_bis(stand.stand());
        Ok(())
    }

    /// Markiert den aktuellen Stand als gespeichert. Für das Schreiben in einem anderen
    /// Thread besser [`Retusche::als_gespeichert_markieren_bis`] nach Erfolg.
    pub fn als_gespeichert_markieren(&mut self) {
        self.gespeichert_bei = self.aenderung;
    }

    /// Nach erfolgreichem Schreiben eines [`Speicherstand`]: gilt als gespeichert, wenn
    /// seitdem nichts geändert wurde. Spätere Änderungen bleiben „geändert“.
    pub fn als_gespeichert_markieren_bis(&mut self, stand: u64) {
        if stand > self.gespeichert_bei && stand <= self.aenderung {
            self.gespeichert_bei = stand;
        }
    }
}

fn sichern(bild: &Bild16, maske: &[u16], x0: usize, y0: usize) -> Sicherung {
    let kb = KACHEL.min(bild.breite - x0);
    let kh = KACHEL.min(bild.hoehe - y0);
    let mut rgb = Vec::with_capacity(kb * kh * 3);
    let mut m = Vec::with_capacity(kb * kh);
    for y in y0..y0 + kh {
        let i = y * bild.breite + x0;
        rgb.extend_from_slice(&bild.rgb[i * 3..(i + kb) * 3]);
        m.extend_from_slice(&maske[i..i + kb]);
    }
    Sicherung {
        rgb,
        maske: m,
        deckung: vec![0; kb * kh],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deckung_hart_und_weich() {
        let hart = Pinsel {
            groesse: 10.0,
            haerte: 1.0,
        };
        assert_eq!(deckung(5.0, hart), u16::MAX);
        assert_eq!(deckung(5.01, hart), 0);
        let weich = Pinsel {
            groesse: 10.0,
            haerte: 0.0,
        };
        assert_eq!(deckung(0.0, weich), u16::MAX);
        let mitte = deckung(2.5, weich);
        assert!(mitte > 0 && mitte < u16::MAX);
        assert!(deckung(1.0, weich) > mitte && deckung(4.0, weich) < mitte);
    }

    #[test]
    fn mischen_randwerte() {
        assert_eq!(mischen(100, 60000, u16::MAX), 60000);
        assert_eq!(mischen(100, 60000, 0), 100);
        assert_eq!(maske_mischen(0, u16::MAX), u16::MAX);
        assert_eq!(maske_mischen(u16::MAX, 1), u16::MAX);
    }
}
