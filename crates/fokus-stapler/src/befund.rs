//! Messung auf dem aktiven Bayer-Raster vor Skalierung, Weißabgleich und Tonkurve.
use crate::{Exif, StaplerFehler};
use rawler::{rawimage::RawPhotometricInterpretation, RawImage};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RohBefund {
    pub sensor_bits: Option<usize>,
    pub clipping_prozent: [f64; 3],
    pub kanal_proben: [u64; 3],
    pub kanal_geclippt: [u64; 3],
    pub schwarz: Vec<f32>,
    pub weiss: Vec<u32>,
    pub wb: [f32; 3],
    pub xyz_zu_kamera_d65: [[f32; 3]; 3],
    pub exif: Exif,
    /// Ohne übergebene Motivmaske sind getrennte Anteile unbekannt, nicht null.
    pub clipping_prozent_motiv: Option<[f64; 3]>,
    pub clipping_prozent_hintergrund: Option<[f64; 3]>,
}

pub(crate) fn messen(
    raw: &RawImage,
    exif: Exif,
    matrix: [[f32; 3]; 3],
) -> Result<RohBefund, StaplerFehler> {
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else {
        return Err(StaplerFehler::Eingabe("RGB-Bayer-RAW erforderlich".into()));
    };
    let area = raw.active_area.unwrap_or(rawler::imgop::Rect::new(
        rawler::imgop::Point::new(0, 0),
        raw.dim(),
    ));
    let samples = raw.data.as_f32();
    let whites = raw.whitelevel.as_bayer_array();
    let mut counts = [0_u64; 3];
    let mut clipped = [0_u64; 3];
    for y in area.p.y..area.p.y + area.d.h {
        for x in area.p.x..area.p.x + area.d.w {
            let channel = config.cfa.color_at(y, x);
            if channel > 2 {
                return Err(StaplerFehler::Eingabe("Bayer-Farbkanal nicht RGB".into()));
            }
            counts[channel] += 1;
            if samples[y * raw.width + x] >= whites[(y % 2) * 2 + x % 2] {
                clipped[channel] += 1;
            }
        }
    }
    let mut percent = [0.0; 3];
    for c in 0..3 {
        if counts[c] == 0 {
            return Err(StaplerFehler::Eingabe("Leerer Bayer-Farbkanal".into()));
        }
        percent[c] = 100.0 * clipped[c] as f64 / counts[c] as f64;
    }
    Ok(RohBefund {
        sensor_bits: None,
        clipping_prozent: percent,
        kanal_proben: counts,
        kanal_geclippt: clipped,
        schwarz: raw.blacklevel.as_vec(),
        weiss: raw.whitelevel.0.clone(),
        wb: [raw.wb_coeffs[0], raw.wb_coeffs[1], raw.wb_coeffs[2]],
        xyz_zu_kamera_d65: matrix,
        exif,
        clipping_prozent_motiv: None,
        clipping_prozent_hintergrund: None,
    })
}

/// Abstand zum Weißpunkt, ab dem ein Sensorwert als ausgefressen zählt (Anteil von Weiß − Schwarz).
/// 2 %: Canon meldet den Weißpunkt aus den Metadaten, die Sättigung liegt knapp darunter (Erfahrungswert).
pub const NAHE_WEISS: f32 = 0.02;

