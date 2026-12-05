#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};
fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
        .args(args)
        .output()
        .unwrap()
}
fn root() -> PathBuf {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/testdaten/cli")
        .join(format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    std::fs::create_dir_all(&p).unwrap();
    p
}
#[test]
fn cli_prueft_ungultige_optionen_vor_dateiausgabe() {
    let help = cli(&["--help"]);
    assert!(help.status.success());
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(help.contains("--verfahren pyramide|gewichtet|tiefenkarte"));
    assert!(help.contains("experimentelle Diagnosen"));
    for args in [
        vec!["entwickeln"],
        vec!["befund"],
        vec!["entwickeln", "--tonwert", "foo"],
        vec!["entwickeln", "--belichtung", "NaN", "--aus", "unbenutzt"],
    ] {
        assert_eq!(cli(&args).status.code(), Some(3));
    }
}
#[test]
fn cli_erkennt_namenskollisionen_und_vorhandene_zielbilder() {
    let root = root();
    for folder in ["a", "b"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("test.CR3"), b"synthetisch").unwrap();
    }
    let out = root.join("aus");
    let result = cli(&[
        "entwickeln",
        root.join("a/test.CR3").to_str().unwrap(),
        root.join("b/test.CR3").to_str().unwrap(),
        "--aus",
        out.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(3));
    assert!(!out.exists());
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("test.tiff"), b"erhalten").unwrap();
    assert_eq!(
        cli(&[
            "entwickeln",
            root.join("a/test.CR3").to_str().unwrap(),
            "--aus",
            out.to_str().unwrap()
        ])
        .status
        .code(),
        Some(3)
    );
    assert_eq!(std::fs::read(out.join("test.tiff")).unwrap(), b"erhalten");
}

#[test]
fn cli_bereinigt_abgebrochene_ausgaben_vor_dem_dekodieren() {
    let root = root();
    let source = root.join("bild.CR3");
    let out = root.join("aus");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(&source, b"ungueltig").unwrap();
    for name in ["bild.tiff.tmp", "bild.json.tmp", "fremd.tmp"] {
        std::fs::write(out.join(name), b"abgebrochen").unwrap();
    }
    let result = Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
        .arg("entwickeln")
        .arg(source)
        .arg("--aus")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&result.stderr).contains("temporäre Ausgabe entfernt"));
    assert!(!out.join("bild.tiff.tmp").exists());
    assert!(!out.join("bild.json.tmp").exists());
    assert!(out.join("fremd.tmp").exists());
    assert!(!out.join("bild.tiff").exists());
}

