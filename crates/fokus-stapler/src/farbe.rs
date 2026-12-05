//! Kameramatrix nach D65 und linearem sRGB, ohne Lichterrekonstruktion oder Clipping.
use crate::StaplerFehler;
use rawler::{
    imgop::{
        chromatic_adaption::adapt_bradford,
        matrix::{multiply, normalize, pseudo_inverse, transform_1d},
        xyz::{Illuminant, SRGB_TO_XYZ_D65},
    },
    RawImage,
};

pub(crate) fn matrix(raw: &RawImage) -> Result<[[f32; 3]; 3], StaplerFehler> {
    let (light, values) = raw
        .color_matrix_find_first([
            Illuminant::D65,
            Illuminant::D50,
            Illuminant::A,
            Illuminant::Daylight,
            Illuminant::Flash,
        ])
        .ok_or_else(|| StaplerFehler::Eingabe("Kamerafarbmatrix fehlt".into()))?;
    if values.len() != 9 || values.iter().any(|v| !v.is_finite()) {
        return Err(StaplerFehler::Eingabe("Ungültige Kamerafarbmatrix".into()));
    }
    let matrix = transform_1d::<3, 3>(&values)
        .ok_or_else(|| StaplerFehler::Eingabe("Kamerafarbmatrix hat falsche Maße".into()))?;
    Ok(if light == Illuminant::D65 {
        matrix
    } else {
        adapt_bradford(&light, &Illuminant::D65, &matrix)
    })
}

pub(crate) fn kalibrieren(
    pixels: &mut [[f32; 3]],
    matrix: [[f32; 3]; 3],
    wb: [f32; 4],
) -> Result<(), StaplerFehler> {
    if wb[..3].iter().any(|v| !v.is_finite() || *v <= 0.0) {
        return Err(StaplerFehler::Eingabe(
            "Kamera-Weißabgleich fehlt oder ist ungültig".into(),
        ));
    }
    let rgb_to_cam = normalize(multiply(&matrix, &SRGB_TO_XYZ_D65));
    let cam_to_rgb = pseudo_inverse(rgb_to_cam);
    if cam_to_rgb.iter().flatten().any(|v| !v.is_finite()) {
        return Err(StaplerFehler::Eingabe(
            "Kameramatrix ist nicht invertierbar".into(),
        ));
    }
    // Gemeinsame Sensorweiß-Normierung: größter WB-Faktor = 1.
    // Keine bildabhängige Helligkeitsnormalisierung.
    let wb_max = wb[..3].iter().copied().fold(0.0_f32, f32::max);
    for pixel in pixels {
        let cam = std::array::from_fn::<_, 3, _>(|c| pixel[c] * wb[c] / wb_max);
        *pixel = cam_to_rgb.map(|row| row.iter().zip(cam).map(|(a, b)| a * b).sum());
    }
    Ok(())
}

pub fn srgb(linear: f32) -> f32 {
    if linear <= 0.0031308 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// Rec.709-artige Kurve mit Gamma 1/2,222 und Toe 4,5, stetig angeschlossen: Die
/// Konstanten sind aus dem Tangentenanschluss gerechnet. Die gerundeten
/// BT.709-Konstanten 0,099/1,099 hätten einen Sprung.
pub fn rec709_kodieren(v: f32) -> f32 {
    if v < 0.018_053_97 {
        v * 4.5
    } else {
        1.099_296_8 * v.powf(0.45) - 0.099_296_83
    }
}

pub fn rec709_dekodieren(v: f32) -> f32 {
    if v < 0.081_242_86 {
        v / 4.5
    } else {
        ((v + 0.099_296_83) / 1.099_296_8).powf(1.0 / 0.45)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn farbwandlung_bleibt_linear_und_ohne_clipping() {
        let mut pixels = [[2.0, -0.1, 0.5], [4.0, -0.2, 1.0]];
        kalibrieren(&mut pixels, SRGB_TO_XYZ_D65, [1.0; 4]).unwrap();
        for (a, b) in pixels[0].iter().zip(pixels[1]) {
            assert!((b - 2.0 * a).abs() < 1e-5);
        }
        assert!(pixels[0][0] > 1.0);
        assert!(pixels[0][1] < 0.0);
    }
}
