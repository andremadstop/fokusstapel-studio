//! Datei-Reihen in expliziter Reihenfolge, Ordner lexikographisch sortiert.
use crate::{profil::fehler, Bild, StaplerFehler};
use std::path::{Path, PathBuf};

pub fn dateien(path: &Path) -> Result<Vec<PathBuf>, StaplerFehler> {
    let files = if path.is_dir() {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let p = entry?.path();
            if p.is_file() && unterstuetzt(&p) {
                files.push(p);
            }
        }
        files.sort();
        files
    } else {
        let text = std::fs::read_to_string(path)?;
        let base = path.parent().unwrap_or(Path::new("."));
        text.lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .map(|l| base.join(l.trim()))
            .collect()
    };
    if files.is_empty() {
        return Err(fehler("Reihe enthält keine Bilder"));
    }
    for p in &files {
        if !p.is_file() || !unterstuetzt(p) {
            return Err(fehler(
                "Reihenliste enthält fehlende oder nicht unterstützte Datei",
            ));
        }
    }
    Ok(files)
}
/// RAW-Endungen, für die rawler 0.8 einen Dekoder hat (geprüft im rawler-Quelltext,
/// `decoders::get_decoder`). Die Entwicklung (`roh::entwickeln`) nimmt davon nur
/// RGB-Bayer-Daten an: Fuji-X-Trans-RAF und lineare DNG werden mit einer klaren
/// Fehlermeldung abgelehnt. Mit echten Dateien geprüft ist bisher nur CR3.
pub const ROH_ENDUNGEN: &[&str] = &[
    "cr3", "cr2", "nef", "arw", "orf", "rw2", "raf", "dng", "pef",
];
/// Entwickelte Bildformate, gelesen über das `image`-Crate.
pub const BILD_ENDUNGEN: &[&str] = &["tif", "tiff", "jpg", "jpeg", "png"];

fn endung(p: &Path) -> Option<String> {
    p.extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
}
/// RAW-Datei, die über rawler entwickelt wird.
pub fn ist_roh(p: &Path) -> bool {
    endung(p).is_some_and(|e| ROH_ENDUNGEN.contains(&e.as_str()))
}
/// Von der Engine lesbare Quelldatei (RAW oder entwickeltes Bild).
pub fn unterstuetzt(p: &Path) -> bool {
    endung(p)
        .is_some_and(|e| ROH_ENDUNGEN.contains(&e.as_str()) || BILD_ENDUNGEN.contains(&e.as_str()))
}
/// Größte Bildfläche, die ein Bildleser des Workspace annimmt: 400 Megapixel.
///
/// Die Standardgrenze des `image`-Crates (512 MiB je Dekodierung) reicht für 45-MP-Kameras
/// nicht: Ein 16-Bit-RGB-TIFF mit 8256 × 5504 px belegt 272 MB als Ausgabepuffer, dazu
/// kommen die Zwischenpuffer des TIFF-Dekoders (gemessen: `vorschau::miniatur` scheiterte
/// daran). Ganz ohne Grenze liest der Dekoder aber jede Angabe im Dateikopf, eine kaputte
/// oder böswillige Datei könnte so Dutzende Gigabyte anfordern. 400 MP liegen mit
/// Abstand über heutigen Kameras (45–102 MP, Pixel-Shift-Aufnahmen bis 400 MP) und über
/// jedem Stapelergebnis aus solchen Quellen.
pub const BILD_HOECHSTPIXEL: u64 = 400_000_000;
/// Größte Kantenlänge (TIFF und PNG erlauben mehr, JPEG höchstens 65 535 px).
pub const BILD_HOECHSTKANTE: u32 = 65_535;
/// Byte je Pixel des breitesten Formats, das die Dekoder liefern (RGBA, 32-Bit-Gleitkomma).
const BREITESTES_PIXEL: u64 = 16;

