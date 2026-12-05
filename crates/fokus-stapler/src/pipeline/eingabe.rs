//! Explizite Eingabetransferfunktion und Metadaten-Whitelist.
use crate::{profil::fehler, Bild, Exif, StaplerFehler};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};
pub fn hash(p: &Path) -> Result<String, StaplerFehler> {
    let mut f = File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}
pub fn lesen(
    p: &Path,
    o: &super::Optionen,
) -> Result<(Bild, Exif, serde_json::Value), StaplerFehler> {
    if crate::reihe::ist_roh(p) {
        let (b, r) = crate::entwickeln(p)?;
        return Ok((b, r.exif.clone(), serde_json::to_value(r)?));
    }
    let mut b = crate::reihe::lesen(p)?;
    if !o.eingabe_linear {
        // TIFF16/JPEG8 besitzen höchstens 65.536 verschiedene Kanalwerte.
        // Die Tabelle enthält exakt dieselbe f32-Kennlinie. Andere Floatwerte
        // (auch HDR und negative Werte) behalten den allgemeinen Rechenweg.
        let lut: Vec<_> = (0..=65535)
            .map(|i| transfer(i as f32 / 65535.0, o.eingabe_rec709))
            .collect();
        b.rgb.par_iter_mut().for_each(|pixel| {
            for c in pixel {
                let i = (*c * 65535.0).round().clamp(0.0, 65535.0) as usize;
                *c = if c.to_bits() == (i as f32 / 65535.0).to_bits() {
                    lut[i]
                } else {
                    transfer(*c, o.eingabe_rec709)
                };
            }
        });
    }
    let exif = if p
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("tif") || s.eq_ignore_ascii_case("tiff"))
    {
        tiff_exif(p)?
    } else {
        Exif::default()
    };
    Ok((
        b,
        exif,
        serde_json::json!({"rohclipping":null,"grund":"TIFF/JPEG enthält keine Bayer-Rohproben"}),
    ))
}
fn tiff_exif(p: &Path) -> Result<Exif, StaplerFehler> {
    use rawler::formats::tiff::{
        reader::{GenericTiffReader, TiffReader},
        Value,
    };
    let t = GenericTiffReader::new(&mut File::open(p)?, 0, 0, Some(1), &[34665])
        .map_err(|e| fehler(&format!("TIFF-Metadaten: {e}")))?;
    let get = |tag: u16| {
        t.find_first_ifd_with_tag(tag)
            .and_then(|d| d.get_entry(tag))
            .map(|e| &e.value)
    };
    let text = |tag| match get(tag) {
        Some(Value::Ascii(a)) => a.strings().first().cloned(),
        _ => None,
    };
    let rational = |tag| match get(tag) {
        Some(Value::Rational(a)) => a.first().filter(|r| r.d != 0).map(|r| [r.n, r.d]),
        _ => None,
    };
    let short = |tag| match get(tag) {
        Some(Value::Short(a)) => a.first().copied(),
        _ => None,
    };
    Ok(Exif {
        make: text(271).unwrap_or_default(),
        model: text(272).unwrap_or_default(),
        lens_model: text(42036),
        focal_length: rational(37386),
        focal_length_35mm: short(41989),
        focal_length_35mm_abgeleitet: false,
        focal_plane_x_resolution: rational(41486),
        focal_plane_y_resolution: rational(41487),
        focal_plane_resolution_unit: short(41488),
        fnumber: rational(33437),
        exposure_time: rational(33434),
        iso: short(34855),
        date_time_original: text(36867),
    })
}

/// Prüft einen Quellenordner: Liegen darin neben Quellbildern auch eigene
/// Stapelergebnisse, wird abgelehnt, damit kein Ergebnis als Quelle mitgerechnet wird.
/// Eine Datei (Reihenliste) wird unverändert durchgereicht.
pub(super) fn reihenpfad(path: &Path) -> Result<std::path::PathBuf, StaplerFehler> {
    if !path.is_dir() {
        return Ok(path.to_path_buf());
    }
    let mut direct = false;
    let mut ergebnisse = false;
    for entry in std::fs::read_dir(path)? {
        let p = entry?.path();
        ergebnisse |= p.is_file()
            && p.file_name().and_then(|v| v.to_str()).is_some_and(|n| {
                matches!(
                    n.to_ascii_lowercase().as_str(),
                    "stapel.tiff"
                        | "stapel-pyramide.tiff"
                        | "stapel-tiefe.tiff"
                        | "stapel-kombination.tiff"
                        | "tiefe16.tiff"
                )
            });
        direct |= p.is_file() && crate::reihe::unterstuetzt(&p);
    }
    if direct && ergebnisse {
        return Err(fehler(
            "Quellenordner enthält bekannte Stapelergebnisse; reine Quellenliste angeben",
        ));
    }
    Ok(path.to_path_buf())
}

fn transfer(v: f32, rec709: bool) -> f32 {
    if rec709 {
        crate::farbe::rec709_dekodieren(v)
    } else if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