/// Anteil (Prozent) der Bayer-Vierer innerhalb der Motivrechtecke, bei denen mindestens ein
/// Rohwert nahe am Weißpunkt liegt (vor Weißabgleich und Tonkurve). Rechtecke normiert 0…1
/// (x, y, Breite, Höhe) auf die aktive Sensorfläche. Für eine RAW-nahe Belichtungsprüfung;
/// der Nenner ist die Motivfläche, nicht das ganze Bild.
pub(crate) fn clipping_im_motiv(raw: &RawImage, motiv: &[[f64; 4]]) -> Result<f64, StaplerFehler> {
    let area = raw.active_area.unwrap_or(rawler::imgop::Rect::new(
        rawler::imgop::Point::new(0, 0),
        raw.dim(),
    ));
    let samples = raw.data.as_f32();
    let whites = raw.whitelevel.as_bayer_array();
    let blacks = raw.blacklevel.as_bayer_array();
    let grenze: Vec<f32> = (0..4)
        .map(|i| whites[i] - (whites[i] - blacks[i]) * NAHE_WEISS)
        .collect();
    let (w, h) = (area.d.w / 2, area.d.h / 2);
    let mut im_motiv = vec![false; w * h];
    for [x, y, b, ho] in motiv {
        if ![*x, *y, *b, *ho]
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
        {
            return Err(StaplerFehler::Eingabe("Motivrechteck außerhalb 0…1".into()));
        }
        let x0 = (x * w as f64).floor() as usize;
        let y0 = (y * h as f64).floor() as usize;
        let x1 = ((x + b) * w as f64).ceil().min(w as f64) as usize;
        let y1 = ((y + ho) * h as f64).ceil().min(h as f64) as usize;
        for qy in y0..y1 {
            for qx in x0..x1 {
                im_motiv[qy * w + qx] = true;
            }
        }
    }
    let (mut gesamt, mut hell) = (0_u64, 0_u64);
    for qy in 0..h {
        for qx in 0..w {
            if !im_motiv[qy * w + qx] {
                continue;
            }
            gesamt += 1;
            let (x, y) = (area.p.x + 2 * qx, area.p.y + 2 * qy);
            if (0..4).any(|i| {
                let (dx, dy) = (i % 2, i / 2);
                let (sx, sy) = (x + dx, y + dy);
                samples[sy * raw.width + sx] >= grenze[(sy % 2) * 2 + sx % 2]
            }) {
                hell += 1;
            }
        }
    }
    if gesamt == 0 {
        return Err(StaplerFehler::Eingabe("Leere Motivfläche".into()));
    }
    Ok(100.0 * hell as f64 / gesamt as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rawler::{
        cfa::PlaneColor,
        decoders::Camera,
        pixarray::PixU16,
        rawimage::{BlackLevel, CFAConfig, WhiteLevel},
        CFA,
    };
    #[test]
    fn clipping_zaehlt_rohkanal_mit_eigenem_nenner_vor_wb() {
        let cfa = CFA::new("RGGB");
        let camera = Camera {
            cfa: cfa.clone(),
            plane_color: PlaneColor::new("RGB"),
            ..Camera::default()
        };
        let mut data = vec![20_u16; 64];
        data[0] = 100; // R exakt Weißpunkt
        data[1] = 101; // G über Weißpunkt
        data[9] = 99; // B knapp darunter
        let raw = RawImage::new(
            camera,
            PixU16::new_with(data, 8, 8),
            1,
            [4.0, 1.0, 2.0, 1.0],
            RawPhotometricInterpretation::Cfa(CFAConfig::new(&cfa, &PlaneColor::new("RGB"))),
            Some(BlackLevel::new(&[10_u16], 1, 1, 1)),
            Some(WhiteLevel::new(vec![100])),
            false,
        );
        let report = messen(&raw, Exif::default(), [[0.0; 3]; 3]).unwrap();
        assert_eq!(report.kanal_proben, [16, 32, 16]);
        assert_eq!(report.kanal_geclippt, [1, 1, 0]);
        assert_eq!(report.clipping_prozent, [6.25, 3.125, 0.0]);
        assert_eq!(report.clipping_prozent_motiv, None);
        // Alle drei hellen Werte (100, 101, 99 ≥ 100 − 2 % von 90) liegen im ersten
        // Bayer-Vierer: eine von 16 Vierern im ganzen Bild, eine von 4 in der oberen linken Hälfte.
        let alles = clipping_im_motiv(&raw, &[[0.0, 0.0, 1.0, 1.0]]).unwrap();
        assert_eq!(alles, 100.0 / 16.0);
        let oben_links = clipping_im_motiv(&raw, &[[0.0, 0.0, 0.5, 0.5]]).unwrap();
        assert_eq!(oben_links, 25.0);
        let unten_rechts = clipping_im_motiv(&raw, &[[0.5, 0.5, 0.5, 0.5]]).unwrap();
        assert_eq!(
            unten_rechts, 0.0,
            "Negativkontrolle: Hintergrund zählt nicht"
        );
        assert!(clipping_im_motiv(&raw, &[[0.5, 0.5, 0.9, 0.5]]).is_ok());
        assert!(clipping_im_motiv(&raw, &[[-0.1, 0.0, 0.5, 0.5]]).is_err());
    }
}
