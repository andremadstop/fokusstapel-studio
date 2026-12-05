//! Speichern als TIFF/PNG/JPEG: Rundreise der Pixel, EXIF lesbar, nie überschreiben.
//!
//! Fixtures schreibt der unabhängige TIFF-Schreiber der Engine (`fokus_stapler::schreiben`,
//! tiff-Crate); zurückgelesen wird mit den Dekodern von `image` und einem eigenen,
//! vom Produktionscode getrennten IFD-Leser in dieser Datei.

// Testbilder sind höchstens einige hunderttausend Pixel groß: Zahlumwandlungen zu f32/f64
// und u64→usize verlieren hier weder Genauigkeit noch Stellen.
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
use fokus_stapler::{schreiben, Ausgabe, Bild, Exif, Tonwert};
use image::{ImageDecoder, ImageReader};
use std::{
    collections::HashMap,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use studio_kern::{
    export::{dateiname, speichern, RETUSCHE_ERGEBNIS, SOFTWARE},
    sitzung::{Einstellungen, Ergebnis, Format},
    Methode, MethodenParameter,
};

type Testergebnis = Result<(), Box<dyn Error>>;

fn arbeitsordner(name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let p = std::env::temp_dir().join(format!("export-test-{}-{name}", std::process::id()));
    if p.exists() {
        fs::remove_dir_all(&p)?;
    }
    fs::create_dir_all(&p)?;
    Ok(p)
}

fn exif_vorgabe() -> Exif {
    Exif {
        make: "Testkamera".into(),
        model: "Modell X1".into(),
        lens_model: Some("Makro 100 mm".into()),
        focal_length: Some([100, 1]),
        fnumber: Some([56, 10]),
        exposure_time: Some([1, 160]),
        iso: Some(200),
        date_time_original: Some("2026:12:04 10:11:12".into()),
        focal_length_35mm: Some(160),
        ..Exif::default()
    }
}

/// Texturiertes Testbild mit glatten Verläufen und feinem Muster, lineares RGB.
fn testbild(breite: usize, hoehe: usize, phase: f32) -> Bild {
    let mut rgb = Vec::with_capacity(breite * hoehe);
    for y in 0..hoehe {
        for x in 0..breite {
            let (fx, fy) = (x as f32 / breite as f32, y as f32 / hoehe as f32);
            let muster = if (x / 4 + y / 4) % 2 == 0 { 0.08 } else { 0.0 };
            rgb.push([
                0.1 + 0.6 * fx + muster,
                0.1 + 0.6 * fy,
                0.3 + 0.3 * (fx * 7.0 + fy * 3.0 + phase).sin(),
            ]);
        }
    }
    Bild { breite, hoehe, rgb }
}

fn engine_tiff(pfad: &Path, bild: &Bild, exif: &Exif) -> Testergebnis {
    schreiben(
        pfad,
        bild,
        exif,
        &Ausgabe {
            tonwert: Tonwert::Srgb16,
            belichtung_ev: 0.0,
        },
    )?;
    Ok(())
}

/// Ergebnis mit Quellbild (TIFF mit EXIF) und Ergebnisbild (TIFF ohne EXIF).
fn ergebnis(wurzel: &Path) -> Result<Ergebnis, Box<dyn Error>> {
    let quellen = wurzel.join("Käfer: Serie 1");
    let ordner = wurzel.join("ergebnisse/001");
    fs::create_dir_all(&quellen)?;
    fs::create_dir_all(&ordner)?;
    let quelle = quellen.join("IMG_0001.tif");
    engine_tiff(&quelle, &testbild(40, 30, 0.0), &exif_vorgabe())?;
    let bild = ordner.join("stapel.tiff");
    engine_tiff(&bild, &testbild(97, 61, 1.0), &Exif::default())?;
    Ok(Ergebnis {
        nummer: 1,
        einstellungen: Einstellungen::default(),
        quellen: vec![quelle],
        ordner: ordner.clone(),
        bild,
        vorschau: ordner.join("vorschau.png"),
        tiefenkarte: None,
        dauer_s: 1.0,
        erstellt: 0,
        favorit: false,
        retuschiert: false,
        hinweise: Vec::new(),
    })
}

fn rgb16(pfad: &Path) -> Result<image::ImageBuffer<image::Rgb<u16>, Vec<u16>>, Box<dyn Error>> {
    Ok(ImageReader::open(pfad)?
        .with_guessed_format()?
        .decode()?
        .into_rgb16())
}

// ------------------------------------------------ unabhängiger IFD-Leser für die Prüfung

#[derive(Debug, Clone, PartialEq)]
enum W {
    Text(String),
    Zahl(Vec<u32>),
    Bruch(u32, u32),
    Roh(Vec<u8>),
}

/// Liest IFD0 und (falls vorhanden) das EXIF-IFD einer TIFF-Struktur in eine Tabelle.
fn tags(d: &[u8]) -> Result<HashMap<u16, W>, Box<dyn Error>> {
    let le = match &d[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return Err("kein TIFF-Kopf".into()),
    };
    let g16 = |o: usize| {
        let a = [d[o], d[o + 1]];
        if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    };
    let g32 = |o: usize| {
        let a = [d[o], d[o + 1], d[o + 2], d[o + 3]];
        if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    if g16(2) != 42 {
        return Err("TIFF-Magie fehlt".into());
    }
    let mut aus = HashMap::new();
    let mut offen = vec![g32(4) as usize];
    while let Some(ifd) = offen.pop() {
        for k in 0..g16(ifd) as usize {
            let e = ifd + 2 + 12 * k;
            let (tag, typ, n) = (g16(e), g16(e + 2), g32(e + 4) as usize);
            let groesse = match typ {
                1 | 2 | 7 => 1,
                3 => 2,
                4 => 4,
                5 => 8,
                _ => continue,
            };
            let ort = if n * groesse <= 4 {
                e + 8
            } else {
                g32(e + 8) as usize
            };
            let w = match typ {
                2 => W::Text(
                    String::from_utf8(d[ort..ort + n].to_vec())?
                        .trim_end_matches('\0')
                        .into(),
                ),
                3 => W::Zahl((0..n).map(|i| u32::from(g16(ort + 2 * i))).collect()),
                4 => W::Zahl((0..n).map(|i| g32(ort + 4 * i)).collect()),
                5 => W::Bruch(g32(ort), g32(ort + 4)),
                _ => W::Roh(d[ort..ort + n].to_vec()),
            };
            if tag == 34665 {
                if let W::Zahl(v) = &w {
                    offen.push(v[0] as usize);
                }
            }
            aus.insert(tag, w);
        }
    }
    Ok(aus)
}

fn pruefe_exif(t: &HashMap<u16, W>) {
    let text = |s: &str| W::Text(s.into());
    assert_eq!(t.get(&271), Some(&text("Testkamera")), "Make");
    assert_eq!(t.get(&272), Some(&text("Modell X1")), "Model");
    assert_eq!(t.get(&305), Some(&text(SOFTWARE)), "Software");
    assert!(SOFTWARE.starts_with("fokusstapel-studio "));
    assert_eq!(t.get(&42036), Some(&text("Makro 100 mm")), "Objektiv");
    assert_eq!(t.get(&33437), Some(&W::Bruch(56, 10)), "Blende");
    assert_eq!(t.get(&33434), Some(&W::Bruch(1, 160)), "Belichtung");
    assert_eq!(t.get(&34855), Some(&W::Zahl(vec![200])), "ISO");
    assert_eq!(t.get(&37386), Some(&W::Bruch(100, 1)), "Brennweite");
    assert_eq!(t.get(&41989), Some(&W::Zahl(vec![160])), "Brennweite KB");
    assert_eq!(
        t.get(&36867),
        Some(&text("2026:12:04 10:11:12")),
        "Aufnahmezeit"
    );
    assert_eq!(
        t.get(&36864),
        Some(&W::Roh(b"0230".to_vec())),
        "ExifVersion"
    );
}

fn pruefe_masse(t: &HashMap<u16, W>, breite: u32, hoehe: u32) {
    assert_eq!(
        t.get(&40962),
        Some(&W::Zahl(vec![breite])),
        "PixelXDimension"
    );
    assert_eq!(
        t.get(&40963),
        Some(&W::Zahl(vec![hoehe])),
        "PixelYDimension"
    );
}

fn exif_aus_bild(pfad: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut dec = ImageReader::open(pfad)?
        .with_guessed_format()?
        .into_decoder()?;
    Ok(dec.exif_metadata()?.ok_or("kein EXIF im Bild")?)
}

/// Externe Gegenprobe, wenn exiftool installiert ist (sonst übersprungen, nicht bestanden).
fn exiftool_sagt(pfad: &Path) -> Option<String> {
    let aus = Command::new("exiftool")
        .args(["-s", "-Make", "-Model", "-LensModel", "-FNumber", "-ISO"])
        .arg(pfad)
        .output()
        .ok()?;
    aus.status
        .success()
        .then(|| String::from_utf8_lossy(&aus.stdout).into_owned())
}

fn pruefe_exiftool(pfad: &Path) {
    if let Some(s) = exiftool_sagt(pfad) {
        assert!(s.contains("Testkamera"), "exiftool: {s}");
        assert!(s.contains("Makro 100 mm"), "exiftool: {s}");
        assert!(s.contains("5.6"), "exiftool: {s}");
        assert!(s.contains("200"), "exiftool: {s}");
    } else {
        eprintln!("exiftool nicht verfügbar, externe Gegenprobe ausgelassen");
    }
}

// ------------------------------------------------ Tests

#[test]
fn tiff_rundreise_verlustfrei_mit_deflate_und_exif() -> Testergebnis {
    let w = arbeitsordner("tiff")?;
    let e = ergebnis(&w)?;
    let ziel = w.join("aus.tiff");
    let pfad = speichern(&e, Format::Tiff16, &ziel)?;
    assert_eq!(pfad, ziel);

    let original = rgb16(&e.bild)?;
    let gelesen = ImageReader::open(&ziel)?.with_guessed_format()?.decode()?;
    assert_eq!(gelesen.color(), image::ColorType::Rgb16);
    assert_eq!((gelesen.width(), gelesen.height()), (97, 61));
    assert_eq!(gelesen.into_rgb16().as_raw(), original.as_raw());

    let daten = fs::read(&ziel)?;
    let t = tags(&daten)?;
    pruefe_exif(&t);
    // PixelX/YDimension sind in TIFF nicht erlaubt; die Maße stehen in IFD0.
    assert!(!t.contains_key(&40962) && !t.contains_key(&40963));
    assert_eq!(t.get(&256), Some(&W::Zahl(vec![97])));
    assert_eq!(t.get(&257), Some(&W::Zahl(vec![61])));
    assert_eq!(t.get(&259), Some(&W::Zahl(vec![8])), "Compression Deflate");
    assert_eq!(t.get(&317), Some(&W::Zahl(vec![2])), "Prädiktor");
    assert_eq!(t.get(&258), Some(&W::Zahl(vec![16, 16, 16])));
    pruefe_exiftool(&ziel);
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn tiff_komprimiert_glattes_bild_wirklich() -> Testergebnis {
    // Negativkontrolle gegen eine Kompression, die nur so heißt.
    let w = arbeitsordner("glatt")?;
    let mut e = ergebnis(&w)?;
    let glatt = Bild {
        // 700 Zeilen ergeben drei Streifen zu je 341 Zeilen.
        breite: 256,
        hoehe: 700,
        rgb: (0..256 * 700)
            .map(|i| {
                let x = (i % 256) as f32 / 256.0;
                [0.2 + 0.5 * x, 0.4, 0.6 - 0.3 * x]
            })
            .collect(),
    };
    e.bild = w.join("glatt.tiff");
    engine_tiff(&e.bild, &glatt, &Exif::default())?;
    let ziel = w.join("glatt-aus.tiff");
    speichern(&e, Format::Tiff16, &ziel)?;
    let roh = 256 * 700 * 6;
    let groesse = fs::metadata(&ziel)?.len() as usize;
    assert!(groesse * 4 < roh, "{groesse} Byte statt unter {}", roh / 4);
    assert_eq!(rgb16(&ziel)?.as_raw(), rgb16(&e.bild)?.as_raw());
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn png_rundreise_verlustfrei_mit_exif() -> Testergebnis {
    let w = arbeitsordner("png")?;
    let e = ergebnis(&w)?;
    let ziel = w.join("aus.png");
    speichern(&e, Format::Png16, &ziel)?;
    let gelesen = ImageReader::open(&ziel)?.with_guessed_format()?.decode()?;
    assert_eq!(gelesen.color(), image::ColorType::Rgb16);
    assert_eq!((gelesen.width(), gelesen.height()), (97, 61));
    assert_eq!(gelesen.into_rgb16().as_raw(), rgb16(&e.bild)?.as_raw());
    let t = tags(&exif_aus_bild(&ziel)?)?;
    pruefe_exif(&t);
    pruefe_masse(&t, 97, 61);
    pruefe_exiftool(&ziel);
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn jpeg_rundreise_innerhalb_toleranz_mit_exif() -> Testergebnis {
    let w = arbeitsordner("jpeg")?;
    let e = ergebnis(&w)?;
    let ziel = w.join("aus.jpg");
    speichern(&e, Format::Jpeg { qualitaet: 95 }, &ziel)?;
    let gelesen = ImageReader::open(&ziel)?.with_guessed_format()?.decode()?;
    assert_eq!(gelesen.color(), image::ColorType::Rgb8);
    assert_eq!((gelesen.width(), gelesen.height()), (97, 61));
    let ist = gelesen.into_rgb8();
    let soll = image::DynamicImage::ImageRgb16(rgb16(&e.bild)?).to_rgb8();
    let summe: u64 = ist
        .as_raw()
        .iter()
        .zip(soll.as_raw())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    let mittel = summe as f64 / soll.as_raw().len() as f64;
    assert!(mittel < 3.0, "mittlere Abweichung {mittel}");
    let t = tags(&exif_aus_bild(&ziel)?)?;
    pruefe_exif(&t);
    pruefe_masse(&t, 97, 61);
    pruefe_exiftool(&ziel);

    // Kette: das JPEG als Quellbild liefert dieselben EXIF-Daten weiter (JPEG-Lesepfad).
    let mut e2 = e.clone();
    e2.quellen = vec![ziel.clone()];
    let ziel2 = w.join("kette.png");
    speichern(&e2, Format::Png16, &ziel2)?;
    pruefe_exif(&tags(&exif_aus_bild(&ziel2)?)?);
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn ueberschreibt_nie_und_hinterlaesst_keine_temporaeren_dateien() -> Testergebnis {
    let w = arbeitsordner("vorhanden")?;
    let e = ergebnis(&w)?;
    let ziel = w.join("da.tiff");
    fs::write(&ziel, b"alt")?;
    for format in [
        Format::Tiff16,
        Format::Png16,
        Format::Jpeg { qualitaet: 90 },
    ] {
        let fehler = speichern(&e, format, &ziel).err().ok_or("kein Fehler")?;
        let text = fehler.to_string();
        assert!(text.contains("nie überschrieben"), "{text}");
    }
    assert_eq!(fs::read(&ziel)?, b"alt");
    // Auch der Vorschlagsname im Ordner wird nicht überschrieben.
    let erster = speichern(&e, Format::Png16, &w)?;
    let inhalt = fs::read(&erster)?;
    assert!(speichern(&e, Format::Png16, &w).is_err());
    assert_eq!(fs::read(&erster)?, inhalt);
    let reste: Vec<_> = fs::read_dir(&w)?
        .filter_map(Result::ok)
        .filter(|d| d.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(reste.is_empty(), "{reste:?}");
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn ordner_ziel_ergibt_vorschlagsnamen() -> Testergebnis {
    let w = arbeitsordner("ordner")?;
    let mut e = ergebnis(&w)?;
    e.einstellungen.regler = MethodenParameter {
        methode: Methode::Tiefenkarte,
        radius: 12,
        glaettung: 3,
    };
    let ziele = w.join("ziel");
    fs::create_dir(&ziele)?;
    let pfad = speichern(&e, Format::Jpeg { qualitaet: 80 }, &ziele)?;
    assert_eq!(pfad, ziele.join("Käfer_ Serie 1_tiefenkarte-12-3.jpg"));
    assert!(pfad.is_file());
    let pfad = speichern(&e, Format::Tiff16, &ziele)?;
    assert_eq!(pfad, ziele.join("Käfer_ Serie 1_tiefenkarte-12-3.tiff"));
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn dateiname_nach_schema() -> Testergebnis {
    let w = arbeitsordner("name")?;
    let mut e = ergebnis(&w)?;
    assert_eq!(
        dateiname(Path::new("/x/Fliege"), &e),
        "Fliege_pyramide-8-4.tiff"
    );
    e.retuschiert = true;
    e.einstellungen.format = Format::Png16;
    e.einstellungen.regler.methode = Methode::Gewichtet;
    assert_eq!(
        dateiname(Path::new("/x/Fliege"), &e),
        "Fliege_gewichtet-8-4_r.png"
    );
    assert_eq!(
        dateiname(Path::new("/x/a\\b?"), &e),
        "a_b__gewichtet-8-4_r.png"
    );
    assert_eq!(
        dateiname(Path::new("/"), &e),
        "fokusstapel_gewichtet-8-4_r.png"
    );
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn retuscheebene_hat_vorrang_und_fehlt_mit_klartext() -> Testergebnis {
    let w = arbeitsordner("retusche")?;
    let mut e = ergebnis(&w)?;
    e.retuschiert = true;
    let ziel = w.join("r.png");
    let text = speichern(&e, Format::Png16, &ziel)
        .err()
        .ok_or("kein Fehler")?
        .to_string();
    assert!(text.contains("Retuscheebene"), "{text}");
    assert!(!ziel.exists());

    let ebene = e.ordner.join(RETUSCHE_ERGEBNIS);
    fs::create_dir_all(ebene.parent().ok_or("kein Elternordner")?)?;
    engine_tiff(&ebene, &testbild(97, 61, 2.5), &Exif::default())?;
    speichern(&e, Format::Png16, &ziel)?;
    let ist = rgb16(&ziel)?;
    assert_eq!(ist.as_raw(), rgb16(&ebene)?.as_raw());
    assert_ne!(ist.as_raw(), rgb16(&e.bild)?.as_raw());
    let ordnerziel = speichern(&e, Format::Png16, &w)?;
    assert!(ordnerziel
        .to_string_lossy()
        .ends_with("_pyramide-8-4_r.png"));
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn ohne_lesbare_quelle_kommt_exif_aus_dem_ergebnisbild() -> Testergebnis {
    let w = arbeitsordner("ersatz")?;
    let mut e = ergebnis(&w)?;
    // Engine-Ergebnis mit EXIF, Quelle verschwunden.
    e.bild = w.join("mit-exif.tiff");
    engine_tiff(&e.bild, &testbild(20, 10, 0.0), &exif_vorgabe())?;
    e.quellen = vec![w.join("gibt-es-nicht.tif")];
    let ziel = w.join("ersatz.png");
    speichern(&e, Format::Png16, &ziel)?;
    pruefe_exif(&tags(&exif_aus_bild(&ziel)?)?);
    fs::remove_dir_all(&w)?;
    Ok(())
}

#[test]
fn ungueltige_qualitaet_und_fehlendes_bild_sind_fehler() -> Testergebnis {
    let w = arbeitsordner("fehler")?;
    let mut e = ergebnis(&w)?;
    for q in [0, 101] {
        assert!(speichern(&e, Format::Jpeg { qualitaet: q }, &w.join("q.jpg")).is_err());
    }
    e.bild = w.join("fehlt.tiff");
    let text = speichern(&e, Format::Tiff16, &w.join("x.tiff"))
        .err()
        .ok_or("kein Fehler")?
        .to_string();
    assert!(text.contains("fehlt.tiff"), "{text}");
    assert!(!w.join("x.tiff").exists());
    fs::remove_dir_all(&w)?;
    Ok(())
}
