//! Speichern eines Ergebnisses im gewählten Format, mit EXIF aus dem ersten Quellbild.
//!
//! - TIFF: 16 Bit RGB, Deflate mit horizontalem Prädiktor, EXIF als Unterverzeichnis.
//!   Container und Deflate-Kodierer sind hier selbst geschrieben, weil `studio-kern` den
//!   `tiff`-Kodierer nicht direkt einbindet und `fokus_stapler::ausgabe::schreiben` die
//!   Tonwerte der Engine (Knie über 0,8) erneut anwenden würde.
//! - PNG: 16 Bit RGB, EXIF im `eXIf`-Chunk (Rahmen schreibt `image`).
//! - JPEG: 8 Bit RGB mit Qualität, EXIF im APP1-Segment (Rahmen schreibt `image`).
//!
//! Ziele werden nie überschrieben: Die Datei entsteht als temporäre Datei im Zielordner
//! und wird per Hardlink veröffentlicht, der an einem vorhandenen Ziel atomar scheitert.
use crate::{sitzung::Ergebnis, sitzung::Format, KernFehler, Methode};
use fokus_stapler::Exif;
use image::{
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    DynamicImage, ImageDecoder, ImageEncoder, Rgb, RgbImage,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Cursor, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Inhalt des EXIF-Software-Tags.
pub const SOFTWARE: &str = concat!("fokusstapel-studio ", env!("CARGO_PKG_VERSION"));

/// Lage der Retuscheebene im Ergebnisordner (siehe `retusche.rs`).
pub const RETUSCHE_ERGEBNIS: &str = "retusche/ergebnis.tiff";

/// Ersatzname, wenn der Ordnername nichts Brauchbares hergibt.
const ERSATZNAME: &str = "fokusstapel";

type Bild16 = image::ImageBuffer<Rgb<u16>, Vec<u16>>;

/// Vorschlag für den Dateinamen: `<ordnername>_<methode>-<radius>-<glaettung>.<ext>`.
///
/// Methode als festes Wort (`gewichtet`, `tiefenkarte`, `pyramide`, unabhängig von der
/// Sprache der Oberfläche), bei retuschierten Ergebnissen mit Zusatz `_r`, Endung nach
/// `e.einstellungen.format` (dem Format beim Rendern). Der Ordnername wird
/// dateinamensicher gemacht. Für die aktuell eingestellte Ausgabe [`dateiname_fuer`].
#[must_use]
pub fn dateiname(quellordner: &Path, e: &Ergebnis) -> String {
    dateiname_fuer(quellordner, e, e.einstellungen.format)
}

/// Wie [`dateiname`], aber mit der Endung von `format` (etwa der Ausgabe, die gerade in
/// der Oberfläche eingestellt ist).
#[must_use]
pub fn dateiname_fuer(quellordner: &Path, e: &Ergebnis, format: Format) -> String {
    let ordner = quellordner
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let regler = e.einstellungen.regler;
    let methode = match regler.methode {
        Methode::Gewichtet => "gewichtet",
        Methode::Tiefenkarte => "tiefenkarte",
        Methode::Pyramide => "pyramide",
    };
    let zusatz = if retuschiert(e) { "_r" } else { "" };
    format!(
        "{}_{methode}-{}-{}{zusatz}.{}",
        dateinamensicher(&ordner),
        regler.radius,
        regler.glaettung,
        endung(format)
    )
}

/// Dateiendung je Format.
#[must_use]
pub fn endung(format: Format) -> &'static str {
    match format {
        Format::Tiff16 => "tiff",
        Format::Png16 => "png",
        Format::Jpeg { .. } => "jpg",
    }
}

/// Ersetzt Pfadtrenner, Steuerzeichen und unter Windows/Samba verbotene Zeichen durch `_`,
/// entfernt Punkte und Leerzeichen am Rand und kürzt auf 100 Zeichen.
fn dateinamensicher(name: &str) -> String {
    let ersetzt: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    let getrimmt = ersetzt.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if getrimmt.is_empty() {
        ERSATZNAME.to_owned()
    } else {
        getrimmt.to_owned()
    }
}

