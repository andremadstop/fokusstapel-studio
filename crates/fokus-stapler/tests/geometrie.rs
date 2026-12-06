#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
use fokus_stapler::{
    geometrie::{ecc, rahmen, registrieren, warp, Aehnlichkeit, Grenzen, Rahmen},
    profil::Profil,
    punktraster, Bild,
};
use std::path::PathBuf;
fn bild(w: usize, h: usize, f: impl Fn(f64, f64) -> f64) -> Bild {
    Bild {
        breite: w,
        hoehe: h,
        rgb: (0..w * h)
            .map(|i| {
                [f(
                    i as f64 % w as f64 - (w - 1) as f64 / 2.0,
                    (i / w) as f64 - (h - 1) as f64 / 2.0,
                ) as f32; 3]
            })
            .collect(),
    }
}
fn muster(x: f64, y: f64) -> f64 {
    0.4 + 0.12 * (x * 0.15 + (y * 0.07).sin()).sin()
        + 0.10 * (y * 0.12).cos()
        + 0.15 * (-((x - 34.0).powi(2) + (y + 23.0).powi(2)) / 500.0).exp()
        + 0.07 * (x * 0.041 + y * 0.093).sin()
}
fn raster(s: f64, tx: f64, ty: f64, k1: f64, k2: f64, stoerung: f64) -> Bild {
    let (w, h) = (480, 360);
    let mut points = Vec::new();
    for j in -4..=4 {
        for i in -6..=6 {
            let x = (i as f64 * 32.0 + 0.37) * s + tx;
            let y = (j as f64 * 32.0 - 0.21) * s + ty;
            let r = (x * x + y * y) / (w * w) as f64;
            let f = 1.0 + k1 * r + k2 * r * r;
            points.push([
                x * f + stoerung * (j as f64 * 1.9 + i as f64 * 0.7).sin(),
                y * f,
            ]);
        }
    }
    bild(w, h, |x, y| {
        let mut v = 0.9;
        for p in &points {
            if (x - p[0]).abs() < 10.0 && (y - p[1]).abs() < 10.0 {
                // Analytisches Motiv; weder Detektor noch Warp erzeugen die Wahrheit.
                let mut d = 0.0;
                for dx in [-0.375, -0.125, 0.125, 0.375] {
                    for dy in [-0.375, -0.125, 0.125, 0.375] {
                        d += (-((x + dx - p[0]).powi(2) + (y + dy - p[1]).powi(2)) / 7.0).exp()
                            / 16.0;
                    }
                }
                v -= 0.8 * d;
            }
        }
        v
    })
}
/// Profile der Version 1 ohne Geometrie (nur Kernfelder und Zusatzwerte) bleiben lesbar,
/// liefern keine Transformation und behalten unbekannte Felder beim Schreiben.
#[test]
fn kernfeldprofil_bleibt_lesbar_und_erhaelt_felder() {
    let eintrag = |inkrement: u8, atmen: f64| {
        serde_json::json!({
            "version": 1,
            "kamera": "synthetisch",
            "objektiv": "synthetisch",
            "bilder_je_grobschritt": null,
            "quelle": "synthetische Messreihe",
            "inkrement": inkrement,
            "abstand_mm": null,
            "vergroesserung": null,
            "tiefe_bildzeilen_je_inkrement": 900.0,
            "tiefe_mm_je_inkrement": null,
            "atmen_prozent": atmen,
            "empfohlene_iso": null,
            "licht": null,
            "grenzen": ["Synthetisches Profil ohne Geometrie."]
        })
    };
    let liste = serde_json::json!([eintrag(10, 9.6), eintrag(5, 5.9), eintrag(10, 2.0)]);
    let path = std::env::temp_dir().join(format!("kernfeldprofil-{}.json", std::process::id()));
    std::fs::write(&path, serde_json::to_vec_pretty(&liste).unwrap()).unwrap();
    let p = Profil::lesen(&path);
    std::fs::remove_file(&path).unwrap();
    let p = p.unwrap();
    assert_eq!(p.len(), 3);
    for p in p {
        assert_eq!(p.version, 1);
        assert!(p.transformation(0).is_err());
        assert!(p.zusatz.contains_key("atmen_prozent"));
        let again: Profil = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(p.zusatz, again.zusatz);
    }
}
#[test]
fn raster_schaetzung_gegen_synthetische_wahrheit() {
    let truth = [
        (1.0, 0.0, 0.0, 0.08, -0.04),
        (0.994, 0.7, -0.4, 0.09, -0.03),
        (0.988, 1.4, -0.8, 0.10, -0.02),
        (0.982, 2.1, -1.2, 0.11, -0.01),
    ];
    let images: Vec<_> = truth
        .iter()
        .map(|&(s, x, y, k, l)| raster(s, x, y, k, l, 0.0))
        .collect();
    let r = punktraster::auswerten(&images, 28, 10).unwrap();
    for (i, &(s, x, y, k, l)) in truth.iter().enumerate() {
        let es = (r.profil.massstab_je_schritt[i] - s).abs();
        let t = r.profil.verschiebung_je_schritt[i];
        let et = (t[0] - x).hypot(t[1] - y);
        let v = &r.profil.verzeichnung_je_schritt[i];
        println!("Bild {i}: Maßstabsfehler {es:.8}, Versatzfehler {et:.6} px, k1 {:.6} (Soll {k}), k2 {:.6} (Soll {l}), Prüfpunkte-RMS {:.6} px",v.k1,v.k2,r.befund.residuum_px[i]);
        assert!(es < 0.0002);
        assert!(et < 0.05);
        assert!((v.k1 - k).abs() < 0.005);
        assert!((v.k2 - l).abs() < 0.04);
    }
    assert!(!r.befund.kritisch);
    assert!(r.befund.maximum_residuum_px < 0.05);
    r.profil.pruefen().unwrap();
}
#[test]
fn raster_kill_kriterium_erkennt_nicht_radiale_bewegung() {
    let r = punktraster::auswerten(
        &[
            raster(1.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            raster(1.0, 0.0, 0.0, 0.0, 0.0, 6.0),
        ],
        0,
        10,
    )
    .unwrap();
    println!(
        "Negativkontrolle: {} px, {} %",
        r.befund.maximum_residuum_px, r.befund.maximum_massstab_residuum_prozent
    );
    assert!(r.befund.kritisch);
    assert!(r.befund.maximum_residuum_px > 3.0);
}
#[test]
fn ecc_findet_aehnlichkeit_trotz_helligkeitswechsel() {
    let t = Aehnlichkeit {
        a: 0.997,
        b: 0.0008,
        tx: 1.3,
        ty: -0.7,
    };
    let inv = t.invers();
    let a = bild(512, 384, muster);
    let b = bild(512, 384, |x, y| {
        let p = inv.punkt([x, y]);
        muster(p[0], p[1]) * 0.76 + 0.12
    });
    let (m, c) = ecc(&a, &b, Aehnlichkeit::default()).unwrap();
    println!(
        "ECC: a {:.8}, b {:.8}, tx {:.6}, ty {:.6}, Korrelation {:.9}",
        m.a, m.b, m.tx, m.ty, c
    );
    assert!((m.a - t.a).abs() < 0.0001);
    assert!((m.b - t.b).abs() < 0.0001);
    assert!((m.tx - t.tx).abs() < 0.03);
    assert!((m.ty - t.ty).abs() < 0.03);
    assert!(c > 0.999);
}
#[test]
fn wanderung_wird_nicht_angewendet_und_kette_bleibt_begrenzt() {
    let a = bild(256, 192, muster);
    let b = bild(256, 192, |x, y| muster(x - 2.0, y));
    let c = a.clone();
    let r = registrieren(&[a, b, c], None, Grenzen::default()).unwrap();
    assert!(r.kritisch);
    assert!(!r.wanderung[0].angewendet);
    assert_eq!(r.transformationen[1].tx, 0.0);
    assert!(r.wanderung[1].angewendet);
    assert!(r.transformationen[2].tx.abs() < 0.01);
    let blank = bild(32, 32, |_, _| 0.5);
    assert!(ecc(&blank, &blank, Aehnlichkeit::default()).is_err());
}
#[test]
fn lanczos_golden_identitaet_und_halbpixel_rampe() {
    let b = bild(32, 24, |x, y| x / 64.0 + y / 48.0);
    let r = Rahmen {
        breite: 20,
        hoehe: 12,
        ursprung: [-10.0, -6.0],
        massstab: 1.0,
    };
    let w = warp(&b, Aehnlichkeit::default(), r).unwrap();
    // Halbzahlige Sensor-Mitte: analytisch bekannte lineare Rampe an Subpixelpositionen.
    let golden = [-0.28125_f32, 0.015625, -0.052083332, 0.24479167];
    for (i, expected) in [0, 19, 220, 239].into_iter().zip(golden) {
        assert!(
            (w.rgb[i][0] - expected).abs() < 1e-6,
            "{i}: {} != {expected}",
            w.rgb[i][0]
        );
    }
    let id = warp(
        &b,
        Aehnlichkeit::default(),
        Rahmen {
            breite: 20,
            hoehe: 12,
            ursprung: [-9.5, -5.5],
            massstab: 1.0,
        },
    )
    .unwrap();
    for y in 0..12 {
        for x in 0..20 {
            assert_eq!(id.rgb[y * 20 + x], b.rgb[(y + 6) * 32 + x + 6]);
        }
    }
    // Hochskalieren ist seit der Ausgabe in voller Auflösung erlaubt (Rahmen folgt dem
    // größten Quellmaßstab); ungültige Maßstäbe bleiben Fehler.
    assert!(warp(&b, Aehnlichkeit::default(), Rahmen { massstab: 1.1, ..r }).is_ok());
    for massstab in [0.0, -1.0, f64::NAN] {
        assert!(warp(&b, Aehnlichkeit::default(), Rahmen { massstab, ..r }).is_err());
    }
}
#[test]
fn gemeinsamer_rahmen_folgt_der_feinsten_abtastung() {
    let t = [
        Aehnlichkeit::default(),
        Aehnlichkeit {
            a: 0.9,
            b: 0.0005,
            tx: 2.0,
            ty: -1.0,
        },
    ];
    let r = rahmen([160, 120], &t).unwrap();
    // Maßstab der am stärksten vergrößerten Quelle (hier die Referenz); die zweite wird
    // hochskaliert. Beschnitt nur um Filterreserve und Verschiebung.
    assert_eq!(r.massstab, 1.0);
    assert!(r.breite < 160 && r.breite >= 150, "{r:?}");
    let b = bild(160, 120, muster);
    for tt in t {
        assert!(tt.massstab() / r.massstab <= 1.0);
        let out = warp(&b, tt, r).unwrap();
        assert_eq!(out.rgb.len(), r.breite * r.hoehe);
    }
}

fn testordner(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/testdaten/geometrie")
        // Sandbox-Prozess-IDs können bereits im nächsten Lauf wiederkehren.
        .join(format!(
            "{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    std::fs::create_dir_all(root.parent().unwrap()).unwrap();
    std::fs::create_dir(&root).unwrap();
    root
}
fn tiff(path: &std::path::Path, b: &Bild) {
    let p: Vec<u16> = b
        .rgb
        .iter()
        .map(|p| (p[0] * 65535.0).round() as u16)
        .collect();
    image::ImageBuffer::<image::Luma<u16>, _>::from_raw(b.breite as u32, b.hoehe as u32, p)
        .unwrap()
        .save(path)
        .unwrap();
}
#[test]
fn cli_schreibt_profil_befund_exitcodes_und_erhaelt_quellen() {
    let root = testordner("cli");
    let src = root.join("reihe");
    std::fs::create_dir_all(&src).unwrap();
    let a = src.join("001.tiff");
    let b = src.join("002.tiff");
    tiff(&a, &raster(1.0, 0.0, 0.0, 0.08, -0.04, 0.0));
    tiff(&b, &raster(0.994, 0.7, -0.4, 0.09, -0.03, 0.0));
    let before = [std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()];
    let out = root.join("profil.json");
    let call = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
            .arg("profil-punktraster")
            .arg(&src)
            .arg("--aus")
            .arg(&out)
            .args(["--start", "28", "--inkrement", "10"])
            .output()
            .unwrap()
    };
    let result = call();
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let p = Profil::lesen(&out).unwrap();
    assert_eq!(p[0].version, 2);
    assert_eq!(p[0].massstab_je_schritt.len(), 2);
    let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(json["kritisch"], false);
    let saved = std::fs::read(&out).unwrap();
    assert_eq!(call().status.code(), Some(3));
    assert_eq!(saved, std::fs::read(&out).unwrap());
    assert_eq!(
        before,
        [std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()]
    );
    let diag = std::process::Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
        .arg("ausrichten")
        .arg(&src)
        .arg("--aus")
        .arg(root.join("ecc.json"))
        .arg("--profil")
        .arg(&out)
        .args(["--start", "28", "--inkrement", "10"])
        .output()
        .unwrap();
    assert!(
        matches!(diag.status.code(), Some(0 | 2)),
        "{}",
        String::from_utf8_lossy(&diag.stderr)
    );
    let diag: serde_json::Value = serde_json::from_slice(&diag.stdout).unwrap();
    assert_eq!(diag["transformationen"].as_array().unwrap().len(), 2);
    println!("CLI: Profil gelesen, Quellen bytegleich, Überschreiben Exit 3, ECC-Befund gültig");
    let badsrc = root.join("kritisch");
    std::fs::create_dir_all(&badsrc).unwrap();
    tiff(
        &badsrc.join("1.tiff"),
        &raster(1.0, 0.0, 0.0, 0.0, 0.0, 0.0),
    );
    tiff(
        &badsrc.join("2.tiff"),
        &raster(1.0, 0.0, 0.0, 0.0, 0.0, 6.0),
    );
    let bad = std::process::Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
        .arg("profil-punktraster")
        .arg(badsrc)
        .arg("--aus")
        .arg(root.join("kritisches-profil.json"))
        .args(["--start", "0", "--inkrement", "10"])
        .output()
        .unwrap();
    assert_eq!(
        bad.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&bad.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert_eq!(v["kritisch"], true);
    println!(
        "CLI-Negativkontrolle: Exit 2, kritisch=true, RMS {} px",
        v["maximum_residuum_px"]
    );
}
#[test]
fn profil_startwert_trennt_atmen_von_wanderung() {
    let mut p:Profil=serde_json::from_value(serde_json::json!({"version":2,"massstab_je_schritt":[1.0,0.99,0.98,0.97],"verschiebung_je_schritt":[[0.0,0.0],[0.8,-0.3],[1.6,-0.6],[2.4,-0.9]],"verzeichnung_je_schritt":[{"k1":0.0,"k2":0.0,"bildmitte":[127.5,95.5]},{"k1":0.0,"k2":0.0,"bildmitte":[127.5,95.5]},{"k1":0.0,"k2":0.0,"bildmitte":[127.5,95.5]},{"k1":0.0,"k2":0.0,"bildmitte":[127.5,95.5]}],"bildmasse":[256,192],"startschritt":28,"inkrement":10})).unwrap();
    let bilder: Vec<_> = (0..4)
        .map(|i| {
            let t = p.transformation(i).unwrap().invers();
            bild(256, 192, |x, y| {
                let q = t.punkt([x, y]);
                muster(q[0], q[1])
            })
        })
        .collect();
    let frame = fokus_stapler::geometrie::projekt_rahmen(&p, Grenzen::default()).unwrap();
    let same = fokus_stapler::geometrie::projekt_rahmen(&p, Grenzen::default()).unwrap();
    assert_eq!(
        serde_json::to_value(frame).unwrap(),
        serde_json::to_value(same).unwrap()
    );
    for (i, b) in bilder.iter().enumerate() {
        warp(b, p.transformation(i).unwrap(), frame).unwrap();
    }
    let r = registrieren(&bilder, Some(&p), Grenzen::default()).unwrap();
    assert!(!r.kritisch);
    assert!(r.wanderung.iter().all(|r| r.angewendet));
    assert!((r.transformationen[3].a - 0.97).abs() < 0.0001);
    assert!(r.maximum_verschiebung_px < 0.02);
    let mut bad = bilder.clone();
    bad[3] = bild(256, 192, |x, y| {
        let q = p.transformation(3).unwrap().invers().punkt([x - 4.0, y]);
        muster(q[0], q[1])
    });
    let r = registrieren(&bad, Some(&p), Grenzen::default()).unwrap();
    assert!(r.kritisch);
    assert!(!r.wanderung[2].angewendet);
    assert!((r.transformationen[3].tx - 2.4).abs() < 1e-12);
    assert!(r.maximum_verschiebung_px > 3.0);
    p.version = 99;
    assert!(p.pruefen().is_err());
    p.version = 2;
    p.massstab_je_schritt[0] = f64::NAN;
    assert!(p.pruefen().is_err());
}

#[test]
fn raster_leicht_geneigt_und_fehlende_punkte() {
    let make = |s: f64, tx: f64| {
        let mut points = Vec::new();
        for j in -4..=4 {
            for i in -6..=6 {
                let (u, v) = (i as f64 * 32.0 + 0.37, j as f64 * 32.0 - 0.21);
                let den = 1.0 + 0.0001 * u - 0.00006 * v;
                let x = s * (u + 0.025 * v) / den + tx;
                let y = s * (-0.015 * u + v) / den;
                let r = (x * x + y * y) / (480.0 * 480.0);
                let f = 1.0 + 0.07 * r - 0.03 * r * r;
                points.push([x * f, y * f]);
            }
        }
        bild(480, 360, |x, y| {
            0.9 - points
                .iter()
                .map(|p| 0.8 * (-((x - p[0]).powi(2) + (y - p[1]).powi(2)) / 7.0).exp())
                .sum::<f64>()
        })
    };
    let a = make(1.0, 0.0);
    let mut b = make(0.995, 0.6);
    for y in 145..165 {
        for x in 198..220 {
            b.rgb[y * 480 + x] = [0.9; 3];
        }
    }
    let result = punktraster::auswerten(&[a, b], 28, 10).unwrap();
    println!(
        "Geneigtes Raster: Maßstab {}, k1 {}, k2 {}, RMS {} px",
        result.profil.massstab_je_schritt[1],
        result.profil.verzeichnung_je_schritt[1].k1,
        result.profil.verzeichnung_je_schritt[1].k2,
        result.befund.maximum_residuum_px
    );
    assert!((result.profil.massstab_je_schritt[1] - 0.995).abs() < 0.0003);
    assert!(result.befund.maximum_residuum_px < 0.1);
    assert!(!result.befund.kritisch);
}
#[test]
fn lange_reihen_streamen_22_und_40_bilder() {
    for n in [22, 40] {
        let input = (0..n).map(|i| {
            Ok(raster(
                1.0 - i as f64 * 0.001,
                0.01 * i as f64,
                -0.01 * i as f64,
                0.0,
                0.0,
                0.0,
            ))
        });
        let result = punktraster::auswerten_iter(input, 28, 5).unwrap();
        assert_eq!(result.profil.massstab_je_schritt.len(), n);
        assert!(!result.befund.kritisch);
        assert!(
            (result.profil.massstab_je_schritt[n - 1] - (1.0 - (n - 1) as f64 * 0.001)).abs()
                < 0.0003
        );
        println!(
            "Streaming {n} Bilder: maximales Prüfpunkt-RMS {} px",
            result.befund.maximum_residuum_px
        );
    }
}

#[test]
fn cli_kill_grenze_in_nativen_pixeln_trotz_zulaessiger_ecc_reserve() {
    let root = testordner("kill-native");
    let src = root.join("reihe");
    std::fs::create_dir_all(&src).unwrap();
    tiff(&src.join("1.tiff"), &bild(1600, 96, muster));
    tiff(
        &src.join("2.tiff"),
        &bild(1600, 96, |x, y| muster(x - 3.1, y)),
    );
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_fokus-stapler"))
        .arg("ausrichten")
        .arg(&src)
        .arg("--aus")
        .arg(root.join("befund.json"))
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(v["wanderung"][0]["angewendet"], true);
    assert_eq!(v["profil_kill_kriterium"], true);
    assert_eq!(v["kritisch"], true);
    let shift = v["maximum_verschiebung_px"].as_f64().unwrap();
    assert!(shift > 3.0 && shift < 3.2);
    println!("Native Kill-Grenze: {shift} px, innerhalb 0,2 % Breite, trotzdem Exit 2");
}
/// Echte Vorlage (29.10.): Mittelkreuz über den Rasterpunkten, große Markierpunkte,
/// Staub. Diese Komponenten sind keine Rasterpunkte und dürfen weder Ursprung noch
/// Nachbarachse bilden.
fn raster_mit_kreuz(s: f64, tx: f64) -> Bild {
    let basis = raster(s, tx, 0.0, 0.0, 0.0, 0.0);
    let (w, h) = (basis.breite, basis.hoehe);
    let mut b = basis;
    for (i, px) in b.rgb.iter_mut().enumerate() {
        let x = i as f64 % w as f64 - (w - 1) as f64 / 2.0 - tx;
        let y = (i / w) as f64 - (h - 1) as f64 / 2.0;
        let kreuz = (x.abs() < 84.0 * s && y.abs() < 1.5) || (y.abs() < 84.0 * s && x.abs() < 1.5);
        let marke = (x - 160.0 * s).hypot(y - 0.0) < 7.0;
        let staub = (x + 100.0).hypot(y - 50.0) < 1.6;
        if kreuz || marke || staub {
            *px = [0.1; 3];
        }
    }
    b
}
#[test]
fn raster_mit_mittelkreuz_markierpunkt_und_staub() {
    let images = [raster_mit_kreuz(1.0, 0.0), raster_mit_kreuz(0.99, 1.0)];
    let r = punktraster::auswerten(&images, 0, 10).unwrap();
    assert!((r.profil.massstab_je_schritt[1] - 0.99).abs() < 0.001);
    assert!(!r.befund.kritisch);
}
/// Dichtes Punktraster wie bei einem Makroobjektiv: rund 48 Punktspalten im Bild, dazu Perspektive. Ein einziger
/// Rastervektor fürs ganze Bild liegt am Rand über eine halbe Zelle daneben.
fn dichtes_perspektivisches_raster(s: f64, tx: f64) -> Bild {
    let (w, h) = (900usize, 640usize);
    let mut feld = vec![0.9f64; w * h];
    for j in -16..=16 {
        for i in -24..=24 {
            let (u, v) = (i as f64 * 17.0 + 0.31, j as f64 * 17.0 - 0.17);
            // Blatt oben weiter weg: Abstand oben kleiner als unten (~±12 %).
            let den = 1.0 - 0.0004 * v + 0.00005 * u;
            let x = s * (u + 0.01 * v) / den + tx + (w - 1) as f64 / 2.0;
            let y = s * v / den + (h - 1) as f64 / 2.0;
            let (x0, y0) = (x as isize - 6, y as isize - 6);
            for yy in y0.max(0)..(y0 + 13).min(h as isize) {
                for xx in x0.max(0)..(x0 + 13).min(w as isize) {
                    let d2 = (xx as f64 - x).powi(2) + (yy as f64 - y).powi(2);
                    feld[yy as usize * w + xx as usize] -= 0.8 * (-d2 / 5.0).exp();
                }
            }
        }
    }
    Bild {
        breite: w,
        hoehe: h,
        rgb: feld.into_iter().map(|v| [v as f32; 3]).collect(),
    }
}
#[test]
fn dichtes_raster_mit_perspektive_wird_vollstaendig_zugeordnet() {
    // Große Fokusschritte: 3 % und gut 6 % Maßstabsänderung auf einmal.
    let images = [
        dichtes_perspektivisches_raster(1.0, 0.0),
        dichtes_perspektivisches_raster(0.99, 0.8),
        dichtes_perspektivisches_raster(0.96, 2.0),
        dichtes_perspektivisches_raster(0.90, 3.0),
    ];
    let r = punktraster::auswerten(&images, 0, 10).unwrap();
    println!(
        "Dichtes Raster: Maßstab {}, zugeordnet {:?} von {:?}, Rest {} px",
        r.profil.massstab_je_schritt[1],
        r.befund.zugeordnet_je_bild,
        r.befund.punkte_je_bild,
        r.befund.maximum_residuum_px
    );
    assert!((r.profil.massstab_je_schritt[1] - 0.99).abs() < 0.001);
    assert!((r.profil.massstab_je_schritt[2] - 0.96).abs() < 0.001);
    assert!((r.profil.massstab_je_schritt[3] - 0.90).abs() < 0.001);
    assert!(r.befund.zugeordnet_je_bild.iter().all(|&n| n > 1500));
    assert!(!r.befund.kritisch);
}
/// Winziger Rahmenmaßstab (f ≈ 10³⁰⁰): Der Stützbereich wird an der Bildkante gekappt,
/// der Gewichtspuffer bleibt klein, das Ergebnis ist der Mittelwert der Fläche.
/// Ohne Kappung liefe die Puffergröße über (`usize::MAX + 2`).
#[test]
fn winziger_massstab_kappt_den_stuetzbereich() {
    let b = bild(32, 24, |_, _| 0.5);
    let r = Rahmen {
        breite: 1,
        hoehe: 1,
        ursprung: [0.0, 0.0],
        massstab: 1e-300,
    };
    let w = warp(&b, Aehnlichkeit::default(), r).unwrap();
    assert!((w.rgb[0][0] - 0.5).abs() < 1e-4, "{}", w.rgb[0][0]);
}
