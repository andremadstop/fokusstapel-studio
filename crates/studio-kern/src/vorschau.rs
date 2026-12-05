//! Miniaturen und Schärfewert je Quellbild, im Hintergrund und zwischengespeichert.
//!
//! JPEG/TIFF/PNG liest `image`; RAW-Dateien liefern zuerst ihre eingebettete JPEG-Vorschau,
//! sonst entwickelt `fokus_stapler` das Bild und es wird verkleinert. 16-Bit- und
//! Gleitkommabilder werden sauber auf 8 Bit sRGB gebracht. Miniaturen liegen als PNG im
//! Cache, Schlüssel ist Pfad + Dateigröße + Änderungszeit + Kantenlänge + EXIF-Orientierung.
//!
//! Alle Bilder stehen in der Lage ihrer EXIF-Orientierung, wie in der Stapel-Engine
//! (`fokus_stapler::reihe::dekodieren`, `fokus_stapler::entwickeln`): Quellbild,
//! Miniatur und Ergebnis liegen gleich. Die eingebetteten JPEG-Vorschauen einer RAW sind
//! ungedreht gespeichert und tragen keine eigene Orientierung (geprüft an einer
//! Canon-CR3 mit „Rotate 270 CW“: Vorschau 1620 × 1080, große Vorschau 6240 × 4160, beide
//! quer); sie bekommen die Orientierung der RAW-Datei.
use crate::KernFehler;
use image::{DynamicImage, ImageFormat, ImageReader, RgbaImage};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Kleines RGBA-Bild für die Oberfläche (8 Bit, sRGB).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Miniatur {
    pub breite: u32,
    pub hoehe: u32,
    pub rgba: Vec<u8>,
}

/// Höchstens so viele Messpunkte entlang der langen Kante nimmt [`schaerfe`] (Messraster
/// ≤ 512 px). Gemessen wird an jedem Rasterpunkt in Originalauflösung, nicht auf einer
/// Verkleinerung: Ein Flächenfilter um Faktor 10 würde feine Struktur wegmitteln, und der
/// Wert hinge dann von der Strukturgröße ab statt vom Fokus.
pub const SCHAERFE_KANTE: u32 = 512;

/// Schwelle des lokalen Kontrasts (Spannweite der Helligkeit im 3×3-Fenster, 0..1),
/// ab der ein Messpunkt als scharf zählt. Fest und nicht je Bild normiert, damit ein ganz
/// unscharfes Bild nicht so scharf aussieht wie ein scharfes.
pub const SCHAERFE_SCHWELLE: f32 = 0.08;

/// Steilheit: Ein Messpunkt zählt nur, wenn die 3×3-Spannweite mindestens diesen Anteil
/// der Spannweite im 7×7-Umfeld erreicht. Eine weichgezeichnete Kante wird zur breiten
/// Rampe; ohne diese Bedingung sähen mehr Punkte mäßigen Kontrast als bei der scharfen
/// Kante, und grobe Struktur wirkte unscharf schärfer als scharf.
pub const SCHAERFE_STEILHEIT: f32 = 0.5;

/// Radius des Umfelds für [`SCHAERFE_STEILHEIT`] (7×7).
const UMFELD: usize = 3;

/// Lädt ein Bild verkleinert auf lange Kante `kante` (RAW: eingebettete Vorschau, wenn vorhanden).
///
/// Kleinere Bilder werden nicht vergrößert. Die EXIF-Orientierung wird wie in der
/// Stapel-Engine angewendet, damit Quellbild und Ergebnis gleich liegen.
///
/// # Errors
/// Datei nicht lesbar oder Format unbekannt.
pub fn miniatur(pfad: &Path, kante: u32) -> Result<Miniatur, KernFehler> {
    if kante == 0 {
        return Err(KernFehler::Eingabe(
            "Kantenlänge der Miniatur muss größer als 0 sein".into(),
        ));
    }
    let meta = fs::metadata(pfad)?;
    let lage = lage_oder_aufrecht(pfad);
    let cache = cache_datei(pfad, &meta, kante, lage);
    if let Some(m) = cache.as_deref().and_then(cache_lesen) {
        return Ok(m);
    }
    let bild = nach_rgba8(laden_verkleinert_in(pfad, kante, Some(lage))?);
    let m = Miniatur {
        breite: bild.width(),
        hoehe: bild.height(),
        rgba: bild.into_raw(),
    };
    if let Some(c) = cache {
        cache_schreiben(&c, &m);
    }
    Ok(m)
}