/// Schreibt das (ggf. retuschierte) Ergebnis nach `ziel`. Überschreibt nie still.
///
/// `ziel` darf eine Datei oder ein vorhandener Ordner sein; bei einem Ordner wird
/// [`dateiname`] (mit der Endung von `format`) angehängt. Bei retuschierten Ergebnissen
/// (`e.retuschiert` oder gespeicherte Retusche im Ergebnisordner) wird
/// [`RETUSCHE_ERGEBNIS`] im Ergebnisordner gelesen, sonst `e.bild`. EXIF stammt aus dem
/// ersten Quellbild; fehlt es dort, aus `e.bild`. Fehlendes EXIF verhindert das Speichern nicht.
///
/// # Errors
/// Ziel existiert, ist nicht schreibbar, JPEG-Qualität außerhalb 1 bis 100, oder das
/// Ergebnisbild (bzw. bei Retusche die Retuscheebene) fehlt oder ist nicht lesbar.
pub fn speichern(e: &Ergebnis, format: Format, ziel: &Path) -> Result<PathBuf, KernFehler> {
    if let Format::Jpeg { qualitaet } = format {
        if !(1..=100).contains(&qualitaet) {
            return Err(KernFehler::Eingabe(format!(
                "JPEG-Qualität muss zwischen 1 und 100 liegen, nicht {qualitaet}"
            )));
        }
    }
    let ziel = zielpfad(e, format, ziel);
    if ziel.symlink_metadata().is_ok() {
        return Err(vorhanden(&ziel));
    }
    let bild = ergebnisbild_laden(e)?;
    let exif = quell_exif(e);
    let ordner = match ziel.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let temp = TempDatei::neu(&ordner, &ziel)?;
    {
        let mut w = BufWriter::new(&temp.datei);
        match format {
            Format::Tiff16 => tiff_schreiben(&mut w, &bild, &exif)?,
            Format::Png16 => {
                let blob = exif_blob(&exif, bild.dimensions(), false)?;
                let mut enc = PngEncoder::new_with_quality(
                    &mut w,
                    CompressionType::Default,
                    FilterType::Adaptive,
                );
                enc.set_exif_metadata(blob)
                    .map_err(|f| KernFehler::Eingabe(format!("PNG-EXIF: {f}")))?;
                DynamicImage::ImageRgb16(bild)
                    .write_with_encoder(enc)
                    .map_err(|f| bildfehler("PNG schreiben", &f))?;
            }
            Format::Jpeg { qualitaet } => {
                let blob = exif_blob(&exif, bild.dimensions(), true)?;
                let acht: RgbImage = DynamicImage::ImageRgb16(bild).to_rgb8();
                let mut enc = JpegEncoder::new_with_quality(&mut w, qualitaet);
                enc.set_exif_metadata(blob)
                    .map_err(|f| KernFehler::Eingabe(format!("JPEG-EXIF: {f}")))?;
                DynamicImage::ImageRgb8(acht)
                    .write_with_encoder(enc)
                    .map_err(|f| bildfehler("JPEG schreiben", &f))?;
            }
        }
        w.flush()?;
    }
    temp.datei.sync_all()?;
    temp.veroeffentlichen(&ziel)?;
    Ok(ziel)
}

fn zielpfad(e: &Ergebnis, format: Format, ziel: &Path) -> PathBuf {
    if !ziel.is_dir() {
        return ziel.to_path_buf();
    }
    let quellordner = e
        .quellen
        .first()
        .and_then(|p| p.parent())
        .unwrap_or_else(|| Path::new(""));
    let mut mit_format = e.clone();
    mit_format.einstellungen.format = format;
    ziel.join(dateiname(quellordner, &mit_format))
}

fn vorhanden(ziel: &Path) -> KernFehler {
    KernFehler::Eingabe(format!(
        "{} gibt es schon. Vorhandene Dateien werden nie überschrieben: anderen Namen oder Ordner wählen.",
        ziel.display()
    ))
}

fn bildfehler(was: &str, f: &image::ImageError) -> KernFehler {
    match f {
        image::ImageError::IoError(io) => {
            KernFehler::Datei(io::Error::new(io.kind(), format!("{was}: {io}")))
        }
        anders => KernFehler::Eingabe(format!("{was}: {anders}")),
    }
}

/// Ist das Ergebnis retuschiert? Laut Sitzung (`e.retuschiert`) oder laut Platte: Die
/// Oberfläche setzt das Merkmal erst nach dem Schreiben der Retusche, und auf die Platte
/// kommt es mit dem verzögerten Speichern der Sitzung. Stürzt die App dazwischen ab, zählt
/// die gespeicherte Retusche trotzdem. Gültig ist sie, wenn `striche.json` (wird zuletzt
/// geschrieben und beim Verwerfen zuerst gelöscht) und die Ebene vorhanden sind.
fn retuschiert(e: &Ergebnis) -> bool {
    e.retuschiert
        || (e.ordner.join(crate::retusche::STRICHE).is_file()
            && e.ordner.join(RETUSCHE_ERGEBNIS).is_file())
}