/// Einheitliche Dekodergrenzen für alle Bildleser des Workspace (Quellbilder, Miniaturen,
/// Vollbild, Ergebnisvorschau): Kantenlänge höchstens [`BILD_HOECHSTKANTE`], Speicher der
/// Dekodierung höchstens [`BILD_HOECHSTPIXEL`] Pixel im breitesten Format (6,4 GB).
/// Das Speicherbudget der Engine (`Optionen::speicher_mb`) prüft unabhängig davon, ob die
/// ganze Reihe in den Arbeitsspeicher passt.
#[must_use]
pub fn bild_grenzen() -> image::Limits {
    let mut grenzen = image::Limits::default();
    grenzen.max_image_width = Some(BILD_HOECHSTKANTE);
    grenzen.max_image_height = Some(BILD_HOECHSTKANTE);
    grenzen.max_alloc = Some(BILD_HOECHSTPIXEL * BREITESTES_PIXEL);
    grenzen
}

/// Öffnet eine Bilddatei (JPEG, TIFF, PNG) mit erkanntem Format und [`bild_grenzen`].
/// Alle Leser des Workspace sollen hierüber gehen, damit große Bilder überall gleich
/// behandelt werden.
///
/// # Errors
/// Datei nicht lesbar.
pub fn bildleser(
    path: &Path,
) -> std::io::Result<image::ImageReader<std::io::BufReader<std::fs::File>>> {
    let mut leser = image::ImageReader::open(path)?.with_guessed_format()?;
    leser.limits(bild_grenzen());
    Ok(leser)
}

/// 16-Bit-RGB-TIFF in Streifen (wie [`crate::ausgabe::schreiben`] es schreibt), die
/// Streifen parallel entpackt mit demselben `tiff`-Decoder wie [`bildleser`], die Werte
/// sind also gleich. Die Datei wird einmal gelesen; alle Threads dekodieren aus denselben
/// Bytes (wird sie währenddessen ersetzt, mischen sich so keine zwei Fassungen).
/// `None`, wenn die Datei nicht so aufgebaut ist, über [`bild_grenzen`] liegt oder ein
/// Streifen nicht lesbar ist; dann den allgemeinen Weg über [`bildleser`] nehmen (der
/// meldet auch den Fehler).
#[must_use]
pub fn tiff16_lesen(path: &Path) -> Option<image::ImageBuffer<image::Rgb<u16>, Vec<u16>>> {
    use rayon::prelude::*;
    use tiff::decoder::{ChunkType, Decoder, DecodingResult};
    let ist_tiff = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("tif") || e.eq_ignore_ascii_case("tiff"));
    if !ist_tiff {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let oeffnen = || Decoder::new(std::io::Cursor::new(&bytes[..])).ok();
    let mut d = oeffnen()?;
    if d.colortype().ok()? != tiff::ColorType::RGB(16) || d.get_chunk_type() != ChunkType::Strip {
        return None;
    }
    let (b, h) = d.dimensions().ok()?;
    let (breite, hoehe) = (b as usize, h as usize);
    let grenzen = bild_grenzen();
    if grenzen.max_image_width.is_some_and(|g| b > g)
        || grenzen.max_image_height.is_some_and(|g| h > g)
        || grenzen
            .max_alloc
            .is_some_and(|g| (breite * hoehe * 6) as u64 > g)
    {
        return None;
    }
    let zeilen_je_streifen = d.chunk_dimensions().1 as usize;
    if zeilen_je_streifen == 0
        || d.strip_count().ok()? as usize != hoehe.div_ceil(zeilen_je_streifen)
    {
        return None;
    }
    let zeile = breite * 3;
    let mut daten = vec![0_u16; zeile * hoehe];
    daten
        .par_chunks_mut((zeile * zeilen_je_streifen).max(1))
        .enumerate()
        .try_for_each_init(oeffnen, |d, (k, ziel)| {
            match d.as_mut()?.read_chunk(u32::try_from(k).ok()?).ok()? {
                DecodingResult::U16(v) if v.len() == ziel.len() => {
                    ziel.copy_from_slice(&v);
                    Some(())
                }
                _ => None,
            }
        })?;
    image::ImageBuffer::from_raw(b, h, daten)
}