/// Lädt ein Bild in voller Größe für die große Ansicht (8 Bit sRGB), ohne Cache.
///
/// Anders als [`miniatur`] wird nichts zwischengespeichert: Ein Vollbild im
/// Miniaturen-Cache wäre so groß wie das Original. RAW-Dateien liefern ihre größte
/// eingebettete Vorschau, sonst entwickelt `fokus_stapler` das Bild in voller Auflösung.
/// Die EXIF-Orientierung wird wie bei [`miniatur`] angewendet.
///
/// # Errors
/// Datei nicht lesbar oder Format unbekannt.
pub fn vollbild(pfad: &Path) -> Result<Miniatur, KernFehler> {
    let bild = nach_rgba8(laden_verkleinert(pfad, u32::MAX)?);
    Ok(Miniatur {
        breite: bild.width(),
        hoehe: bild.height(),
        rgba: bild.into_raw(),
    })
}

/// Anteil scharfer Fläche 0..1 (lokaler Kontrast über Schwelle).
///
/// Das Bild wird in voller Auflösung gelesen (RAW: größte eingebettete Vorschau, sonst
/// entwickelt) und auf einem Raster mit höchstens [`SCHAERFE_KANTE`] Punkten entlang der
/// langen Kante abgetastet. An jedem Rasterpunkt zählt die Spannweite der Helligkeit im
/// 3×3-Fenster der Originalpixel; der Wert ist der Anteil der Punkte über
/// [`SCHAERFE_SCHWELLE`], deren Kontrast zugleich steil ist ([`SCHAERFE_STEILHEIT`]).
/// Eine einfarbige Fläche ergibt 0. Nicht zwischengespeichert: Der Wert gehört in
/// [`crate::sitzung::Quellbild::schaerfe`].
///
/// # Errors
/// Datei nicht lesbar.
pub fn schaerfe(pfad: &Path) -> Result<f32, KernFehler> {
    Ok(schaerfe_bild(&laden_verkleinert(pfad, u32::MAX)?))
}

/// Schärfewert eines geladenen Bildes in Originalauflösung (siehe [`schaerfe`]).
#[must_use]
pub fn schaerfe_bild(bild: &DynamicImage) -> f32 {
    let grau = match bild {
        DynamicImage::ImageLuma8(g) => {
            return anteil_scharf(g.width() as usize, g.height() as usize, |i| {
                f32::from(g.as_raw()[i]) / 255.0
            });
        }
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            DynamicImage::ImageRgba8(nach_rgba8(bild.clone())).into_luma8()
        }
        andere => andere.to_luma8(),
    };
    anteil_scharf(grau.width() as usize, grau.height() as usize, |i| {
        f32::from(grau.as_raw()[i]) / 255.0
    })
}

