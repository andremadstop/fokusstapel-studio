//! Austauschbare rawler-Grenze: kein rawler-Typ in der Bild-/Befund-Schnittstelle.
use crate::{befund::messen, farbe, metadaten, Bild, RohBefund, StaplerFehler};
use rawler::{
    decoders::{Decoder, FormatHint, RawDecodeParams},
    imgop::{
        develop::{Intermediate, ProcessingStep, RawDevelop},
        sensor::SensorType,
    },
    rawimage::RawPhotometricInterpretation,
    rawsource::RawSource,
};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
};

/// Entwickelt eine RAW-Datei linear (Demosaik, Farbmatrix, Weißabgleich) und bringt das
/// Bild in die Lage seiner EXIF-Orientierung; der Befund beschreibt die Rohdaten.
///
/// # Errors
/// Datei nicht lesbar, kein unterstütztes Bayer-RAW oder Dekoderabbruch.
pub fn entwickeln(path: &Path) -> Result<(Bild, RohBefund), StaplerFehler> {
    geschuetzt(|| {
        let source = RawSource::new(path)?;
        let decoder = rawler::get_decoder(&source)?;
        let params = RawDecodeParams::default();
        let raw = rohbild(decoder.as_ref(), &source, &params)?;
        validieren(&raw)?;
        let md = decoder.raw_metadata(&source, &params)?;
        let matrix = farbe::matrix(&raw)?;
        let exif = metadaten::lesen(&md, decoder.as_ref());
        let mut report = messen(&raw, exif, matrix)?;
        report.sensor_bits = metadaten::sensortiefe(decoder.as_ref(), raw.width, raw.height);
        let pipeline = RawDevelop::new_with(&[
            ProcessingStep::Rescale,
            ProcessingStep::Demosaic,
            ProcessingStep::CropActiveArea,
        ]);
        let Intermediate::ThreeColor(mut pixels) = pipeline.develop_intermediate(&raw)? else {
            return Err(StaplerFehler::Eingabe("PPG lieferte kein RGB-Bild".into()));
        };
        farbe::kalibrieren(&mut pixels.data, matrix, raw.wb_coeffs)?;
        let bild = Bild {
            breite: pixels.width,
            hoehe: pixels.height,
            rgb: pixels.data,
        };
        bild.pruefen()?;
        // Wie in der Kameraanzeige: das entwickelte Bild in die Lage der EXIF-Orientierung
        // bringen (Befund und Clipping bleiben in Sensorgeometrie).
        let bild = crate::reihe::drehen(
            bild,
            crate::reihe::orientierung_gueltig(md.exif.orientation),
        )?;
        Ok((bild, report))
    })
}

/// EXIF-Orientierung (1 bis 8) einer RAW-Datei, ohne sie zu entwickeln; ohne gültige
/// Angabe 1. Aus `raw_metadata`, weil rawler 0.8 `RawImage::orientation` immer auf
/// „Normal“ setzt.
///
/// # Errors
/// Datei nicht lesbar oder kein unterstütztes RAW.
pub fn orientierung(path: &Path) -> Result<u8, StaplerFehler> {
    geschuetzt(|| {
        let source = RawSource::new(path)?;
        let decoder = rawler::get_decoder(&source)?;
        let md = decoder.raw_metadata(&source, &RawDecodeParams::default())?;
        Ok(crate::reihe::orientierung_gueltig(md.exif.orientation))
    })
}

/// Die übernommenen EXIF-Felder einer RAW-Datei, nur aus den Metadaten: dieselben Werte
/// wie [`befund`]`(…).exif`, ohne die Sensordaten zu dekodieren.
///
/// # Errors
/// Datei nicht lesbar oder kein unterstütztes RAW.
pub fn exif(path: &Path) -> Result<crate::Exif, StaplerFehler> {
    geschuetzt(|| {
        let source = RawSource::new(path)?;
        let decoder = rawler::get_decoder(&source)?;
        let md = decoder.raw_metadata(&source, &RawDecodeParams::default())?;
        Ok(metadaten::lesen(&md, decoder.as_ref()))
    })
}

