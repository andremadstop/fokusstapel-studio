//! TIFF16 mit EXIF-Unterverzeichnis; keine nachträgliche Änderung der Bild-Strips.
use crate::{farbe::srgb, Bild, Exif, StaplerFehler};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Seek, Write},
    path::Path,
};
use tiff::{
    encoder::{
        colortype::RGB16, Compression, DeflateLevel, DirectoryEncoder, Rational, TiffEncoder,
        TiffKindStandard, TiffValue,
    },
    tags::{Predictor, Tag},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tonwert {
    #[default]
    Srgb16,
    Linear16,
    /// Nur für Eingaben mit bekannter Rec.709-Kurve, ohne weiches Knie.
    #[serde(rename = "wie-eingabe")]
    WieEingabe,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Ausgabe {
    pub tonwert: Tonwert,
    pub belichtung_ev: f32,
}
impl Default for Ausgabe {
    fn default() -> Self {
        Self {
            tonwert: Tonwert::Srgb16,
            belichtung_ev: 2.0,
        }
    }
}
impl Ausgabe {
    pub fn pruefen(&self) -> Result<(), StaplerFehler> {
        if !self.belichtung_ev.is_finite() || !(-20.0..=20.0).contains(&self.belichtung_ev) {
            return Err(StaplerFehler::Eingabe(
                "Belichtung muss endlich sein und zwischen −20 und +20 EV liegen".into(),
            ));
        }
        Ok(())
    }
}

/// srgb16/linear16: stetiges Knie bei 0,8; wie-eingabe: Rec.709 ohne Knie.
/// Ein gemeinsamer Faktor erhält RGB-Verhältnisse; negative Gamutwerte erst hier begrenzen.
pub fn tonwert(pixel: [f32; 3], optionen: &Ausgabe) -> [u16; 3] {
    let gain = optionen.belichtung_ev.exp2();
    let rgb = pixel.map(|v| v.max(0.0) * gain);
    let maximum = rgb.into_iter().fold(0.0_f32, f32::max);
    let factor = if optionen.tonwert != Tonwert::WieEingabe && maximum > 0.8 {
        (0.8 + 0.2 * (1.0 - (-(maximum - 0.8) / 0.2).exp())) / maximum
    } else {
        1.0
    };
    rgb.map(|v| {
        let value = v * factor;
        let value = match optionen.tonwert {
            Tonwert::Srgb16 => srgb(value),
            Tonwert::Linear16 => value,
            Tonwert::WieEingabe => crate::farbe::rec709_kodieren(value),
        };
        (value.clamp(0.0, 1.0) * 65535.0).round() as u16
    })
}

pub fn schreiben(
    path: &Path,
    bild: &Bild,
    exif: &Exif,
    optionen: &Ausgabe,
) -> Result<(), StaplerFehler> {
    bild.pruefen()?;
    optionen.pruefen()?;
    let width = u32::try_from(bild.breite)
        .map_err(|_| StaplerFehler::Eingabe("Bild zu breit für TIFF".into()))?;
    let height = u32::try_from(bild.hoehe)
        .map_err(|_| StaplerFehler::Eingabe("Bild zu hoch für TIFF".into()))?;
    // create_new schützt bestehende Bilder, auch symbolische Links werden nicht verfolgt.
    let temp = crate::atomar::TempDatei::neu(path)?;
    tiff_schreiben(temp.datei(), bild, exif, optionen, width, height)?;
    temp.veroeffentlichen(path)
}

fn tiff_schreiben(
    mut file: &File,
    bild: &Bild,
    exif: &Exif,
    optionen: &Ausgabe,
    width: u32,
    height: u32,
) -> Result<(), StaplerFehler> {
    {
        let mut tiff = TiffEncoder::new(&mut file)?
            .with_compression(Compression::Deflate(DeflateLevel::Fast))
            .with_predictor(Predictor::Horizontal);
        let mut directory = tiff.extra_directory()?;
        exif_schreiben(&mut directory, exif, optionen.tonwert)?;
        let offset = directory.finish_with_offsets()?.offset;
        let mut image = tiff.new_image::<RGB16>(width, height)?;
        image.encoder().write_tag(Tag::Unknown(34665), offset)?;
        image.encoder().write_tag(Tag::Make, exif.make.as_str())?;
        image.encoder().write_tag(Tag::Model, exif.model.as_str())?;
        image.encoder().write_tag(Tag::Orientation, 1_u16)?;
        image.encoder().write_tag(
            Tag::ImageDescription,
            match optionen.tonwert {
                Tonwert::WieEingabe => "Rec.709 gamma 0.45; toe slope 4.5; sRGB primaries; D65; feste Belichtung; ohne Knie",
                Tonwert::Srgb16 => "sRGB IEC 61966-2-1; feste Belichtung; weiches Knie",
                Tonwert::Linear16 => {
                    "Linear RGB; sRGB primaries; D65; feste Belichtung; weiches Knie"
                }
            },
        )?;
        image.rows_per_strip(32)?;
        // tiff 0.11.3 aktiviert den Kompressor ausschließlich in write_data,
        // nicht in write_strip. Sonst wären als Deflate markierte Strips unkomprimiert.
        let buffer: Vec<u16> = bild
            .rgb
            .par_iter()
            .flat_map_iter(|p| tonwert(*p, optionen))
            .collect();
        image.write_data(&buffer)?;
    }
    file.flush()?;
    file.sync_all()?;
    Ok(())
}

fn exif_schreiben<W: Write + Seek>(
    d: &mut DirectoryEncoder<'_, W, TiffKindStandard>,
    exif: &Exif,
    tonwert: Tonwert,
) -> Result<(), StaplerFehler> {
    for (tag, value) in [
        (33434, exif.exposure_time),
        (33437, exif.fnumber),
        (37386, exif.focal_length),
        (41486, exif.focal_plane_x_resolution),
        (41487, exif.focal_plane_y_resolution),
    ] {
        if let Some([n, den]) = value {
            if den == 0 {
                return Err(StaplerFehler::Eingabe("EXIF-Bruch mit Nenner null".into()));
            }
            d.write_tag(Tag::Unknown(tag), Rational { n, d: den })?;
        }
    }
    for (tag, value) in [
        (34855, exif.iso),
        (41488, exif.focal_plane_resolution_unit),
        (41989, exif.focal_length_35mm),
    ] {
        if let Some(value) = value {
            d.write_tag(Tag::Unknown(tag), value)?;
        }
    }
    for (tag, value) in [(36867, &exif.date_time_original), (42036, &exif.lens_model)] {
        if let Some(value) = value {
            d.write_tag(Tag::Unknown(tag), value.as_str())?;
        }
    }
    d.write_tag(Tag::Unknown(36864), ExifVersion)?;
    // EXIF ColorSpace=1 gilt nur für die sRGB-Transferfunktion; linear ist unkalibriert.
    d.write_tag(
        Tag::Unknown(40961),
        if tonwert == Tonwert::Srgb16 {
            1_u16
        } else {
            65535_u16
        },
    )?;
    Ok(())
}

/// EXIF verlangt UNDEFINED (7), nicht BYTE oder ASCII.
struct ExifVersion;
impl TiffValue for ExifVersion {
    const BYTE_LEN: u8 = 1;
    const FIELD_TYPE: tiff::tags::Type = tiff::tags::Type::UNDEFINED;
    fn count(&self) -> usize {
        4
    }
    fn data(&self) -> std::borrow::Cow<'_, [u8]> {
        std::borrow::Cow::Borrowed(b"0230")
    }
}

/// Beide Dateien vollständig synchronisieren; JSON zuerst, TIFF als Abschluss veröffentlichen.
pub fn schreiben_mit_json<T: Serialize>(
    path: &Path,
    bild: &Bild,
    exif: &Exif,
    optionen: &Ausgabe,
    json: impl FnOnce() -> T,
) -> Result<(), StaplerFehler> {
    let sidecar = path.with_extension("json");
    let tiff_temp = crate::atomar::TempDatei::neu(path)?;
    let json_temp = crate::atomar::TempDatei::neu(&sidecar)?;
    bild.pruefen()?;
    optionen.pruefen()?;
    let width = u32::try_from(bild.breite)
        .map_err(|_| StaplerFehler::Eingabe("Bild zu breit für TIFF".into()))?;
    let height = u32::try_from(bild.hoehe)
        .map_err(|_| StaplerFehler::Eingabe("Bild zu hoch für TIFF".into()))?;
    tiff_schreiben(tiff_temp.datei(), bild, exif, optionen, width, height)?;
    let mut file = json_temp.datei();
    serde_json::to_writer_pretty(&mut file, &json())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    json_temp.veroeffentlichen(&sidecar)?;
    if let Err(error) = tiff_temp.veroeffentlichen(path) {
        std::fs::remove_file(&sidecar)?;
        return Err(error);
    }
    Ok(())
}
