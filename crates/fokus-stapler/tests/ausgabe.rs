use fokus_stapler::{ausgabe::tonwert, schreiben, Ausgabe, Bild, Exif, Tonwert};
use std::{fs::File, io::Cursor, process::Command};
use tiff::{
    decoder::{Decoder, DecodingResult},
    tags::Tag,
};

fn option(tonwert: Tonwert) -> Ausgabe {
    Ausgabe {
        tonwert,
        belichtung_ev: 0.0,
    }
}

#[test]
fn knie_ist_stetig_monoton_und_erhaelt_farbverhaeltnisse() {
    let options = option(Tonwert::Linear16);
    let mut last = 0;
    for n in 0..=10000 {
        let x = n as f32 / 1000.0;
        let p = tonwert([x, x / 2.0, x / 4.0], &options);
        assert!(p[0] >= last);
        assert!((p[0] as i32 - 2 * p[1] as i32).abs() <= 1);
        last = p[0];
    }
    assert!(
        (tonwert([0.8; 3], &options)[0] as i32 - tonwert([0.80001; 3], &options)[0] as i32).abs()
            <= 1
    );
    assert_eq!(tonwert([0.25; 3], &options), [16384; 3]);
    assert_eq!(tonwert([-1.0; 3], &options), [0; 3]);
}

#[test]
fn belichtung_ist_fest_und_gamma_erst_in_ausgabe() {
    let mut options = option(Tonwert::Linear16);
    options.belichtung_ev = 1.0;
    assert_eq!(tonwert([0.125; 3], &options), [16384; 3]);
    options.tonwert = Tonwert::Srgb16;
    assert!((tonwert([0.125; 3], &options)[0] as i32 - 35199).abs() <= 1);
    options.belichtung_ev = f32::NAN;
    assert!(options.pruefen().is_err());
}