pub fn befund(path: &Path) -> Result<RohBefund, StaplerFehler> {
    geschuetzt(|| {
        let source = RawSource::new(path)?;
        let decoder = rawler::get_decoder(&source)?;
        let params = RawDecodeParams::default();
        let raw = rohbild(decoder.as_ref(), &source, &params)?;
        validieren(&raw)?;
        let md = decoder.raw_metadata(&source, &params)?;
        let exif = metadaten::lesen(&md, decoder.as_ref());
        let mut report = messen(&raw, exif, farbe::matrix(&raw)?)?;
        report.sensor_bits = metadaten::sensortiefe(decoder.as_ref(), raw.width, raw.height);
        Ok(report)
    })
}

/// RAW-nahe Belichtungsprüfung: Prozent der Bayer-Vierer im Motiv
/// nahe am Weißpunkt, siehe `befund::clipping_im_motiv`.
/// `seitenverhaeltnis` (Breite/Höhe des Bildes, aus dem die Rechtecke stammen) muss zur aktiven
/// Sensorfläche passen (±3 %), sonst wäre die Lage der Rechtecke geraten.
pub fn clipping_im_motiv(
    path: &Path,
    motiv: &[[f64; 4]],
    seitenverhaeltnis: f64,
) -> Result<f64, StaplerFehler> {
    geschuetzt(|| {
        let source = RawSource::new(path)?;
        let decoder = rawler::get_decoder(&source)?;
        let raw = rohbild(decoder.as_ref(), &source, &RawDecodeParams::default())?;
        validieren(&raw)?;
        let area = raw.active_area.unwrap_or(rawler::imgop::Rect::new(
            rawler::imgop::Point::new(0, 0),
            raw.dim(),
        ));
        let sensor = area.d.w as f64 / area.d.h as f64;
        if !((sensor / seitenverhaeltnis) - 1.0).abs().lt(&0.03) {
            return Err(StaplerFehler::Eingabe(
                "Seitenverhältnis von Vorschau und Sensor weicht ab".into(),
            ));
        }
        crate::befund::clipping_im_motiv(&raw, motiv)
    })
}

/// Liest das Rohbild mit denselben Grenzen wie alle anderen Bildleser
/// ([`crate::reihe::BILD_HOECHSTKANTE`], [`crate::reihe::BILD_HOECHSTPIXEL`]).
///
/// rawler 0.8 prüft die Maße aus dem Dateikopf nicht (die Plausibilitätsprüfung in
/// `pixarray.rs` ist auskommentiert). Deshalb zuerst ein Durchlauf ohne Pixel
/// (`dummy`), der nur die Maße liefert und den Puffer nicht beschreibt; erst wenn sie in
/// den Grenzen liegen, wird dekodiert. Nach dem Dekodieren wird noch einmal geprüft
/// (DNG: nur dort). Restrisiko, das sich ohne Änderung an rawler nicht schließen lässt:
/// Auch der Durchlauf ohne Pixel reserviert den Puffer (ohne ihn zu berühren); verlangt
/// ein Dateikopf mehr als Arbeitsspeicher und Swap zusammen, lehnt das Betriebssystem
/// schon diese Reservierung ab und der Prozess endet dort. Die Prüfung verhindert also,
/// dass ein übergroßes Bild beschrieben, entwickelt und gedreht wird, nicht jeden Abbruch.
fn rohbild(
    decoder: &dyn Decoder,
    source: &RawSource,
    params: &RawDecodeParams,
) -> Result<rawler::RawImage, StaplerFehler> {
    // Scheitert der Durchlauf ohne Pixel, entscheidet die Prüfung nach dem Dekodieren.
    // Der DNG-Dekoder von rawler 0.8 kennt ihn nicht (er dekodiert auch mit `dummy`
    // vollständig); dort entfällt er, sonst würde jede DNG zweimal dekodiert.
    let vorab = decoder.format_hint() != FormatHint::DNG;
    if vorab {
        if let Ok(Ok(kopf)) =
            catch_unwind(AssertUnwindSafe(|| decoder.raw_image(source, params, true)))
        {
            masse_pruefen(kopf.width, kopf.height)?;
        }
    }
    let raw = decoder.raw_image(source, params, false)?;
    masse_pruefen(raw.width, raw.height)?;
    Ok(raw)
}

