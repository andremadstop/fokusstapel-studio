//! Schnappschussvergleich mit GPU-Rundungstoleranz.
//!
//! Software-Rasterer (llvmpipe) und echte GPU runden Kantenglättung und
//! Mischfarben unterschiedlich, meist um einen Farbwert. Eine echte Änderung
//! der Gestaltung verschiebt dagegen Flächen und Kanten deutlich.

/// Abweichung je Farbkanal, die als Rundung gilt.
pub const KANAL_TOLERANZ: u8 = 2;
/// Texturfilterung beim Verkleinern darf einzelne Pixel stärker verschieben.
pub const FILTER_TOLERANZ: u8 = 16;
/// Höchstens dieser Anteil (‰) darf zwischen beiden Toleranzen liegen.
pub const FILTER_PROMILLE: usize = 1;

/// Prüft zwei Bilder auf gleiche Maße und Abweichungen innerhalb der Toleranzen.
///
/// # Panics
/// Bei abweichenden Maßen, einem Pixel über [`FILTER_TOLERANZ`] oder mehr als
/// [`FILTER_PROMILLE`] ‰ Pixeln über [`KANAL_TOLERANZ`].
pub fn gleich_bis_auf_rundung(neu: &image::RgbaImage, alt: &image::RgbaImage, name: &str) {
    assert_eq!(
        neu.dimensions(),
        alt.dimensions(),
        "Maße weichen ab: {name}"
    );
    let mut abweichend = 0usize;
    let mut groesste = 0u8;
    for (a, b) in neu.pixels().zip(alt.pixels()) {
        let d =
            a.0.iter()
                .zip(b.0)
                .map(|(x, y)| x.abs_diff(y))
                .max()
                .unwrap_or(0);
        groesste = groesste.max(d);
        if d > KANAL_TOLERANZ {
            abweichend += 1;
        }
    }
    let erlaubt = neu.as_raw().len() / 4 * FILTER_PROMILLE / 1000;
    assert!(
        groesste <= FILTER_TOLERANZ && abweichend <= erlaubt,
        "Schnappschuss weicht ab: {name} ({abweichend} Pixel über {KANAL_TOLERANZ}, \
         erlaubt {erlaubt}; größte Kanalabweichung {groesste})"
    );
}