#[test]
fn cli_stapelt_einzelbild_und_meldet_speicherfehler() {
    let root = root();
    let source = root.join("quelle.tiff");
    let b = fokus_stapler::Bild {
        breite: 64,
        hoehe: 64,
        rgb: vec![[0.2, 0.3, 0.4]; 64 * 64],
    };
    fokus_stapler::schreiben(
        &source,
        &b,
        &fokus_stapler::Exif::default(),
        &fokus_stapler::Ausgabe::default(),
    )
    .unwrap();
    let list = root.join("liste.txt");
    std::fs::write(&list, "quelle.tiff\n").unwrap();
    let out = root.join("aus");
    let result = cli(&[
        "stapeln",
        list.to_str().unwrap(),
        "--ziel",
        out.to_str().unwrap(),
        "--verfahren",
        "pyramide",
        "--belichtung",
        "0",
        "--tonwert",
        "linear16",
        "--speicher-mb",
        "256",
        "--threads",
        "2",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(out.join("fertig").exists());
    let low = root.join("klein");
    assert_eq!(
        cli(&[
            "stapeln",
            list.to_str().unwrap(),
            "--ziel",
            low.to_str().unwrap(),
            "--speicher-mb",
            "1"
        ])
        .status
        .code(),
        Some(5)
    );
    assert!(!low.join("fertig").exists());
    assert_eq!(
        cli(&[
            "stapeln",
            list.to_str().unwrap(),
            "--ziel",
            root.join("ungueltig").to_str().unwrap(),
            "--verfahren",
            "unbekannt"
        ])
        .status
        .code(),
        Some(3)
    );
    for method in [
        "tiefe",
        "pyramide,tiefe",
        "kombination",
        "pyramide,kombination",
        "tiefe,kombination",
        "pyramide,tiefe,kombination",
    ] {
        let dest = root.join(method.replace(',', "-"));
        let result = cli(&[
            "stapeln",
            list.to_str().unwrap(),
            "--ziel",
            dest.to_str().unwrap(),
            "--verfahren",
            method,
            "--threads",
            "2",
        ]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("Tiefendiagnose ist experimentell")
        );
        let side: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dest.join("stapel.json")).unwrap()).unwrap();
        assert_eq!(side["verfahren"]["name"], "pyramide");
        assert!(side["verfahren"]["tiefe_status"]
            .as_str()
            .unwrap()
            .contains("experimentell"));
        assert!(dest.join("tiefe16.tiff").is_file());
        assert!(dest.join("tiefe.json").is_file());
        assert_eq!(
            dest.join("stapel-tiefe.tiff").is_file(),
            matches!(
                method,
                "pyramide,tiefe" | "tiefe,kombination" | "pyramide,tiefe,kombination"
            )
        );
        assert_eq!(
            dest.join("stapel-kombination.tiff").is_file(),
            method.contains("kombination")
        );
        assert_eq!(
            dest.join("maske-kombination.png").is_file(),
            method.contains("kombination")
        );
        if method.contains("kombination") {
            assert!(String::from_utf8_lossy(&result.stderr)
                .contains("nur ein diagnostischer Vergleich"));
            assert!(side["verfahren"]["kombination_status"]
                .as_str()
                .unwrap()
                .contains("diagnose"));
        }
    }
}

#[test]
fn rec709_standard_erhaelt_graukeil_und_farbwerte() {
    use tiff::encoder::{colortype::RGB16, TiffEncoder};
    let root = root();
    // Unabhängig vom Ausgabecode erzeugt: Schatten, Motivtextur und volle Lichter.
    let (w, h) = (96_u32, 80_u32);
    let values: Vec<u16> = (0..w * h)
        .flat_map(|i| {
            let v = if i / w < 24 {
                (i % w * 81) as u16
            } else {
                ((i * 7919) % 65536) as u16
            };
            if i / w < 24 {
                [v, v / 2, v / 3] // Dunkler Grund mit verschiedenfarbigen Schatten.
            } else {
                [v, v / 2, 65535 - v]
            }
        })
        .collect();
    let source = root.join("synthetisch.tiff");
    TiffEncoder::new(std::fs::File::create(&source).unwrap())
        .unwrap()
        .write_image::<RGB16>(w, h, &values)
        .unwrap();
    for count in [1, 3] {
        let list = root.join(format!("reihe-{count}.txt"));
        std::fs::write(&list, "synthetisch.tiff\n".repeat(count)).unwrap();
        let out = root.join(format!("aus-{count}"));
        let result = cli(&[
            "stapeln",
            list.to_str().unwrap(),
            "--ziel",
            out.to_str().unwrap(),
            "--eingabe-rec709",
            "--threads",
            "2",
            "--speicher-mb",
            "256",
        ]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = image::open(out.join("stapel.tiff")).unwrap().into_rgb16();
        // Die Mehrbildregistrierung schneidet ihre bestehende 3-px-Filterreserve ab.
        let margin = if count == 1 { 0 } else { 3 };
        assert_eq!(actual.dimensions(), (w - 2 * margin, h - 2 * margin));
        let expected: Vec<u16> = (margin..h - margin)
            .flat_map(|y| {
                let start = ((y * w + margin) * 3) as usize;
                values[start..start + ((w - 2 * margin) * 3) as usize]
                    .iter()
                    .copied()
            })
            .collect();
        let max = expected
            .iter()
            .zip(actual.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        // k=2: je höchstens ein Code für f32-Kurvenrechnung und Pyramidenrekonstruktion.
        println!("Rec.709 Identität N={count}: max {max}/65535 (Grenze 2/65535)");
        assert!(max <= 2, "N={count}: maximale Abweichung {max}/65535");
        let side: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join("stapel.json")).unwrap()).unwrap();
        assert_eq!(side["optionen"]["ausgabe"]["belichtung_ev"], 0.0);
        assert_eq!(side["optionen"]["ausgabe"]["tonwert"], "wie-eingabe");
        assert_eq!(side["ausgabekurve"]["name"], "rec709");
        assert_eq!(side["ausgabekurve"]["weiches_knie"], false);
    }
}