fn masse_pruefen(breite: usize, hoehe: usize) -> Result<(), StaplerFehler> {
    let kante = crate::reihe::BILD_HOECHSTKANTE as usize;
    let flaeche = (breite as u64).saturating_mul(hoehe as u64);
    if breite > kante || hoehe > kante || flaeche > crate::reihe::BILD_HOECHSTPIXEL {
        return Err(StaplerFehler::Eingabe(format!(
            "RAW-Bild zu groß: {breite} × {hoehe} px (höchstens {kante} px Kante und {} Megapixel)",
            crate::reihe::BILD_HOECHSTPIXEL / 1_000_000
        )));
    }
    Ok(())
}

fn geschuetzt<T>(f: impl FnOnce() -> Result<T, StaplerFehler>) -> Result<T, StaplerFehler> {
    // rawler enthält bei beschädigten/nicht unterstützten Dateien panic!/todo!.
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| StaplerFehler::DekoderAbbruch)?
}

fn validieren(raw: &rawler::RawImage) -> Result<(), StaplerFehler> {
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else {
        return Err(StaplerFehler::Eingabe(
            "Nur RGB-Bayer-RAW wird unterstützt".into(),
        ));
    };
    let area = raw.active_area.unwrap_or(rawler::imgop::Rect::new(
        rawler::imgop::Point::new(0, 0),
        raw.dim(),
    ));
    if raw.cpp != 1
        || config.sensor != SensorType::Bayer
        || !config.cfa.is_rgb()
        || raw.width < 8
        || raw.height < 8
        || !raw.width.is_multiple_of(2)
        || !raw.height.is_multiple_of(2)
        || area.d.w < 8
        || area.d.h < 8
        || area.p.x.checked_add(area.d.w).is_none_or(|v| v > raw.width)
        || area
            .p
            .y
            .checked_add(area.d.h)
            .is_none_or(|v| v > raw.height)
        || !matches!(raw.whitelevel.0.len(), 1 | 4)
        || !matches!(raw.blacklevel.levels.len(), 1 | 4)
    {
        return Err(StaplerFehler::Eingabe(
            "Nicht unterstütztes Bayer-Raster oder ungültige Sensorgeometrie".into(),
        ));
    }
    let white = raw.whitelevel.as_bayer_array();
    let black = raw.blacklevel.as_bayer_array();
    if white
        .iter()
        .zip(black)
        .any(|(w, b)| !b.is_finite() || *w <= b)
    {
        return Err(StaplerFehler::Eingabe(
            "Weißpunkt muss über Schwarzpunkt liegen".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kleinstes Bayer-DNG (unkomprimiert, 16 Bit, RGGB), dessen Pixel alle vorhanden sind.
    fn dng(breite: u32, hoehe: u32) -> Vec<u8> {
        let n = breite as usize * hoehe as usize;
        // (Tag, Typ, Anzahl, Wert): Typ 1 BYTE, 2 ASCII, 3 SHORT, 4 LONG; Werte bis 4 Byte.
        let eintraege = 16_u16;
        let daten_ab = 8 + 2 + u32::from(eintraege) * 12 + 4;
        let tags: [(u16, u16, u32, [u8; 4]); 16] = [
            (254, 4, 1, 0_u32.to_le_bytes()),
            (256, 4, 1, breite.to_le_bytes()),
            (257, 4, 1, hoehe.to_le_bytes()),
            (258, 3, 1, [16, 0, 0, 0]),
            (259, 3, 1, [1, 0, 0, 0]),
            (262, 3, 1, [0x23, 0x80, 0, 0]),
            (271, 2, 4, *b"Tst\0"),
            (272, 2, 4, *b"Tst\0"),
            (273, 4, 1, daten_ab.to_le_bytes()),
            (277, 3, 1, [1, 0, 0, 0]),
            (278, 4, 1, hoehe.to_le_bytes()),
            (279, 4, 1, (n as u32 * 2).to_le_bytes()),
            (33421, 3, 2, [2, 0, 2, 0]),
            (33422, 1, 4, [0, 1, 1, 2]),
            (50706, 1, 4, [1, 4, 0, 0]),
            (50717, 4, 1, 65535_u32.to_le_bytes()),
        ];
        let mut v = b"II*\0".to_vec();
        v.extend_from_slice(&8_u32.to_le_bytes());
        v.extend_from_slice(&eintraege.to_le_bytes());
        for (tag, typ, anzahl, wert) in tags {
            v.extend_from_slice(&tag.to_le_bytes());
            v.extend_from_slice(&typ.to_le_bytes());
            v.extend_from_slice(&anzahl.to_le_bytes());
            v.extend_from_slice(&wert);
        }
        v.extend_from_slice(&0_u32.to_le_bytes());
        assert_eq!(v.len() as u32, daten_ab);
        v.extend((0..n).flat_map(|i| ((i % 4096) as u16 * 8).to_le_bytes()));
        v
    }

    fn lesen(breite: u32, hoehe: u32) -> Result<rawler::RawImage, StaplerFehler> {
        let pfad =
            std::env::temp_dir().join(format!("roh-{breite}x{hoehe}-{}.dng", std::process::id()));
        std::fs::write(&pfad, dng(breite, hoehe)).unwrap();
        let ergebnis = geschuetzt(|| {
            let source = RawSource::new(&pfad)?;
            let decoder = rawler::get_decoder(&source)?;
            rohbild(decoder.as_ref(), &source, &RawDecodeParams::default())
        });
        std::fs::remove_file(&pfad).unwrap();
        ergebnis
    }

    /// Gegenprobe: Ein kleines DNG liest sich, die Grenze sperrt also nicht alles.
    #[test]
    fn rohbild_in_den_grenzen_liest() {
        let raw = lesen(16, 16).unwrap();
        assert_eq!((raw.width, raw.height), (16, 16));
    }

    /// Kein Leser liest ohne Grenze, auch nicht der RAW-Leser.
    #[test]
    fn rohbild_ueber_der_kantengrenze_scheitert() {
        let fehler = lesen(crate::reihe::BILD_HOECHSTKANTE + 3, 8).unwrap_err();
        assert!(fehler.to_string().contains("RAW-Bild zu groß"), "{fehler}");
    }

    #[test]
    fn masse_an_den_grenzen() {
        assert!(masse_pruefen(8256, 5504).is_ok());
        assert!(masse_pruefen(65_535, 6_000).is_ok());
        assert!(masse_pruefen(65_536, 8).is_err());
        assert!(masse_pruefen(8, 65_536).is_err());
        assert!(masse_pruefen(20_000, 20_001).is_err());
        assert!(masse_pruefen(20_000, 20_000).is_ok());
    }

    /// Auf Abruf an einer echten Hochformat-RAW: `FOKUSSTAPEL_ECHT_RAW=<datei>` und die
    /// erwartete Orientierung in `FOKUSSTAPEL_ECHT_LAGE` (etwa 8 für „Rotate 270 CW“).
    #[test]
    #[ignore = "braucht eine echte RAW-Datei (FOKUSSTAPEL_ECHT_RAW)"]
    fn orientierung_einer_echten_raw() {
        let pfad = std::env::var_os("FOKUSSTAPEL_ECHT_RAW").expect("FOKUSSTAPEL_ECHT_RAW");
        let lage: u8 = std::env::var("FOKUSSTAPEL_ECHT_LAGE")
            .expect("FOKUSSTAPEL_ECHT_LAGE")
            .parse()
            .expect("Zahl");
        assert_eq!(
            super::orientierung(std::path::Path::new(&pfad)).unwrap(),
            lage
        );
    }
}