#[test]
fn tiff16_exif_und_pixel_roundtrip_ohne_private_tags() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/testdaten/synthetisch")
        .join(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
                .to_string(),
        );
    std::fs::create_dir_all(&root).unwrap();
    let image = Bild {
        breite: 32,
        hoehe: 67,
        rgb: (0..32 * 67)
            .map(|i| [i as f32 / 10000.0, 0.1, 0.02])
            .collect(),
    };
    let exif = Exif {
        focal_length_35mm_abgeleitet: false,
        make: "Testkamera".into(),
        model: "Synthetisch".into(),
        lens_model: Some("Testoptik".into()),
        focal_length: Some([50, 1]),
        focal_length_35mm: Some(50),
        focal_plane_x_resolution: Some([4000, 1]),
        focal_plane_y_resolution: Some([4000, 1]),
        focal_plane_resolution_unit: Some(3),
        fnumber: Some([8, 1]),
        exposure_time: Some([1, 100]),
        iso: Some(100),
        date_time_original: Some("2000:01:01 00:00:00".into()),
    };
    for mode in [Tonwert::Srgb16, Tonwert::Linear16, Tonwert::WieEingabe] {
        let path = root.join(format!("{:?}-{}.tiff", mode, std::process::id()));
        schreiben(&path, &image, &exif, &option(mode)).unwrap();
        assert!(schreiben(&path, &image, &exif, &option(mode)).is_err());
        let bytes = std::fs::read(&path).unwrap();
        let mut decoder = Decoder::new(Cursor::new(bytes.clone())).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (32, 67));
        assert_eq!(
            decoder.get_tag_u16_vec(Tag::BitsPerSample).unwrap(),
            [16, 16, 16]
        );
        assert_eq!(decoder.get_tag_u32(Tag::Orientation).unwrap(), 1);
        let DecodingResult::U16(samples) = decoder.read_image().unwrap() else {
            panic!("TIFF nicht U16")
        };
        let expected: Vec<u16> = image
            .rgb
            .iter()
            .flat_map(|p| tonwert(*p, &option(mode)))
            .collect();
        assert_eq!(samples, expected);
        // Unabhängiger TIFF/EXIF-Leser aus rawler, einschließlich EXIF-Unterverzeichnis.
        use rawler::formats::tiff::{reader::TiffReader, GenericTiffReader};
        let reader = GenericTiffReader::new_with_buffer(&bytes, 0, 0, None).unwrap();
        let ifd = reader.root_ifd().get_sub_ifd(34665_u16).unwrap();
        assert_eq!(
            ifd.get_entry(36864_u16).unwrap().value,
            rawler::formats::tiff::Value::Undefined(b"0230".to_vec())
        );
        assert_eq!(
            ifd.get_entry(40961_u16).unwrap().force_u16(0),
            if mode == Tonwert::Srgb16 { 1 } else { 65535 }
        );
        if mode == Tonwert::WieEingabe {
            let description = decoder.get_tag_ascii_string(Tag::ImageDescription).unwrap();
            assert!(
                description.contains("Rec.709 gamma 0.45") && description.contains("ohne Knie")
            );
        }
        assert_eq!(ifd.get_entry(41989_u16).unwrap().force_u16(0), 50);
        assert_eq!(ifd.get_entry(34855_u16).unwrap().force_u16(0), 100);
        for tag in [34853_u16, 37500, 42032, 42033, 42037] {
            assert!(reader.root_ifd().get_entry_recursive(tag).is_none());
        }
        // Wiederholung muss bytegleich sein, bei gleicher Optionen-/Bildfolge.
        let second = root.join(format!("{:?}-{}-zweiter.tiff", mode, std::process::id()));
        schreiben(&second, &image, &exif, &option(mode)).unwrap();
        assert_eq!(bytes, std::fs::read(second).unwrap());
        if Command::new("exiftool").arg("-ver").output().is_ok() {
            let output = Command::new("exiftool")
                .args([
                    "-j",
                    "-n",
                    "-Make",
                    "-Model",
                    "-LensModel",
                    "-FocalLength",
                    "-FocalLengthIn35mmFormat",
                    "-FocalPlaneXResolution",
                    "-FocalPlaneYResolution",
                    "-FocalPlaneResolutionUnit",
                    "-FNumber",
                    "-ExposureTime",
                    "-ISO",
                    "-DateTimeOriginal",
                    "-BitsPerSample",
                    "-GPSLatitude",
                    "-SerialNumber",
                ])
                .arg(&path)
                .output()
                .unwrap();
            assert!(output.status.success());
            let v: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(v[0]["FocalLengthIn35mmFormat"], 50);
            assert_eq!(v[0]["LensModel"], "Testoptik");
            assert_eq!(v[0]["BitsPerSample"], "16 16 16");
            assert_eq!(v[0]["FocalPlaneXResolution"], 4000);
            assert_eq!(v[0]["FNumber"], 8);
            assert_eq!(v[0]["Make"], "Testkamera");
            assert_eq!(v[0]["Model"], "Synthetisch");
            assert_eq!(v[0]["FocalLength"], 50);
            assert_eq!(v[0]["FocalPlaneYResolution"], 4000);
            assert_eq!(v[0]["FocalPlaneResolutionUnit"], 3);
            assert_eq!(v[0]["ExposureTime"], 0.01);
            assert_eq!(v[0]["ISO"], 100);
            assert_eq!(v[0]["DateTimeOriginal"], "2000:01:01 00:00:00");
            assert!(v[0].get("SerialNumber").is_none());
            assert!(v[0].get("GPSLatitude").is_none());
        }
        assert!(File::open(path).is_ok());
    }
}

#[test]
fn fehlerhafte_eingabe_und_bildgroesse_werden_abgewiesen() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/testdaten/synthetisch")
        .join(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
                .to_string(),
        );
    std::fs::create_dir_all(&root).unwrap();
    let invalid = root.join("ungueltig.CR3");
    std::fs::write(&invalid, b"kein Rohbild").unwrap();
    assert!(fokus_stapler::entwickeln(&invalid).is_err());
    assert!(fokus_stapler::befund(&invalid).is_err());
    let bad = Bild {
        breite: 2,
        hoehe: 2,
        rgb: vec![[0.0; 3]],
    };
    assert!(bad.pruefen().is_err());
    let out = root.join("darf-nicht-existieren.tiff");
    assert!(schreiben(&out, &bad, &Exif::default(), &Ausgabe::default()).is_err());
    assert!(!out.exists());
}

