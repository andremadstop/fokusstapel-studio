//! Nur diese Felder können den Dekoder verlassen. GPS, Eigentümer und Seriennummern fehlen absichtlich.
use rawler::{
    analyze::FormatDump,
    decoders::{Decoder, FormatHint, RawMetadata},
    formats::tiff::{reader::TiffReader, Value},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Exif {
    pub make: String,
    pub model: String,
    pub lens_model: Option<String>,
    pub focal_length: Option<[u32; 2]>,
    pub focal_length_35mm: Option<u16>,
    /// true: aus EXIF-Bildbreite und Fokalebenenauflösung abgeleitet.
    #[serde(default)]
    pub focal_length_35mm_abgeleitet: bool,
    pub focal_plane_x_resolution: Option<[u32; 2]>,
    pub focal_plane_y_resolution: Option<[u32; 2]>,
    pub focal_plane_resolution_unit: Option<u16>,
    pub fnumber: Option<[u32; 2]>,
    pub exposure_time: Option<[u32; 2]>,
    pub iso: Option<u16>,
    pub date_time_original: Option<String>,
}

pub(crate) fn lesen(md: &RawMetadata, decoder: &dyn Decoder) -> Exif {
    let mut exif = Exif {
        make: md.make.clone(),
        model: md.model.clone(),
        lens_model: md.exif.lens_model.clone(),
        focal_length: md.exif.focal_length.as_ref().map(|r| [r.n, r.d]),
        fnumber: md.exif.fnumber.as_ref().map(|r| [r.n, r.d]),
        exposure_time: md.exif.exposure_time.as_ref().map(|r| [r.n, r.d]),
        iso: md.exif.iso_speed_ratings,
        date_time_original: md.exif.date_time_original.clone(),
        ..Exif::default()
    };
    if let Some(FormatDump::Cr3(cr3)) = cr3_dump(decoder) {
        if let Some(desc) = cr3.filebox.moov.cr3desc {
            let ifd = desc.cmt2.tiff.root_ifd();
            let rational = |tag: u16| match &ifd.get_entry(tag)?.value {
                Value::Rational(v) => v.first().filter(|r| r.d != 0).map(|r| [r.n, r.d]),
                _ => None,
            };
            let short = |tag: u16| match &ifd.get_entry(tag)?.value {
                Value::Short(v) => v.first().copied(),
                _ => None,
            };
            exif.focal_plane_x_resolution = rational(0xa20e);
            exif.focal_plane_y_resolution = rational(0xa20f);
            exif.focal_plane_resolution_unit = short(0xa210);
            exif.focal_length_35mm = short(0xa405).filter(|v| *v > 0);
            let breite = ifd.get_entry(0xa002_u16).and_then(|e| match &e.value {
                Value::Long(v) => v.first().copied(),
                Value::Short(v) => v.first().map(|v| u32::from(*v)),
                _ => None,
            });
            brennweite_35mm(&mut exif, breite);
        }
    }
    // Nur aus vorhandener Sensorauflösung ableiten, nie ein Kameramodell fest verdrahten.
    exif
}

pub(crate) fn brennweite_35mm(exif: &mut Exif, bildbreite: Option<u32>) {
    if exif.focal_length_35mm.is_some() {
        return;
    }
    if let (Some([f, fd]), Some([x, xd]), Some(unit), Some(breite)) = (
        exif.focal_length,
        exif.focal_plane_x_resolution,
        exif.focal_plane_resolution_unit,
        bildbreite.filter(|v| *v > 0),
    ) {
        let mm = match unit {
            2 => 25.4,
            3 => 10.0,
            4 => 1.0,
            5 => 0.001,
            _ => return,
        };
        if x == 0 || xd == 0 || fd == 0 {
            return;
        }
        let w = breite as f64 * xd as f64 / x as f64 * mm;
        let equivalent = f as f64 / fd as f64 * 36.0 / w;
        if equivalent.is_finite() && (1.0..=65535.0).contains(&equivalent) {
            exif.focal_length_35mm = Some(equivalent.round() as u16);
            exif.focal_length_35mm_abgeleitet = true;
        }
    }
}

/// `format_dump` ist in rawler 0.8 für ARW, ORF, RW2 und RAF ein `todo!()`.
/// Deshalb nur bei CR3 aufrufen, erkannt am Formathinweis des Dekoders.
fn cr3_dump(decoder: &dyn Decoder) -> Option<FormatDump> {
    matches!(decoder.format_hint(), FormatHint::CR3).then(|| decoder.format_dump())
}

pub(crate) fn sensortiefe(decoder: &dyn Decoder, breite: usize, hoehe: usize) -> Option<usize> {
    if let Some(FormatDump::Cr3(cr3)) = cr3_dump(decoder) {
        cr3.filebox
            .moov
            .traks
            .iter()
            .filter_map(|t| t.mdia.minf.stbl.stsd.craw.as_ref())
            .filter_map(|c| c.cmp1.as_ref())
            .find(|c| c.f_width as usize == breite && c.f_height as usize == hoehe)
            .map(|c| c.n_bits as usize)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brennweite_nutzt_exif_bildbreite_und_kennzeichnet_ableitung() {
        let mut exif = Exif {
            focal_length: Some([50, 1]),
            focal_plane_x_resolution: Some([200, 1]),
            focal_plane_resolution_unit: Some(4),
            ..Exif::default()
        };
        // 4800 EXIF-Pixel / 200 Pixel/mm = 24 mm; 50 × 36/24 = 75 mm.
        // Absichtlich keine Y-Auflösung: Höhe/aktive RAW-Fläche sind unerheblich.
        brennweite_35mm(&mut exif, None);
        assert_eq!(exif.focal_length_35mm, None);
        brennweite_35mm(&mut exif, Some(4800));
        assert_eq!(exif.focal_length_35mm, Some(75));
        let json = serde_json::to_value(&exif).unwrap();
        assert_eq!(json["focal_length_35mm_abgeleitet"], true);
        let mut original = Exif {
            focal_length_35mm: Some(80),
            ..exif
        };
        original.focal_length_35mm_abgeleitet = false;
        brennweite_35mm(&mut original, Some(4800));
        assert_eq!(original.focal_length_35mm, Some(80));
        assert!(!original.focal_length_35mm_abgeleitet);
    }
}