/// Schärfewert einer bereits geladenen Miniatur, gemessen in deren Auflösung
/// (siehe [`schaerfe`]; bei Miniaturen über [`SCHAERFE_KANTE`] ebenfalls im Raster).
#[must_use]
pub fn schaerfe_von(m: &Miniatur) -> f32 {
    let (b, h) = (m.breite as usize, m.hoehe as usize);
    if m.rgba.len() < b * h * 4 {
        return 0.0;
    }
    anteil_scharf(b, h, |i| {
        let p = &m.rgba[i * 4..i * 4 + 3];
        (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.0
    })
}

/// Anteil der Rasterpunkte, deren 3×3-Spannweite über der Schwelle liegt und mindestens
/// [`SCHAERFE_STEILHEIT`] der 7×7-Spannweite erreicht. `hell(i)` liefert
/// die Helligkeit 0..1 des Pixels mit Index `i = y·b + x`.
fn anteil_scharf(b: usize, h: usize, hell: impl Fn(usize) -> f32) -> f32 {
    if b < 3 || h < 3 {
        return 0.0;
    }
    let schritt = b.max(h).div_ceil(SCHAERFE_KANTE as usize).max(1);
    // Je Rasterzelle ein fest gewürfelter Punkt statt immer derselben Ecke: Ein starres
    // Raster tastet periodische Struktur (Blöcke, Sensormuster) sonst immer an derselben
    // Phase ab und sieht dann nur Flächen oder nur Kanten.
    let versatz = |cx: usize, cy: usize| {
        let mut z = (cx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (cy as u64);
        z = (z ^ (z >> 31)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 29;
        // Rest kleiner als `schritt`, passt also in usize.
        #[allow(clippy::cast_possible_truncation)]
        let r = (z % schritt as u64) as usize;
        r
    };
    let (mut scharf, mut gesamt) = (0u64, 0u64);
    for (cy, y0) in (1..h - 1).step_by(schritt).enumerate() {
        for (cx, x0) in (1..b - 1).step_by(schritt).enumerate() {
            let (x, y) = if schritt == 1 {
                (x0, y0)
            } else {
                let x = (x0 + versatz(cx, cy)).min(b - 2);
                let y = (y0 + versatz(cy.wrapping_add(0x5EED), cx)).min(h - 2);
                (x, y)
            };
            let spannweite = |r: usize| {
                let mut klein = f32::MAX;
                let mut gross = f32::MIN;
                for yy in y.saturating_sub(r)..=(y + r).min(h - 1) {
                    for xx in x.saturating_sub(r)..=(x + r).min(b - 1) {
                        let wert = hell(yy * b + xx);
                        klein = klein.min(wert);
                        gross = gross.max(wert);
                    }
                }
                gross - klein
            };
            gesamt += 1;
            let nah = spannweite(1);
            if nah > SCHAERFE_SCHWELLE && nah >= SCHAERFE_STEILHEIT * spannweite(UMFELD) {
                scharf += 1;
            }
        }
    }
    // Zählungen bis wenige Millionen Punkte sind in f64 exakt; Anteil 0..1, f32 genügt.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let anteil = (scharf as f64 / gesamt.max(1) as f64) as f32;
    anteil
}

/// Cache-Ordner für Miniaturen (`$XDG_CACHE_HOME/fokusstapel-studio/miniaturen`).
///
/// Ohne `XDG_CACHE_HOME` unter `~/.cache`. `None`, wenn auch `HOME` fehlt.
#[must_use]
pub fn cache_ordner() -> Option<PathBuf> {
    let basis = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".cache"))
        })?;
    Some(basis.join("fokusstapel-studio/miniaturen"))
}

/// Cache-Datei für Pfad + Größe + Änderungszeit + Kante + EXIF-Orientierung.
///
/// Version 2: Miniaturen stehen in der Lage ihrer EXIF-Orientierung; ungedrehte
/// Miniaturen der Version 1 werden nicht mehr gefunden. Die Orientierung steht im
/// Schlüssel, weil ein Werkzeug sie ändern kann, ohne Größe und Änderungszeit zu ändern
/// (etwa `exiftool -P`).
fn cache_datei(pfad: &Path, meta: &fs::Metadata, kante: u32, lage: u8) -> Option<PathBuf> {
    let ordner = cache_ordner()?;
    let voll = pfad.canonicalize().ok()?;
    let zeit = meta
        .modified()
        .ok()
        .and_then(|z| z.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let mut h = Sha256::new();
    h.update(b"miniatur-v2\0");
    h.update(voll.as_os_str().as_encoded_bytes());
    h.update(format!("\0{}\0{zeit}\0{kante}\0{lage}", meta.len()).as_bytes());
    let name = h
        .finalize()
        .iter()
        .take(16)
        .fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            // Schreiben in einen String kann nicht scheitern.
            let _ = write!(s, "{b:02x}");
            s
        });
    Some(ordner.join(format!("{name}.png")))
}

fn cache_lesen(datei: &Path) -> Option<Miniatur> {
    let bild = fokus_stapler::reihe::bildleser(datei)
        .ok()?
        .decode()
        .ok()?
        .into_rgba8();
    Some(Miniatur {
        breite: bild.width(),
        hoehe: bild.height(),
        rgba: bild.into_raw(),
    })
}