/// Gültige EXIF-Orientierung (1 bis 8); fehlt sie oder ist sie ungültig, 1 (aufrecht).
#[must_use]
pub fn orientierung_gueltig(wert: Option<u16>) -> u8 {
    match wert {
        Some(w @ 1..=8) => u8::try_from(w).unwrap_or(1),
        _ => 1,
    }
}

/// EXIF-Orientierung (1 bis 8) einer Quelldatei, wie Kamera und Bildbetrachter sie
/// anwenden: RAW aus den Metadaten der RAW-Datei ([`crate::roh::orientierung`]),
/// JPEG/TIFF/PNG aus dem Dateikopf. Ohne Angabe 1.
///
/// # Errors
/// Datei nicht lesbar oder Format unbekannt.
pub fn orientierung(path: &Path) -> Result<u8, StaplerFehler> {
    use image::ImageDecoder as _;
    if ist_roh(path) {
        return crate::roh::orientierung(path);
    }
    let mut dekoder = bildleser(path)?
        .into_decoder()
        .map_err(|e| fehler(&format!("Bild konnte nicht gelesen werden: {e}")))?;
    // Unlesbare EXIF-Daten machen das Bild nicht unlesbar: dann aufrecht.
    Ok(dekoder
        .orientation()
        .map_or(1, image::metadata::Orientation::to_exif))
}

/// Dekodiert eine Bilddatei (JPEG, TIFF, PNG) mit [`bild_grenzen`] und wendet ihre
/// EXIF-Orientierung an (alle acht Lagen): Das Ergebnis steht so, wie Kamera und
/// Bildbetrachter es zeigen. Unlesbare EXIF-Daten gelten als aufrecht.
///
/// # Errors
/// Datei nicht lesbar, Format unbekannt oder Grenze überschritten.
pub fn dekodieren(path: &Path) -> image::ImageResult<image::DynamicImage> {
    use image::ImageDecoder as _;
    let mut dekoder = bildleser(path)?.into_decoder()?;
    let lage = dekoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    // Wie `ImageReader::decode`: Den Ausgabepuffer gegen die Grenze buchen.
    let mut grenzen = bild_grenzen();
    grenzen.reserve(dekoder.total_bytes())?;
    dekoder.set_limits(grenzen)?;
    let mut bild = image::DynamicImage::from_decoder(dekoder)?;
    bild.apply_orientation(lage);
    Ok(bild)
}

/// Dreht bzw. spiegelt ein entwickeltes Bild in die Lage, die die EXIF-Orientierung
/// `lage` (1 bis 8) angibt; 1 und ungültige Werte lassen es unverändert.
///
/// # Errors
/// Bildmaße passen nicht zu den Pixeldaten.
pub fn drehen(bild: Bild, lage: u8) -> Result<Bild, StaplerFehler> {
    use rayon::prelude::*;
    if !(2..=8).contains(&lage) {
        return Ok(bild);
    }
    let (w, h) = (bild.breite, bild.hoehe);
    if w.checked_mul(h) != Some(bild.rgb.len()) {
        return Err(fehler("Bildmaße passen nicht zu den Pixeldaten"));
    }
    // Reine Umordnung der Pixel, zeilenweise parallel (früher `image::apply_orientation`
    // auf einem Kern plus Kopie). Lagen 5 bis 8 tauschen Breite und Höhe.
    let (breite, hoehe) = if lage >= 5 { (h, w) } else { (w, h) };
    let quelle = &bild.rgb;
    let mut rgb = vec![[0.0_f32; 3]; breite * hoehe];
    rgb.par_chunks_mut(breite.max(1))
        .enumerate()
        .for_each(|(y, zeile)| {
            for (x, p) in zeile.iter_mut().enumerate() {
                let (qx, qy) = match lage {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    _ => (w - 1 - y, x),
                };
                *p = quelle[qy * w + qx];
            }
        });
    let gedreht = Bild { breite, hoehe, rgb };
    gedreht.pruefen()?;
    Ok(gedreht)
}