#[test]
fn atomare_paare_fehlerbereinigung_und_ueberschreibschutz() {
    use fokus_stapler::{
        atomar::{bereinigen, temp_pfad},
        ausgabe::schreiben_mit_json,
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/testdaten/atomar")
        .join(format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("bild.tiff");
    let json = path.with_extension("json");
    let image = Bild {
        breite: 1,
        hoehe: 1,
        rgb: vec![[0.1; 3]],
    };
    let options = Ausgabe::default();
    // Fehler nach Öffnen der TIFF-Datei muss beide temporären Dateien beseitigen.
    let bad_exif = Exif {
        fnumber: Some([1, 0]),
        ..Exif::default()
    };
    assert!(schreiben_mit_json(&path, &image, &bad_exif, &options, || ()).is_err());
    assert!(!path.exists() && !json.exists());
    assert!(!temp_pfad(&path).exists() && !temp_pfad(&json).exists());
    // Auch ein JSON-Serialisierungsfehler nach erfolgreichem TIFF-Schreiben räumt auf.
    assert!(
        schreiben_mit_json(&path, &image, &Exif::default(), &options, || {
            std::collections::BTreeMap::from([((1_u8, 2_u8), 3_u8)])
        })
        .is_err()
    );
    assert!(!path.exists() && !json.exists());
    assert!(!temp_pfad(&path).exists() && !temp_pfad(&json).exists());
    // Neustart räumt ausschließlich die benannten Ausgaben auf.
    for p in [&path, &json] {
        std::fs::write(temp_pfad(p), b"abgebrochen").unwrap();
        bereinigen(p).unwrap();
    }
    // Erzwungene TIFF-Kollision zwischen Vorbereitung und Veröffentlichung:
    // veröffentlichtes JSON zurücknehmen, fremdes TIFF erhalten.
    assert!(
        schreiben_mit_json(&path, &image, &Exif::default(), &options, || {
            assert!(!path.exists() && !json.exists());
            assert!(temp_pfad(&path).exists() && temp_pfad(&json).exists());
            std::fs::write(&path, b"anderer Lauf").unwrap();
        })
        .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"anderer Lauf");
    assert!(!json.exists());
    std::fs::remove_file(&path).unwrap();
    // JSON-Kollision erhält fremde Datei und publiziert kein TIFF.
    std::fs::write(&json, b"vorhanden").unwrap();
    assert!(schreiben_mit_json(&path, &image, &Exif::default(), &options, || ()).is_err());
    assert!(!path.exists());
    assert_eq!(std::fs::read(&json).unwrap(), b"vorhanden");
    std::fs::remove_file(&json).unwrap();
    schreiben_mit_json(
        &path,
        &image,
        &Exif::default(),
        &options,
        || serde_json::json!({"fertig": true}),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&json).unwrap()).unwrap()
            ["fertig"],
        true
    );
    let saved = std::fs::read(&path).unwrap();
    assert!(schreiben_mit_json(&path, &image, &Exif::default(), &options, || ()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    assert!(!temp_pfad(&path).exists() && !temp_pfad(&json).exists());
}

#[test]
fn rec709_graukeil_alle_16bit_codes_ohne_knie() {
    let o = option(Tonwert::WieEingabe);
    let mut max = 0;
    for code in 0..=65535_u16 {
        let linear = fokus_stapler::farbe::rec709_dekodieren(code as f32 / 65535.0);
        max = max.max(tonwert([linear; 3], &o)[0].abs_diff(code));
    }
    println!("Graukeil 65536 Codes: maximale Abweichung {max}/65535");
    assert!(max <= 1);
    assert_eq!(tonwert([1.0; 3], &o), [65535; 3]);
    assert_eq!(tonwert([2.0; 3], &o), [65535; 3]);
    assert_eq!(tonwert([-1.0; 3], &o), [0; 3]);
    // Negativkontrolle: Der alte sRGB-Ausgabepfad hellt denselben Schatten auf.
    let shadow = fokus_stapler::farbe::rec709_dekodieren(0.03);
    assert!(tonwert([shadow; 3], &option(Tonwert::Srgb16))[0] > 2 * tonwert([shadow; 3], &o)[0]);
}