#[test]
fn rec709_explizite_ausgabe_und_belichtung_sind_reihenfolgeunabhaengig() {
    let root = root();
    let source = root.join("synthetisch.tiff");
    image::ImageBuffer::<image::Rgb<u16>, _>::from_pixel(32, 32, image::Rgb([1000, 2000, 3000]))
        .save(&source)
        .unwrap();
    let list = root.join("reihe.txt");
    std::fs::write(&list, "synthetisch.tiff\n").unwrap();
    for (i, (mode, ev, before)) in [
        ("srgb16", "1", true),
        ("linear16", "0", false),
        ("wie-eingabe", "-1", true),
    ]
    .into_iter()
    .enumerate()
    {
        let out = root.join(format!("aus-{i}"));
        let mut args = vec![
            "stapeln",
            list.to_str().unwrap(),
            "--ziel",
            out.to_str().unwrap(),
            "--threads",
            "2",
        ];
        if !before {
            args.push("--eingabe-rec709");
        }
        args.extend(["--tonwert", mode, "--belichtung", ev]);
        if before {
            args.push("--eingabe-rec709");
        }
        let result = cli(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let side: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join("stapel.json")).unwrap()).unwrap();
        assert_eq!(side["optionen"]["ausgabe"]["tonwert"], mode);
        assert_eq!(
            side["optionen"]["ausgabe"]["belichtung_ev"],
            ev.parse::<f64>().unwrap()
        );
        let o = fokus_stapler::Ausgabe {
            tonwert: match mode {
                "srgb16" => fokus_stapler::Tonwert::Srgb16,
                "linear16" => fokus_stapler::Tonwert::Linear16,
                _ => fokus_stapler::Tonwert::WieEingabe,
            },
            belichtung_ev: ev.parse().unwrap(),
        };
        let expected = fokus_stapler::ausgabe::tonwert(
            [1000, 2000, 3000].map(|v| fokus_stapler::farbe::rec709_dekodieren(v as f32 / 65535.0)),
            &o,
        );
        assert_eq!(
            image::open(out.join("stapel.tiff"))
                .unwrap()
                .into_rgb16()
                .get_pixel(10, 10)
                .0,
            expected
        );
    }
    assert_eq!(
        cli(&[
            "stapeln",
            list.to_str().unwrap(),
            "--ziel",
            root.join("ungueltig").to_str().unwrap(),
            "--tonwert",
            "wie-eingabe"
        ])
        .status
        .code(),
        Some(3)
    );
    assert!(!root.join("ungueltig").exists());
    let raw = root.join("synthetisch.CR3");
    std::fs::write(&raw, b"synthetische Negativkontrolle").unwrap();
    assert_eq!(
        cli(&[
            "stapeln",
            raw.to_str().unwrap(),
            "--ziel",
            root.join("raw-aus").to_str().unwrap(),
            "--eingabe-rec709"
        ])
        .status
        .code(),
        Some(3)
    );
    assert!(!root.join("raw-aus").exists());
}