/// Schreibt die Miniatur atomar in den Cache; Fehler sind unkritisch und werden übergangen.
fn cache_schreiben(datei: &Path, m: &Miniatur) {
    static ZAEHLER: AtomicU64 = AtomicU64::new(0);
    let Some(ordner) = datei.parent() else {
        return;
    };
    if fs::create_dir_all(ordner).is_err() {
        return;
    }
    let Some(bild) = RgbaImage::from_raw(m.breite, m.hoehe, m.rgba.clone()) else {
        return;
    };
    let temp = ordner.join(format!(
        ".{}-{}.png.tmp",
        std::process::id(),
        ZAEHLER.fetch_add(1, Ordering::Relaxed)
    ));
    if bild.save_with_format(&temp, ImageFormat::Png).is_err() || fs::rename(&temp, datei).is_err()
    {
        // Cache ist nur Beschleunigung: halbe Datei wegräumen, sonst nichts.
        let _ = fs::remove_file(&temp);
    }
}

fn laden_verkleinert(pfad: &Path, kante: u32) -> Result<DynamicImage, KernFehler> {
    laden_verkleinert_in(pfad, kante, None)
}

/// Wie [`laden_verkleinert`]; `lage` ist die schon gelesene EXIF-Orientierung einer RAW
/// (sonst wird sie bei Bedarf gelesen).
fn laden_verkleinert_in(
    pfad: &Path,
    kante: u32,
    lage: Option<u8>,
) -> Result<DynamicImage, KernFehler> {
    if fokus_stapler::reihe::ist_roh(pfad) {
        if let Some(b) = eingebettete_vorschau(pfad, kante) {
            let lage = lage.unwrap_or_else(|| lage_oder_aufrecht(pfad));
            return Ok(verkleinern(vorschau_drehen(b, lage), kante));
        }
        return roh_entwickeln(pfad, kante);
    }
    // Einheitliche Grenzen der Engine (45-MP-TIFFs mit 16 Bit überschreiten die
    // Standardgrenze des `image`-Crates) und dieselbe Drehung wie beim Stapeln.
    let bild = fokus_stapler::reihe::dekodieren(pfad)
        .map_err(|e| KernFehler::Eingabe(format!("{} nicht lesbar: {e}", pfad.display())))?;
    Ok(verkleinern(bild, kante))
}

/// EXIF-Orientierung der Datei; sind die Metadaten nicht lesbar, 1 (aufrecht). Eine RAW,
/// deren Metadaten rawler nicht versteht, zeigt so wenigstens ihre eingebettete Vorschau;
/// ein unlesbares Bild meldet sein Fehler beim Dekodieren.
fn lage_oder_aufrecht(pfad: &Path) -> u8 {
    fokus_stapler::reihe::orientierung(pfad).unwrap_or(1)
}

/// Bringt eine eingebettete RAW-Vorschau in die Lage der EXIF-Orientierung `lage` der
/// RAW-Datei. Eingebettete Vorschauen liegen ungedreht quer wie der Sensor; ist eine
/// schon hoch, obwohl die Orientierung eine Vierteldrehung verlangt, hat die Kamera sie
/// bereits gedreht, und sie bleibt, wie sie ist.
fn vorschau_drehen(mut bild: DynamicImage, lage: u8) -> DynamicImage {
    let Some(o) = image::metadata::Orientation::from_exif(lage) else {
        return bild;
    };
    if (5..=8).contains(&lage) && bild.height() > bild.width() {
        return bild;
    }
    bild.apply_orientation(o);
    bild
}

/// Verkleinert auf lange Kante `kante` (schneller Flächenfilter), vergrößert nie.
fn verkleinern(bild: DynamicImage, kante: u32) -> DynamicImage {
    if bild.width().max(bild.height()) <= kante {
        bild
    } else {
        bild.thumbnail(kante, kante)
    }
}

/// 8 Bit sRGB. 16-Bit-Bilder gelten als bereits sRGB-kodiert (gerundet skaliert),
/// Gleitkommabilder als linear (sRGB-Kennlinie angewendet).
fn nach_rgba8(bild: DynamicImage) -> RgbaImage {
    match bild {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            let mut f = bild.into_rgba32f();
            for p in f.pixels_mut() {
                for c in &mut p.0[..3] {
                    *c = srgb_kodieren(*c);
                }
            }
            DynamicImage::ImageRgba32F(f).to_rgba8()
        }
        andere => andere.into_rgba8(),
    }
}