/// Liest Retuscheebene oder Ergebnisbild als 16-Bit-RGB.
fn ergebnisbild_laden(e: &Ergebnis) -> Result<Bild16, KernFehler> {
    let pfad = if retuschiert(e) {
        let r = e.ordner.join(RETUSCHE_ERGEBNIS);
        if !r.is_file() {
            return Err(KernFehler::Eingabe(format!(
                "Ergebnis {} ist als retuschiert markiert, aber die Retuscheebene {} fehlt",
                e.nummer,
                r.display()
            )));
        }
        r
    } else {
        e.bild.clone()
    };
    let lesefehler = |text: String| {
        KernFehler::Eingabe(format!(
            "Ergebnisbild {} nicht lesbar: {text}",
            pfad.display()
        ))
    };
    // Das TIFF der Engine: Streifen parallel entpackt, dieselben Werte.
    if let Some(b) = fokus_stapler::reihe::tiff16_lesen(&pfad) {
        return Ok(b);
    }
    // Einheitliche Grenzen der Engine (`reihe::bild_grenzen`, 400 MP): Große Stapel
    // überschreiten die Standardgrenze von 512 MiB, ganz ohne Grenze liest es aber nicht.
    let bild = fokus_stapler::reihe::bildleser(&pfad)
        .map_err(|f| lesefehler(f.to_string()))?
        .decode()
        .map_err(|f| lesefehler(f.to_string()))?;
    Ok(bild.into_rgb16())
}

// ---------------------------------------------------------------- EXIF lesen

/// EXIF des ersten Quellbilds, ersatzweise aus dem Ergebnisbild der Engine.
fn quell_exif(e: &Ergebnis) -> Exif {
    let aus_quelle = e.quellen.first().and_then(|p| exif_aus_datei(p).ok());
    match aus_quelle {
        Some(x) if !exif_leer(&x) => x,
        _ => exif_aus_datei(&e.bild).unwrap_or_default(),
    }
}

fn exif_leer(x: &Exif) -> bool {
    *x == Exif::default()
}

/// Liest die übernommenen EXIF-Felder aus einer Bilddatei.
fn exif_aus_datei(pfad: &Path) -> Result<Exif, KernFehler> {
    let ext = pfad
        .extension()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" => {
            let mut dec = fokus_stapler::reihe::bildleser(pfad)?
                .into_decoder()
                .map_err(|f| bildfehler("EXIF lesen", &f))?;
            let blob = dec
                .exif_metadata()
                .map_err(|f| bildfehler("EXIF lesen", &f))?
                .ok_or_else(|| KernFehler::Eingabe("kein EXIF".into()))?;
            tiff_exif_lesen(&mut Cursor::new(blob))
        }
        "tif" | "tiff" => tiff_exif_lesen(&mut io::BufReader::new(File::open(pfad)?)),
        _ if crate::sitzung::ENDUNGEN.contains(&ext.as_str()) => {
            // RAW: derselbe Leser wie in der Engine, nur die Metadaten (die Sensordaten zu
            // dekodieren kostete je Export rund 0,5 s); bei Fehlern TIFF-artige RAWs selbst lesen.
            // RAWs, die `befund` abwiese (kein Bayer-Muster, zu groß), weist schon das Stapeln
            // mit derselben Prüfung ab; als erste Quelle eines Ergebnisses kommen sie nicht vor.
            match fokus_stapler::exif(pfad) {
                Ok(x) => Ok(x),
                Err(_) => tiff_exif_lesen(&mut io::BufReader::new(File::open(pfad)?)),
            }
        }
        _ => Err(KernFehler::Eingabe("kein bekanntes Bildformat".into())),
    }
}