/// Liest eine Quelldatei als lineares Bild in der Lage ihrer EXIF-Orientierung
/// (RAW über [`crate::entwickeln`], sonst über [`dekodieren`]).
///
/// # Errors
/// Datei nicht lesbar oder ungültig.
pub fn lesen(path: &Path) -> Result<Bild, StaplerFehler> {
    if ist_roh(path) {
        return Ok(crate::entwickeln(path)?.0);
    }
    let img = dekodieren(path)
        .map_err(|e| fehler(&format!("Bild konnte nicht gelesen werden: {e}")))?
        .into_rgb32f();
    let b = Bild {
        breite: img.width() as usize,
        hoehe: img.height() as usize,
        rgb: img.pixels().map(|p| p.0).collect(),
    };
    b.pruefen()?;
    Ok(b)
}
/// JSON ohne Überschreiben; Elternordner muss bewusst vorhanden sein.
pub fn json_schreiben(path: &Path, value: &impl serde::Serialize) -> Result<(), StaplerFehler> {
    use std::io::Write;
    let temp = crate::atomar::TempDatei::neu(path)?;
    serde_json::to_writer_pretty(temp.datei(), value)?;
    let mut file = temp.datei();
    file.write_all(b"\n")?;
    file.sync_all()?;
    temp.veroeffentlichen(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder as _, RgbImage};

    /// Aufrechtes, unsymmetrisches Muster: jede Ecke eine andere Farbe, dazu ein
    /// Verlauf, damit auch Spiegelungen auffallen.
    fn aufrecht(b: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(b, h, |x, y| {
            let ecke = match (x < b / 2, y < h / 2) {
                (true, true) => [230, 20, 20],
                (false, true) => [20, 230, 20],
                (true, false) => [20, 20, 230],
                (false, false) => [200, 200, 30],
            };
            let v = u8::try_from((x * 3 + y * 5) % 40).unwrap_or(0);
            image::Rgb([ecke[0] + v / 2, ecke[1] + v / 3, ecke[2] + v / 4])
        })
    }

    /// Gespeicherte Pixel zu einem aufrechten Bild und der EXIF-Orientierung `lage`, von
    /// Hand aus der EXIF-Norm hergeleitet (nicht über `image`): Anzeigepixel (x, y) kommt
    /// aus dem gespeicherten Pixel `quelle(x, y)`, gespeichert sind b_s × h_s Pixel.
    fn gespeichert(lage: u8, oben: &RgbImage) -> RgbImage {
        let (ab, ah) = oben.dimensions();
        let (sb, sh) = if lage >= 5 { (ah, ab) } else { (ab, ah) };
        let mut s = RgbImage::new(sb, sh);
        for y in 0..ah {
            for x in 0..ab {
                let (qx, qy) = match lage {
                    2 => (sb - 1 - x, y),
                    3 => (sb - 1 - x, sh - 1 - y),
                    4 => (x, sh - 1 - y),
                    5 => (y, x),
                    6 => (y, sh - 1 - x),
                    7 => (sb - 1 - y, sh - 1 - x),
                    8 => (sb - 1 - y, x),
                    _ => (x, y),
                };
                s.put_pixel(qx, qy, *oben.get_pixel(x, y));
            }
        }
        s
    }

    /// Minimaler EXIF-Block (TIFF-Kopf, ein IFD mit Orientation).
    fn exif_mit(lage: u8) -> Vec<u8> {
        let mut v = b"II*\0\x08\0\0\0\x01\0".to_vec();
        v.extend_from_slice(&0x0112_u16.to_le_bytes());
        v.extend_from_slice(&3_u16.to_le_bytes());
        v.extend_from_slice(&1_u32.to_le_bytes());
        v.extend_from_slice(&u32::from(lage).to_le_bytes());
        v.extend_from_slice(&0_u32.to_le_bytes());
        v
    }

    fn ordner(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("reihe-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn schreiben(pfad: &Path, bild: &RgbImage, lage: u8) {
        let datei = std::fs::File::create(pfad).unwrap();
        let (b, h) = bild.dimensions();
        match pfad.extension().and_then(|e| e.to_str()) {
            Some("jpg") => {
                let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(datei, 95);
                enc.set_exif_metadata(exif_mit(lage)).unwrap();
                enc.write_image(bild, b, h, image::ExtendedColorType::Rgb8)
                    .unwrap();
            }
            Some("png") => {
                let mut enc = image::codecs::png::PngEncoder::new(datei);
                enc.set_exif_metadata(exif_mit(lage)).unwrap();
                enc.write_image(bild, b, h, image::ExtendedColorType::Rgb8)
                    .unwrap();
            }
            _ => {
                // 16 Bit wie die Kamera-TIFFs, Orientation als eigenes Feld.
                let daten: Vec<u16> = bild.as_raw().iter().map(|&v| u16::from(v) * 257).collect();
                let mut tiff = tiff::encoder::TiffEncoder::new(datei).unwrap();
                let mut img = tiff
                    .new_image::<tiff::encoder::colortype::RGB16>(b, h)
                    .unwrap();
                img.encoder()
                    .write_tag(tiff::tags::Tag::Orientation, u16::from(lage))
                    .unwrap();
                img.write_data(&daten).unwrap();
            }
        }
    }

    /// `drehen` bringt jede der acht Lagen aufrecht (Vergleich mit der Herleitung von
    /// Hand); Negativkontrolle: ohne Drehung stimmen 2 bis 8 nicht.
    #[test]
    fn drehen_alle_acht_lagen() {
        let oben = aufrecht(6, 4);
        let als_bild = |r: &RgbImage| Bild {
            breite: r.width() as usize,
            hoehe: r.height() as usize,
            rgb: r
                .pixels()
                .map(|p| p.0.map(|v| f32::from(v) / 255.0))
                .collect(),
        };
        let erwartet = als_bild(&oben);
        for lage in 1..=8 {
            let roh = als_bild(&gespeichert(lage, &oben));
            if lage > 1 {
                assert_ne!(roh.rgb, erwartet.rgb, "Lage {lage}: Testbild unwirksam");
            }
            let g = drehen(roh, lage).unwrap();
            assert_eq!([g.breite, g.hoehe], [6, 4], "Lage {lage}");
            assert_eq!(g.rgb, erwartet.rgb, "Lage {lage}");
        }
    }

    /// Paralleles Lesen des Engine-TIFFs liefert dieselben Werte wie `bildleser`, auch mit
    /// angebrochenem letztem Streifen (101 Zeilen, 32 je Streifen). Gegenproben: 8-Bit-TIFF
    /// und PNG gehen nicht über diesen Weg.
    #[test]
    fn tiff16_parallel_gleich_bildleser() {
        let dir = ordner("tiff16");
        let (w, h) = (37_usize, 101_usize);
        let b = Bild {
            breite: w,
            hoehe: h,
            rgb: (0..w * h)
                .map(|i| [(i % 97) as f32 / 97.0, (i % 13) as f32 / 13.0, 0.25])
                .collect(),
        };
        let p = dir.join("e.tiff");
        let _ = std::fs::remove_file(&p);
        crate::ausgabe::schreiben(&p, &b, &crate::Exif::default(), &crate::Ausgabe::default())
            .unwrap();
        let parallel = tiff16_lesen(&p).expect("Engine-TIFF parallel lesbar");
        let allgemein = bildleser(&p).unwrap().decode().unwrap().into_rgb16();
        assert_eq!(parallel.dimensions(), allgemein.dimensions());
        assert_eq!(parallel.as_raw(), allgemein.as_raw());

        let acht = dir.join("acht.tiff");
        RgbImage::from_pixel(5, 4, image::Rgb([1, 2, 3]))
            .save(&acht)
            .unwrap();
        assert!(tiff16_lesen(&acht).is_none());
        let png = dir.join("p.png");
        image::ImageBuffer::<image::Rgb<u16>, _>::from_pixel(5, 4, image::Rgb([1, 2, 3]))
            .save(&png)
            .unwrap();
        assert!(tiff16_lesen(&png).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Die parallele Umordnung entspricht `image::apply_orientation` für alle acht Lagen
    /// (ungerades, nicht quadratisches Bild, alle Pixel verschieden).
    #[test]
    fn drehen_gleich_image_orientierung() {
        let (w, h) = (7_usize, 5_usize);
        let b = Bild {
            breite: w,
            hoehe: h,
            rgb: (0..w * h).map(|i| [i as f32, 0.5, -(i as f32)]).collect(),
        };
        for lage in 1..=8_u8 {
            let mut d = image::DynamicImage::ImageRgb32F(
                image::Rgb32FImage::from_raw(w as u32, h as u32, b.rgb.as_flattened().to_vec())
                    .unwrap(),
            );
            d.apply_orientation(image::metadata::Orientation::from_exif(lage).unwrap());
            let r = d.into_rgb32f();
            let g = drehen(b.clone(), lage).unwrap();
            assert_eq!(
                [g.breite, g.hoehe],
                [r.width() as usize, r.height() as usize]
            );
            assert_eq!(g.rgb.as_flattened(), r.as_raw().as_slice(), "Lage {lage}");
        }
    }

    /// TIFF, PNG und JPEG mit Orientation 3, 6 und 8: `dekodieren` und `lesen` liefern
    /// das aufrechte Bild. JPEG gegen dieselbe Datei ohne Drehung dekodiert und von Hand
    /// gedreht (verlustbehaftet, aber bitgleich dekodiert). Negativkontrolle: dieselben
    /// Pixel mit Orientation 1 liegen nicht aufrecht.
    #[test]
    fn dekodieren_dreht_tiff_png_jpeg() {
        let dir = ordner("drehen");
        let oben = aufrecht(48, 32);
        for endung in ["tif", "png", "jpg"] {
            for lage in [3_u8, 6, 8] {
                let roh = gespeichert(lage, &oben);
                let p = dir.join(format!("l{lage}.{endung}"));
                schreiben(&p, &roh, lage);
                assert_eq!(orientierung(&p).unwrap(), lage, "{endung} {lage}");
                let erwartet = if endung == "jpg" {
                    // Dieselbe Datei ohne Drehung (plain `decode`), von Hand aufgerichtet.
                    let flach = bildleser(&p).unwrap().decode().unwrap().into_rgb8();
                    let mut aus = RgbImage::new(48, 32);
                    let probe = gespeichert(
                        lage,
                        &RgbImage::from_fn(48, 32, |x, y| {
                            image::Rgb([u8::try_from(x).unwrap(), u8::try_from(y).unwrap(), 0])
                        }),
                    );
                    for (qx, qy, px) in probe.enumerate_pixels() {
                        aus.put_pixel(
                            u32::from(px.0[0]),
                            u32::from(px.0[1]),
                            *flach.get_pixel(qx, qy),
                        );
                    }
                    aus
                } else {
                    oben.clone()
                };
                let d = dekodieren(&p).unwrap().into_rgb8();
                assert_eq!(d.dimensions(), (48, 32), "{endung} {lage}");
                assert!(d == erwartet, "{endung} Lage {lage}: nicht aufrecht");
                let b = lesen(&p).unwrap();
                assert_eq!([b.breite, b.hoehe], [48, 32], "{endung} {lage}");
                // Negativkontrolle: gleiche Pixel, Orientation 1.
                let n = dir.join(format!("n{lage}.{endung}"));
                schreiben(&n, &roh, 1);
                assert_eq!(orientierung(&n).unwrap(), 1);
                let d = dekodieren(&n).unwrap().into_rgb8();
                assert!(d != erwartet, "{endung} Lage {lage}: Negativkontrolle");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ungueltige_orientierung_ist_aufrecht() {
        assert_eq!(orientierung_gueltig(None), 1);
        assert_eq!(orientierung_gueltig(Some(0)), 1);
        assert_eq!(orientierung_gueltig(Some(9)), 1);
        assert_eq!(orientierung_gueltig(Some(6)), 6);
        let b = Bild {
            breite: 2,
            hoehe: 1,
            rgb: vec![[0.0; 3], [1.0; 3]],
        };
        assert_eq!(drehen(b, 0).unwrap().rgb, vec![[0.0; 3], [1.0; 3]]);
    }
}