fn srgb_kodieren(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Sucht eingebettete JPEG-Vorschauen in der RAW-Datei und dekodiert die kleinste,
/// deren lange Kante mindestens `kante` erreicht (sonst die größte).
fn eingebettete_vorschau(pfad: &Path, kante: u32) -> Option<DynamicImage> {
    const HOECHSTENS: usize = 256;
    let bytes = fs::read(pfad).ok()?;
    let mut kandidaten = Vec::new();
    let mut start = 0;
    while kandidaten.len() < HOECHSTENS {
        let Some(pos) = bytes[start..]
            .windows(3)
            .position(|w| w == [0xFF, 0xD8, 0xFF])
        else {
            break;
        };
        let versatz = start + pos;
        let leser = jpeg_leser(&bytes[versatz..]);
        if let Ok((b, h)) = leser.into_dimensions() {
            // Winzige Marker-Treffer (Fehlerkennungen, Symbolbilder) überspringen.
            if b >= 16 && h >= 16 {
                kandidaten.push((b.max(h), versatz));
            }
        }
        start = versatz + 3;
    }
    // Erst die passenden (≥ kante) aufsteigend, dann die kleineren absteigend.
    kandidaten.sort_by_key(|&(lang, _)| {
        if lang >= kante {
            (0, lang)
        } else {
            (1, u32::MAX - lang)
        }
    });
    kandidaten
        .into_iter()
        .find_map(|(_, versatz)| jpeg_leser(&bytes[versatz..]).decode().ok())
}

/// JPEG-Leser für eine eingebettete Vorschau, mit den Grenzen der Engine.
fn jpeg_leser(bytes: &[u8]) -> ImageReader<Cursor<&[u8]>> {
    let mut leser = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
    leser.limits(fokus_stapler::reihe::bild_grenzen());
    leser
}

/// RAW ohne brauchbare Vorschau: mit der Engine entwickeln, verkleinern und mit deren
/// Ausgabekurve (sRGB, Standardbelichtung) auf 8 Bit bringen.
fn roh_entwickeln(pfad: &Path, kante: u32) -> Result<DynamicImage, KernFehler> {
    let (bild, _) = fokus_stapler::entwickeln(pfad)?;
    let (b, h) = (
        u32::try_from(bild.breite).map_err(|_| KernFehler::Eingabe("Bild zu breit".into()))?,
        u32::try_from(bild.hoehe).map_err(|_| KernFehler::Eingabe("Bild zu hoch".into()))?,
    );
    // Ohne Kopie: `Vec<[f32; 3]>` wird in place zu `Vec<f32>`, das Bild liegt nur einmal
    // in voller Auflösung im Speicher.
    let flach: Vec<f32> = bild.rgb.into_flattened();
    let gross = image::Rgb32FImage::from_raw(b, h, flach)
        .ok_or_else(|| KernFehler::Eingabe("Entwickeltes Bild hat falsche Größe".into()))?;
    let klein = verkleinern(DynamicImage::ImageRgb32F(gross), kante).into_rgb32f();
    let ausgabe = fokus_stapler::Ausgabe::default();
    let mut ziel = RgbaImage::new(klein.width(), klein.height());
    for (q, z) in klein.pixels().zip(ziel.pixels_mut()) {
        let t = fokus_stapler::ausgabe::tonwert(q.0, &ausgabe);
        // 16 → 8 Bit gerundet; das Ergebnis liegt sicher in 0..=255.
        #[allow(clippy::cast_possible_truncation)]
        let acht = t.map(|v| ((u32::from(v) + 128) / 257) as u8);
        z.0 = [acht[0], acht[1], acht[2], 255];
    }
    Ok(DynamicImage::ImageRgba8(ziel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einfarbig_ist_unscharf() {
        let m = Miniatur {
            breite: 10,
            hoehe: 10,
            rgba: vec![128; 400],
        };
        assert!(schaerfe_von(&m).abs() < f32::EPSILON);
    }

    #[test]
    fn roh_endungen() {
        assert!(fokus_stapler::reihe::ist_roh(Path::new("a.CR3")));
        assert!(fokus_stapler::reihe::ist_roh(Path::new("a.nef")));
        assert!(!fokus_stapler::reihe::ist_roh(Path::new("a.JPG")));
        assert!(!fokus_stapler::reihe::ist_roh(Path::new("a.tiff")));
    }

    /// Auf Abruf an einer echten, per EXIF gedrehten RAW (`FOKUSSTAPEL_ECHT_RAW`):
    /// Eingebettete Vorschau und entwickeltes Bild liegen gleich. Beide werden auf
    /// 48 px verkleinert und als Helligkeit korreliert; die eingebettete Vorschau muss
    /// dem entwickelten Bild deutlich ähnlicher sein als ihre um 180° gedrehte Fassung.
    #[test]
    #[ignore = "braucht eine echte RAW-Datei (FOKUSSTAPEL_ECHT_RAW)"]
    #[expect(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "Test auf Abruf: Fehlschlag meldet sich per Panik; Maße einer Kamera-RAW passen in u32, Pixelzahl genau genug in f64"
    )]
    fn eingebettete_vorschau_liegt_wie_das_entwickelte_bild() {
        let pfad = std::path::PathBuf::from(
            std::env::var_os("FOKUSSTAPEL_ECHT_RAW").expect("FOKUSSTAPEL_ECHT_RAW"),
        );
        let lage = fokus_stapler::reihe::orientierung(&pfad).unwrap();
        let vorschau = vorschau_drehen(eingebettete_vorschau(&pfad, 48).unwrap(), lage);
        // Linear entwickelt und auf das hellste Pixel normiert: Die Ausgabekurve der App
        // (`roh_entwickeln`) brennt die kleine Vorschau dieser Reihe fast weiß aus.
        let (bild, _) = fokus_stapler::entwickeln(&pfad).unwrap();
        let hell = bild
            .rgb
            .iter()
            .flatten()
            .fold(f32::MIN_POSITIVE, |m, v| m.max(*v));
        let flach: Vec<f32> = bild.rgb.iter().flatten().map(|v| v / hell).collect();
        let entwickelt = DynamicImage::ImageRgb32F(
            image::Rgb32FImage::from_raw(bild.breite as u32, bild.hoehe as u32, flach).unwrap(),
        );
        let grau = |b: &DynamicImage| {
            b.resize_exact(32, 48, image::imageops::FilterType::Triangle)
                .to_luma8()
        };
        let (v, e) = (grau(&vorschau), grau(&entwickelt));
        let mut gedreht = vorschau.clone();
        gedreht.apply_orientation(image::metadata::Orientation::Rotate180);
        let g = grau(&gedreht);
        // Normierte Korrelation: Die Tonkurven von Kamera-JPEG und Entwicklung weichen ab.
        let korrelation = |a: &image::GrayImage, b: &image::GrayImage| -> f64 {
            let n = a.as_raw().len() as f64;
            let mittel =
                |x: &image::GrayImage| x.as_raw().iter().map(|&v| f64::from(v)).sum::<f64>() / n;
            let (ma, mb) = (mittel(a), mittel(b));
            let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
            for (x, y) in a.as_raw().iter().zip(b.as_raw()) {
                let (dx, dy) = (f64::from(*x) - ma, f64::from(*y) - mb);
                ab += dx * dy;
                aa += dx * dx;
                bb += dy * dy;
            }
            ab / (aa * bb).sqrt().max(f64::MIN_POSITIVE)
        };
        eprintln!(
            "Lage {lage}, Vorschau {}×{}, entwickelt {}×{}, Korrelation {:.3} gegen 180° {:.3}",
            vorschau.width(),
            vorschau.height(),
            entwickelt.width(),
            entwickelt.height(),
            korrelation(&v, &e),
            korrelation(&g, &e)
        );
        assert_eq!(
            vorschau.width() > vorschau.height(),
            entwickelt.width() > entwickelt.height()
        );
        assert!(korrelation(&v, &e) > korrelation(&g, &e) + 0.2);
    }
}