/// Kleiner TIFF-Leser: IFD0 (Hersteller, Modell) und EXIF-Unterverzeichnis.
fn tiff_exif_lesen<R: Read + Seek>(r: &mut R) -> Result<Exif, KernFehler> {
    let kaputt = || KernFehler::Eingabe("TIFF-Struktur ungültig".into());
    let mut kopf = [0_u8; 8];
    r.read_exact(&mut kopf)?;
    let le = match &kopf[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return Err(kaputt()),
    };
    let u16_aus = |b: &[u8]| {
        let a = [b[0], b[1]];
        if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    };
    let u32_aus = |b: &[u8]| {
        let a = [b[0], b[1], b[2], b[3]];
        if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    // 42 = TIFF; 0x4F52/0x5352 = Olympus ORF, 0x55 = Panasonic RW2 (gleiche IFD-Struktur).
    if !matches!(u16_aus(&kopf[2..4]), 42 | 0x4F52 | 0x5352 | 0x55) {
        return Err(kaputt());
    }
    let ifd0 = verzeichnis_lesen(r, u64::from(u32_aus(&kopf[4..8])), le)?;
    let mut exif = Exif::default();
    let text = |v: &RohWert| (v.typ == 2).then(|| ascii(&v.daten)).flatten();
    let rational = |v: &RohWert| {
        (v.typ == 5 && v.daten.len() >= 8)
            .then(|| [u32_aus(&v.daten[0..4]), u32_aus(&v.daten[4..8])])
            .filter(|[_, d]| *d != 0)
    };
    let short = |v: &RohWert| match v.typ {
        3 if v.daten.len() >= 2 => Some(u16_aus(&v.daten[0..2])),
        4 if v.daten.len() >= 4 => u16::try_from(u32_aus(&v.daten[0..4])).ok(),
        _ => None,
    };
    let mut exif_ifd = None;
    for (tag, v) in &ifd0 {
        match tag {
            271 => exif.make = text(v).unwrap_or_default(),
            272 => exif.model = text(v).unwrap_or_default(),
            34665 if v.daten.len() >= 4 && matches!(v.typ, 4 | 13) => {
                exif_ifd = Some(u32_aus(&v.daten[0..4]));
            }
            _ => (),
        }
    }
    if let Some(off) = exif_ifd {
        for (tag, v) in verzeichnis_lesen(r, u64::from(off), le)? {
            match tag {
                33434 => exif.exposure_time = rational(&v),
                33437 => exif.fnumber = rational(&v),
                34855 => exif.iso = short(&v),
                36867 => exif.date_time_original = text(&v),
                37386 => exif.focal_length = rational(&v),
                41989 => exif.focal_length_35mm = short(&v).filter(|f| *f > 0),
                42036 => exif.lens_model = text(&v),
                _ => (),
            }
        }
    }
    Ok(exif)
}

struct RohWert {
    typ: u16,
    daten: Vec<u8>,
}

fn verzeichnis_lesen<R: Read + Seek>(
    r: &mut R,
    off: u64,
    le: bool,
) -> Result<Vec<(u16, RohWert)>, KernFehler> {
    let u16_aus = |a: [u8; 2]| {
        if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    };
    let u32_aus = |a: [u8; 4]| {
        if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    r.seek(SeekFrom::Start(off))?;
    let mut n = [0_u8; 2];
    r.read_exact(&mut n)?;
    let anzahl = u16_aus(n);
    if anzahl > 1000 {
        return Err(KernFehler::Eingabe("TIFF-Verzeichnis zu groß".into()));
    }
    let mut roh = vec![0_u8; usize::from(anzahl) * 12];
    r.read_exact(&mut roh)?;
    let mut aus = Vec::new();
    for e in roh.as_chunks::<12>().0 {
        let tag = u16_aus([e[0], e[1]]);
        let typ = u16_aus([e[2], e[3]]);
        let anzahl = u64::from(u32_aus([e[4], e[5], e[6], e[7]]));
        let groesse = match typ {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => continue,
        };
        let laenge = anzahl.saturating_mul(groesse);
        // Nur kleine Werte interessieren (Texte, Brüche); große Blöcke überspringen.
        let Ok(laenge) = usize::try_from(laenge) else {
            continue;
        };
        if laenge > 64 * 1024 {
            continue;
        }
        let daten = if laenge <= 4 {
            e[8..8 + laenge].to_vec()
        } else {
            let zurueck = r.stream_position()?;
            r.seek(SeekFrom::Start(u64::from(u32_aus([
                e[8], e[9], e[10], e[11],
            ]))))?;
            let mut d = vec![0_u8; laenge];
            let gelesen = r.read_exact(&mut d);
            r.seek(SeekFrom::Start(zurueck))?;
            if gelesen.is_err() {
                continue;
            }
            d
        };
        aus.push((tag, RohWert { typ, daten }));
    }
    Ok(aus)
}

fn ascii(daten: &[u8]) -> Option<String> {
    let ende = daten.iter().position(|b| *b == 0).unwrap_or(daten.len());
    let s = String::from_utf8_lossy(&daten[..ende]).trim().to_owned();
    (!s.is_empty()).then_some(s)
}

// ---------------------------------------------------------------- IFD schreiben

enum Wert {
    Ascii(String),
    Short(Vec<u16>),
    Long(Vec<u32>),
    Rational(Vec<[u32; 2]>),
    Undefined(Vec<u8>),
}

struct Eintrag {
    tag: u16,
    wert: Wert,
}

fn eintrag(tag: u16, wert: Wert) -> Eintrag {
    Eintrag { tag, wert }
}

impl Wert {
    /// Feldtyp, Anzahl und Bytes (Little Endian).
    fn kodieren(&self) -> (u16, Vec<u8>, usize) {
        match self {
            Self::Ascii(s) => {
                let mut b: Vec<u8> = s.bytes().filter(|c| *c != 0).collect();
                b.push(0);
                let n = b.len();
                (2, b, n)
            }
            Self::Short(v) => (3, v.iter().flat_map(|x| x.to_le_bytes()).collect(), v.len()),
            Self::Long(v) => (4, v.iter().flat_map(|x| x.to_le_bytes()).collect(), v.len()),
            Self::Rational(v) => (
                5,
                v.iter()
                    .flat_map(|[n, d]| n.to_le_bytes().into_iter().chain(d.to_le_bytes()))
                    .collect(),
                v.len(),
            ),
            Self::Undefined(v) => (7, v.clone(), v.len()),
        }
    }
}

fn zu_u32(v: usize) -> Result<u32, KernFehler> {
    u32::try_from(v).map_err(|_| KernFehler::Eingabe("Bild zu groß für TIFF (über 4 GiB)".into()))
}

/// Serialisiert ein IFD, das an Dateiposition `offset` liegt. Werte über 4 Byte folgen
/// direkt dahinter, auf gerade Positionen ausgerichtet. Kein Folgeverzeichnis.
fn ifd_bytes(eintraege: &mut [Eintrag], offset: u32) -> Result<Vec<u8>, KernFehler> {
    eintraege.sort_by_key(|e| e.tag);
    let n = eintraege.len();
    let kopf = 2 + 12 * n + 4;
    let daten_start = offset as usize + kopf;
    let mut ifd = Vec::with_capacity(kopf);
    let mut daten = Vec::new();
    ifd.extend_from_slice(
        &u16::try_from(n)
            .map_err(|_| KernFehler::Eingabe("zu viele TIFF-Tags".into()))?
            .to_le_bytes(),
    );
    for e in eintraege.iter() {
        let (typ, mut bytes, anzahl) = e.wert.kodieren();
        ifd.extend_from_slice(&e.tag.to_le_bytes());
        ifd.extend_from_slice(&typ.to_le_bytes());
        ifd.extend_from_slice(&zu_u32(anzahl)?.to_le_bytes());
        if bytes.len() <= 4 {
            bytes.resize(4, 0);
            ifd.extend_from_slice(&bytes);
        } else {
            ifd.extend_from_slice(&zu_u32(daten_start + daten.len())?.to_le_bytes());
            daten.extend_from_slice(&bytes);
            if daten.len() % 2 == 1 {
                daten.push(0);
            }
        }
    }
    ifd.extend_from_slice(&0_u32.to_le_bytes());
    ifd.extend_from_slice(&daten);
    Ok(ifd)
}

/// IFD0-Einträge für Hersteller, Modell, Ausrichtung und Software.
fn ifd0_basis(exif: &Exif) -> Vec<Eintrag> {
    let mut v = Vec::new();
    if !exif.make.is_empty() {
        v.push(eintrag(271, Wert::Ascii(exif.make.clone())));
    }
    if !exif.model.is_empty() {
        v.push(eintrag(272, Wert::Ascii(exif.model.clone())));
    }
    v.push(eintrag(274, Wert::Short(vec![1])));
    v.push(eintrag(305, Wert::Ascii(SOFTWARE.to_owned())));
    v
}

/// Einträge des EXIF-Unterverzeichnisses.
fn exif_eintraege(exif: &Exif) -> Vec<Eintrag> {
    let mut v = Vec::new();
    for (tag, wert) in [
        (33434, exif.exposure_time),
        (33437, exif.fnumber),
        (37386, exif.focal_length),
    ] {
        if let Some(r) = wert.filter(|[_, d]| *d != 0) {
            v.push(eintrag(tag, Wert::Rational(vec![r])));
        }
    }
    if let Some(iso) = exif.iso {
        v.push(eintrag(34855, Wert::Short(vec![iso])));
    }
    if let Some(f) = exif.focal_length_35mm {
        v.push(eintrag(41989, Wert::Short(vec![f])));
    }
    if let Some(t) = &exif.date_time_original {
        v.push(eintrag(36867, Wert::Ascii(t.clone())));
    }
    if let Some(o) = &exif.lens_model {
        v.push(eintrag(42036, Wert::Ascii(o.clone())));
    }
    v.push(eintrag(36864, Wert::Undefined(b"0230".to_vec())));
    v.push(eintrag(40960, Wert::Undefined(b"0100".to_vec())));
    // Das Ergebnis der Engine ist sRGB16; ColorSpace 1 = sRGB.
    v.push(eintrag(40961, Wert::Short(vec![1])));
    v
}

/// Bildmaße im EXIF-Verzeichnis (`PixelXDimension`/`PixelYDimension`); in TIFF nicht
/// erlaubt, dort stehen die Maße im IFD0.
fn exif_masse((breite, hoehe): (u32, u32)) -> Vec<Eintrag> {
    vec![
        eintrag(40962, Wert::Long(vec![breite])),
        eintrag(40963, Wert::Long(vec![hoehe])),
    ]
}

/// IFD0 an `offset` mit Zeiger auf das direkt folgende EXIF-Verzeichnis, das die Felder
/// aus `exif` und zusätzlich `zusatz` enthält.
fn ifd0_und_exif(
    mut ifd0: Vec<Eintrag>,
    exif: &Exif,
    zusatz: Vec<Eintrag>,
    offset: u32,
) -> Result<Vec<u8>, KernFehler> {
    ifd0.push(eintrag(34665, Wert::Long(vec![0])));
    let laenge = ifd_bytes(&mut ifd0, offset)?.len();
    let exif_off = zu_u32(offset as usize + laenge)?;
    if let Some(z) = ifd0.iter_mut().find(|e| e.tag == 34665) {
        z.wert = Wert::Long(vec![exif_off]);
    }
    let mut aus = ifd_bytes(&mut ifd0, offset)?;
    let mut exif_ifd = exif_eintraege(exif);
    exif_ifd.extend(zusatz);
    aus.extend(ifd_bytes(&mut exif_ifd, exif_off)?);
    Ok(aus)
}

/// EXIF als TIFF-Struktur ohne `Exif\0\0`-Präfix, wie `image` sie für JPEG/PNG erwartet.
/// Für JPEG kommen die dort verlangten Felder `YCbCrPositioning` und `ComponentsConfiguration` dazu.
fn exif_blob(exif: &Exif, masse: (u32, u32), jpeg: bool) -> Result<Vec<u8>, KernFehler> {
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(&8_u32.to_le_bytes());
    let mut ifd0 = ifd0_basis(exif);
    let mut zusatz = exif_masse(masse);
    if jpeg {
        ifd0.push(eintrag(531, Wert::Short(vec![1])));
        zusatz.push(eintrag(37121, Wert::Undefined(vec![1, 2, 3, 0])));
    }
    b.extend(ifd0_und_exif(ifd0, exif, zusatz, 8)?);
    Ok(b)
}

// ---------------------------------------------------------------- TIFF schreiben

/// Zielgröße eines unkomprimierten Streifens.
const STREIFEN_BYTES: usize = 512 * 1024;

fn tiff_schreiben<W: Write + Seek>(
    w: &mut W,
    bild: &Bild16,
    exif: &Exif,
) -> Result<(), KernFehler> {
    let breite = bild.width();
    let hoehe = bild.height();
    let zeile = breite as usize * 3;
    if zeile == 0 || hoehe == 0 {
        return Err(KernFehler::Eingabe("Ergebnisbild ist leer".into()));
    }
    let zeilen_je_streifen = (STREIFEN_BYTES / (zeile * 2)).clamp(1, hoehe as usize);
    let roh = bild.as_raw();
    let streifen: Vec<&[u16]> = roh.chunks(zeile * zeilen_je_streifen).collect();
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);

    w.write_all(b"II*\0\0\0\0\0")?;
    let mut pos: usize = 8;
    let mut offsets = Vec::with_capacity(streifen.len());
    let mut laengen = Vec::with_capacity(streifen.len());
    // Je Durchgang so viele Streifen wie Threads ×2: begrenzt den Speicher auf wenige MiB.
    for gruppe in streifen.chunks(threads * 2) {
        let gepackt: Vec<Vec<u8>> = std::thread::scope(|s| {
            let griffe: Vec<_> = gruppe
                .iter()
                .map(|st| s.spawn(move || zlib(&praediktor(st, zeile))))
                .collect();
            griffe
                .into_iter()
                .map(|g| g.join().unwrap_or_default())
                .collect()
        });
        for daten in gepackt {
            if daten.is_empty() {
                return Err(KernFehler::Eingabe(
                    "TIFF-Kompression fehlgeschlagen".into(),
                ));
            }
            offsets.push(zu_u32(pos)?);
            laengen.push(zu_u32(daten.len())?);
            w.write_all(&daten)?;
            pos += daten.len();
        }
    }
    if pos % 2 == 1 {
        w.write_all(&[0])?;
        pos += 1;
    }
    let ifd0_off = zu_u32(pos)?;
    let mut ifd0 = ifd0_basis(exif);
    ifd0.extend([
        eintrag(256, Wert::Long(vec![breite])),
        eintrag(257, Wert::Long(vec![hoehe])),
        eintrag(258, Wert::Short(vec![16, 16, 16])),
        eintrag(259, Wert::Short(vec![8])),
        eintrag(262, Wert::Short(vec![2])),
        eintrag(273, Wert::Long(offsets)),
        eintrag(277, Wert::Short(vec![3])),
        eintrag(278, Wert::Long(vec![zu_u32(zeilen_je_streifen)?])),
        eintrag(279, Wert::Long(laengen)),
        eintrag(282, Wert::Rational(vec![[72, 1]])),
        eintrag(283, Wert::Rational(vec![[72, 1]])),
        eintrag(284, Wert::Short(vec![1])),
        eintrag(296, Wert::Short(vec![2])),
        eintrag(317, Wert::Short(vec![2])),
    ]);
    let ende = ifd0_und_exif(ifd0, exif, Vec::new(), ifd0_off)?;
    zu_u32(pos + ende.len())?;
    w.write_all(&ende)?;
    w.seek(SeekFrom::Start(4))?;
    w.write_all(&ifd0_off.to_le_bytes())?;
    w.seek(SeekFrom::End(0))?;
    Ok(())
}

/// Horizontaler TIFF-Prädiktor (2) je Zeile und Kanal, Ausgabe als Little-Endian-Bytes.
fn praediktor(werte: &[u16], zeile: usize) -> Vec<u8> {
    let mut aus = Vec::with_capacity(werte.len() * 2);
    for z in werte.chunks(zeile) {
        for (i, v) in z.iter().enumerate() {
            let d = if i >= 3 { v.wrapping_sub(z[i - 3]) } else { *v };
            aus.extend_from_slice(&d.to_le_bytes());
        }
    }
    aus
}

// ---------------------------------------------------------------- Deflate (zlib)

const LAENGE_BASIS: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LAENGE_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const ABSTAND_BASIS: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const ABSTAND_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const FENSTER: usize = 32 * 1024;
const HASH_BITS: u32 = 15;
const KETTE: usize = 24;
const MAX_TREFFER: usize = 258;

struct Bitschreiber {
    aus: Vec<u8>,
    puffer: u64,
    bits: u32,
}

impl Bitschreiber {
    /// Schreibt `anzahl` Bits von `wert`, niederwertigstes zuerst.
    fn bits(&mut self, wert: u32, anzahl: u32) {
        self.puffer |= u64::from(wert) << self.bits;
        self.bits += anzahl;
        while self.bits >= 8 {
            self.aus.push(self.puffer.to_le_bytes()[0]);
            self.puffer >>= 8;
            self.bits -= 8;
        }
    }
    /// Huffman-Codes stehen höchstwertiges Bit zuerst im Strom.
    fn code(&mut self, code: u32, laenge: u32) {
        self.bits(code.reverse_bits() >> (32 - laenge), laenge);
    }
    fn literal(&mut self, v: u16) {
        let v = u32::from(v);
        match v {
            0..=143 => self.code(0x30 + v, 8),
            144..=255 => self.code(0x190 + v - 144, 9),
            256..=279 => self.code(v - 256, 7),
            _ => self.code(0xC0 + v - 280, 8),
        }
    }
    fn treffer(&mut self, laenge: u16, abstand: u16) {
        let li = LAENGE_BASIS.partition_point(|b| *b <= laenge) - 1;
        self.literal(257 + u16::try_from(li).unwrap_or(0));
        self.bits(
            u32::from(laenge - LAENGE_BASIS[li]),
            u32::from(LAENGE_EXTRA[li]),
        );
        let ai = ABSTAND_BASIS.partition_point(|b| *b <= abstand) - 1;
        self.code(u32::try_from(ai).unwrap_or(0), 5);
        self.bits(
            u32::from(abstand - ABSTAND_BASIS[ai]),
            u32::from(ABSTAND_EXTRA[ai]),
        );
    }
}

fn hash(d: &[u8]) -> usize {
    let v = u32::from(d[0]) | (u32::from(d[1]) << 8) | (u32::from(d[2]) << 16);
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// zlib-Strom (RFC 1950) mit einem Deflate-Block fester Huffman-Codes (RFC 1951),
/// LZ77 gierig über Hash-Ketten begrenzter Tiefe.
fn zlib(daten: &[u8]) -> Vec<u8> {
    let mut w = Bitschreiber {
        aus: Vec::with_capacity(daten.len() / 2 + 64),
        puffer: 0,
        bits: 0,
    };
    w.aus.extend_from_slice(&[0x78, 0x01]);
    w.bits(1, 1); // BFINAL
    w.bits(1, 2); // BTYPE = 01, feste Codes
    let mut kopf = vec![usize::MAX; 1 << HASH_BITS];
    let mut vorher = vec![usize::MAX; FENSTER];
    let mut i = 0;
    let n = daten.len();
    let einfuegen = |pos: usize, kopf: &mut Vec<usize>, vorher: &mut Vec<usize>| {
        if pos + 3 <= n {
            let h = hash(&daten[pos..]);
            vorher[pos % FENSTER] = kopf[h];
            kopf[h] = pos;
        }
    };
    while i < n {
        let mut beste_laenge = 0;
        let mut bester_abstand = 0;
        if i + 3 <= n {
            let mut kandidat = kopf[hash(&daten[i..])];
            let grenze = (n - i).min(MAX_TREFFER);
            let mut schritte = 0;
            while kandidat != usize::MAX && i - kandidat <= FENSTER && schritte < KETTE {
                let l = daten[kandidat..]
                    .iter()
                    .zip(&daten[i..i + grenze])
                    .take_while(|(a, b)| a == b)
                    .count();
                if l > beste_laenge {
                    beste_laenge = l;
                    bester_abstand = i - kandidat;
                    if l == grenze {
                        break;
                    }
                }
                let naechster = vorher[kandidat % FENSTER];
                if naechster == usize::MAX || naechster >= kandidat {
                    break;
                }
                kandidat = naechster;
                schritte += 1;
            }
        }
        if beste_laenge >= 3 {
            w.treffer(
                u16::try_from(beste_laenge).unwrap_or(3),
                u16::try_from(bester_abstand).unwrap_or(1),
            );
            for p in i..i + beste_laenge {
                einfuegen(p, &mut kopf, &mut vorher);
            }
            i += beste_laenge;
        } else {
            w.literal(u16::from(daten[i]));
            einfuegen(i, &mut kopf, &mut vorher);
            i += 1;
        }
    }
    w.literal(256);
    if w.bits > 0 {
        w.bits(0, 8 - w.bits);
    }
    w.aus.extend_from_slice(&adler32(daten).to_be_bytes());
    w.aus
}

fn adler32(daten: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for block in daten.chunks(5552) {
        for &x in block {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

// ---------------------------------------------------------------- Veröffentlichen

/// Temporäre Datei im Zielordner; wird beim Verlassen entfernt.
struct TempDatei {
    pfad: PathBuf,
    datei: File,
}

static ZAEHLER: AtomicU64 = AtomicU64::new(0);

impl TempDatei {
    fn neu(ordner: &Path, ziel: &Path) -> Result<Self, KernFehler> {
        let name = ziel
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let pfad = ordner.join(format!(
            ".{name}.{}-{}.tmp",
            std::process::id(),
            ZAEHLER.fetch_add(1, Ordering::Relaxed)
        ));
        let datei = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pfad)?;
        Ok(Self { pfad, datei })
    }

    /// Veröffentlicht wie die Engine (`fokus_stapler::atomar::veroeffentlichen`): Hardlink,
    /// der atomar an einem vorhandenen Ziel scheitert; auf Dateisystemen ohne Hardlinks
    /// (vfat/exFAT melden EPERM) Umbenennen mit `RENAME_NOREPLACE`. Nur wo der Kern das
    /// für das Dateisystem ablehnt, bleibt Prüfen und Umbenennen mit kleinem Zeitfenster.
    fn veroeffentlichen(&self, ziel: &Path) -> Result<(), KernFehler> {
        match fokus_stapler::atomar::veroeffentlichen(
            &self.pfad,
            ziel,
            fokus_stapler::atomar::Rueckfall::Umbenennen,
        ) {
            Ok(()) => Ok(()),
            Err(f) if f.kind() == io::ErrorKind::AlreadyExists => Err(vorhanden(ziel)),
            Err(f) => Err(f.into()),
        }
    }
}

impl Drop for TempDatei {
    fn drop(&mut self) {
        // Nach rename gibt es die Datei nicht mehr; das ist kein Fehler.
        let _ = fs::remove_file(&self.pfad);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordnername_wird_dateinamensicher() {
        assert_eq!(dateinamensicher("a/b:c*?"), "a_b_c__");
        assert_eq!(dateinamensicher("  ..  "), ERSATZNAME);
        assert_eq!(dateinamensicher("Käfer 1."), "Käfer 1");
        assert_eq!(dateinamensicher(&"x".repeat(300)).chars().count(), 100);
    }

    #[test]
    fn adler32_wie_rfc_beispiel() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
