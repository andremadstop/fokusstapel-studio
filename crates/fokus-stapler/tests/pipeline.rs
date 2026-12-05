#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
use fokus_stapler::{
    schreiben, stapeln, Ausgabe, Bild, Exif, Fortschritt, Optionen, Reihe, StaplerFehler, Stufe,
    Tonwert,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "stapler-pipeline-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn fixture(t: &Temp, n: usize) -> Reihe {
    let b = Bild {
        breite: 80,
        hoehe: 64,
        rgb: (0..80 * 64)
            .map(|i| {
                let v = 0.2 + 0.1 * ((i % 80) as f32 * 0.4).sin() * ((i / 80) as f32 * 0.5).cos();
                [v, v * 0.8, v * 0.7]
            })
            .collect(),
    };
    let exif = Exif {
        make: "synthetisch".into(),
        model: "Testkamera".into(),
        focal_length: Some([50, 1]),
        focal_length_35mm: Some(50),
        lens_model: Some("Testobjektiv".into()),
        ..Exif::default()
    };
    let mut bilder = Vec::new();
    for i in 0..n {
        let p = t.0.join(format!("quelle-{i:03}.tiff"));
        schreiben(
            &p,
            &b,
            &exif,
            &Ausgabe {
                tonwert: Tonwert::Linear16,
                belichtung_ev: 0.0,
            },
        )
        .unwrap();
        bilder.push(p);
    }
    Reihe {
        bilder,
        startschritt: None,
        inkrement: None,
        profil: None,
    }
}
fn options() -> Optionen {
    Optionen {
        speicher_mb: 256,
        threads: 2,
        eingabe_linear: true,
        ..Optionen::default()
    }
}
#[test]
fn abbruch_waehrend_fusion_ohne_fertig_cache_fortsetzen() {
    struct Stop(AtomicBool);
    impl Fortschritt for Stop {
        fn stufe(&self, s: Stufe, _: u64, _: u64) {
            if s == Stufe::FusionPyramide {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        fn abgebrochen(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }
    let t = Temp::new();
    let r = fixture(&t, 3);
    let ziel = t.0.join("ergebnis");
    let e = stapeln(&r, &options(), &mut Stop(AtomicBool::new(false)), &ziel);
    assert!(matches!(e, Err(StaplerFehler::Abgebrochen)));
    assert!(!ziel.join("fertig").exists());
    assert!(ziel.join(".arbeit/cache.json").exists());
    let cached = ziel.join(".arbeit/original-0000.f32");
    let m = cached.metadata().unwrap().modified().unwrap();
    struct CachePruefung {
        pfad: PathBuf,
        zeit: std::time::SystemTime,
        gesehen: AtomicBool,
    }
    impl Fortschritt for CachePruefung {
        fn stufe(&self, s: Stufe, e: u64, _: u64) {
            if s == Stufe::Entwickeln && e == 1 {
                assert_eq!(self.pfad.metadata().unwrap().modified().unwrap(), self.zeit);
                self.gesehen.store(true, Ordering::Relaxed);
            }
        }
        fn abgebrochen(&self) -> bool {
            false
        }
    }
    let mut kontrolle = CachePruefung {
        pfad: cached,
        zeit: m,
        gesehen: AtomicBool::new(false),
    };
    let e = stapeln(&r, &options(), &mut kontrolle, &ziel).unwrap();
    assert!(kontrolle.gesehen.load(Ordering::Relaxed));
    assert!(e.bild.exists());
    assert_eq!(e.befund.roh.len(), 3);
    assert!(e.laufzeit.gesamt_sekunden > 0.0);
    assert_eq!(e.geometrie.quelle_masse, [80, 64]);
    assert!(ziel.join("fertig").exists());
    assert!(!ziel.join(".arbeit").exists());
    let j: serde_json::Value = serde_json::from_slice(&std::fs::read(e.sidecar).unwrap()).unwrap();
    assert_eq!(j["quellen_sha256"].as_array().unwrap().len(), 3);
    assert_eq!(j["verfahren"]["name"], "pyramide");
    let mut d = tiff::decoder::Decoder::new(std::fs::File::open(e.bild).unwrap()).unwrap();
    assert_eq!(d.colortype().unwrap(), tiff::ColorType::RGB(16));
    assert_eq!(
        d.get_tag_ascii_string(tiff::tags::Tag::Model).unwrap(),
        "Testkamera"
    );
}
#[test]
fn einzelbild_exif_keine_doppelbelegung_und_fehlende_quelle() {
    let t = Temp::new();
    let r = fixture(&t, 1);
    let ziel = t.0.join("ergebnis");
    let e = stapeln(&r, &options(), &mut AtomicBool::new(false), &ziel).unwrap();
    assert_eq!((e.rahmen.breite, e.rahmen.hoehe), (80, 64));
    let bytes = std::fs::read(&e.bild).unwrap();
    assert!(stapeln(&r, &options(), &mut AtomicBool::new(false), &ziel).is_err());
    assert_eq!(std::fs::read(e.bild).unwrap(), bytes);
    let mut r = r;
    r.bilder.push(t.0.join("fehlt.tiff"));
    assert!(stapeln(
        &r,
        &options(),
        &mut AtomicBool::new(false),
        &t.0.join("fehlt")
    )
    .is_err());
}
/// Fortschritt mit Stufe und Abbrechen, auch während der Ausrichtung.
#[test]
fn ausrichten_meldet_fortschritt_und_bricht_ab() {
    struct Stop(AtomicBool, AtomicBool);
    impl Fortschritt for Stop {
        fn stufe(&self, s: Stufe, e: u64, g: u64) {
            if s == Stufe::Ausrichten && e < g {
                self.0.store(true, Ordering::Relaxed);
            }
            if s == Stufe::Ausrichten && e == g {
                self.1.store(true, Ordering::Relaxed);
            }
        }
        fn abgebrochen(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }
    let t = Temp::new();
    let r = fixture(&t, 3);
    let ziel = t.0.join("ergebnis");
    let mut f = Stop(AtomicBool::new(false), AtomicBool::new(false));
    let e = stapeln(&r, &options(), &mut f, &ziel);
    assert!(matches!(e, Err(StaplerFehler::Abgebrochen)), "{e:?}");
    assert!(
        !f.1.load(Ordering::Relaxed),
        "Ausrichtung lief trotz Abbruch zu Ende"
    );
}

/// Ein Abbruch während des Hashens der Quellen wirkt sofort: Der Arbeitscache wird
/// gar nicht erst angelegt.
#[test]
fn abbruch_beim_hashen_legt_keinen_cache_an() {
    struct NachEingang(AtomicUsize);
    impl Fortschritt for NachEingang {
        fn stufe(&self, _: Stufe, _: u64, _: u64) {}
        fn abgebrochen(&self) -> bool {
            // Erste Abfrage beim Eingang, danach abgebrochen.
            self.0.fetch_add(1, Ordering::Relaxed) > 0
        }
    }
    let t = Temp::new();
    let r = fixture(&t, 3);
    let ziel = t.0.join("ergebnis");
    let e = stapeln(&r, &options(), &mut NachEingang(AtomicUsize::new(0)), &ziel);
    assert!(matches!(e, Err(StaplerFehler::Abgebrochen)), "{e:?}");
    assert!(!ziel.join(".arbeit/cache.json").exists());
}

#[test]
fn neuer_quellinhalt_darf_keinen_fremden_cache_nutzen() {
    struct Stop;
    impl Fortschritt for Stop {
        fn stufe(&self, _: Stufe, _: u64, _: u64) {}
        fn abgebrochen(&self) -> bool {
            false
        }
    }
    let t = Temp::new();
    let r = fixture(&t, 1);
    let ziel = t.0.join("ergebnis");
    let mut o = options();
    o.speicher_mb = 1;
    assert!(stapeln(&r, &o, &mut Stop, &ziel).is_err());
    // Quellenfingerprint ändern, ohne den Bildnamen zu ändern.
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&r.bilder[0])
        .unwrap()
        .write_all(b"anderer Inhalt")
        .unwrap();
    let e = stapeln(&r, &options(), &mut Stop, &ziel).unwrap_err();
    assert!(e.to_string().contains("anderen Quellen"));
}

#[test]
fn paralleler_warp_ist_threadunabhaengig_auch_beim_hochskalieren() {
    use fokus_stapler::geometrie::{rahmen, warp, warp_mit_pool, Aehnlichkeit};
    let b = Bild {
        breite: 137,
        hoehe: 149,
        rgb: (0..137 * 149)
            .map(|i| {
                let v = ((i * 7919) % 131) as f32 / 200.0;
                [v, v * 0.8, v * 0.7]
            })
            .collect(),
    };
    let t = Aehnlichkeit {
        a: 0.97,
        b: 0.0001,
        tx: 0.4,
        ty: -0.2,
    };
    let r = rahmen([137, 149], &[Aehnlichkeit::default(), t]).unwrap();
    // Rahmen in voller Auflösung der Referenz, die Quelle wird hochskaliert.
    assert_eq!(r.massstab, 1.0);
    assert!(r.massstab > t.massstab());
    let a = warp(&b, t, r).unwrap();
    let pool = |n| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
    };
    let p = warp_mit_pool(&b, t, r, &pool(1)).unwrap();
    let q = warp_mit_pool(&b, t, r, &pool(4)).unwrap();
    assert_eq!(p.rgb, q.rgb);
    let error = a
        .rgb
        .iter()
        .zip(p.rgb)
        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
        .fold(0.0, f32::max);
    assert!(error < 1.0 / 65535.0);
}

#[test]
fn profil_nur_bei_passendem_start_inkrement_und_identitaet() {
    use fokus_stapler::profil::{Profil, Verzeichnung};
    let t = Temp::new();
    let mut r = fixture(&t, 3);
    r.startschritt = Some(10);
    r.inkrement = Some(5);
    r.profil = Some(Profil {
        version: 2,
        massstab_je_schritt: vec![1.0; 3],
        verschiebung_je_schritt: vec![[0.0; 2]; 3],
        verzeichnung_je_schritt: vec![
            Verzeichnung {
                k1: 0.0,
                k2: 0.0,
                bildmitte: [39.5, 31.5]
            };
            3
        ],
        bildmasse: Some([80, 64]),
        startschritt: Some(10),
        inkrement: Some(5),
        zusatz: std::collections::BTreeMap::from([
            ("kamera".into(), "synthetisch Testkamera".into()),
            ("objektiv".into(), "Testobjektiv".into()),
        ]),
    });
    for (i, start, inc, erwartet) in [(0, 10, 5, true), (1, 11, 5, false), (2, 10, 4, false)] {
        r.startschritt = Some(start);
        r.inkrement = Some(inc);
        let e = stapeln(
            &r,
            &options(),
            &mut AtomicBool::new(false),
            &t.0.join(format!("aus-{i}")),
        )
        .unwrap();
        let j: serde_json::Value =
            serde_json::from_slice(&std::fs::read(e.sidecar).unwrap()).unwrap();
        assert_eq!(j["profil_verwendet"], erwartet);
        // Volle Auflösung: Maßstab der stärksten Vergrößerung (hier alle Schritte 1,0;
        // die Profilreserve vergrößert nur den Beschnitt).
        assert!((e.rahmen.massstab - 1.0).abs() < 1e-9, "{:?}", e.rahmen);
    }
    r.startschritt = Some(10);
    r.inkrement = Some(5);
    for (i, path) in r.bilder.iter_mut().enumerate() {
        let b = fokus_stapler::reihe::lesen(path).unwrap();
        let ziel = t.0.join(format!("ohne-identitaet-{i}.tiff"));
        schreiben(
            &ziel,
            &b,
            &Exif::default(),
            &Ausgabe {
                tonwert: Tonwert::Linear16,
                belichtung_ev: 0.0,
            },
        )
        .unwrap();
        *path = ziel;
    }
    let e = stapeln(
        &r,
        &options(),
        &mut AtomicBool::new(false),
        &t.0.join("explizit-ohne-exif"),
    )
    .unwrap();
    let j: serde_json::Value = serde_json::from_slice(&std::fs::read(e.sidecar).unwrap()).unwrap();
    assert_eq!(j["profil_verwendet"], true);
    assert_eq!(j["profil_identitaet_geprueft"], false);
    let erwarteter_rahmen = [e.rahmen.breite, e.rahmen.hoehe];
    r.bilder.truncate(1);
    let einzel = stapeln(
        &r,
        &options(),
        &mut AtomicBool::new(false),
        &t.0.join("profil-einzelbild"),
    )
    .unwrap();
    assert_eq!(
        [einzel.rahmen.breite, einzel.rahmen.hoehe],
        erwarteter_rahmen
    );
    let mut d = tiff::decoder::Decoder::new(std::fs::File::open(einzel.bild).unwrap()).unwrap();
    assert_eq!(
        d.dimensions().unwrap(),
        (erwarteter_rahmen[0] as u32, erwarteter_rahmen[1] as u32)
    );
}
/// EXIF-Drehung (wie in der Kameraanzeige): Eine Quelle mit Orientation 6
/// (64 × 48 gespeichert) ergibt ein aufrechtes Ergebnis mit 48 × 64 Pixeln und
/// Orientation 1, damit kein Betrachter doppelt dreht. Vorher galt das native Raster.
#[test]
fn exif_orientation_sechs_wird_gedreht_ausgegeben() {
    use tiff::{
        encoder::{colortype::RGB16, TiffEncoder},
        tags::Tag,
    };
    let t = Temp::new();
    let source = t.0.join("quelle.tiff");
    let mut f = std::fs::File::create(&source).unwrap();
    let mut enc = TiffEncoder::new(&mut f).unwrap();
    let mut img = enc.new_image::<RGB16>(64, 48).unwrap();
    img.encoder().write_tag(Tag::Orientation, 6_u16).unwrap();
    img.write_data(&vec![12345_u16; 64 * 48 * 3]).unwrap();
    drop(f);
    let r = Reihe {
        bilder: vec![source],
        startschritt: None,
        inkrement: None,
        profil: None,
    };
    let e = stapeln(
        &r,
        &options(),
        &mut AtomicBool::new(false),
        &t.0.join("aus"),
    )
    .unwrap();
    let mut decoder = tiff::decoder::Decoder::new(std::fs::File::open(e.bild).unwrap()).unwrap();
    assert_eq!(decoder.dimensions().unwrap(), (48, 64));
    assert_eq!(decoder.get_tag_u32(Tag::Orientation).unwrap(), 1);
}

#[test]
fn bekannte_stapelergebnisse_werden_nicht_als_quellen_mitgenommen() {
    let t = Temp::new();
    fixture(&t, 1);
    for name in ["stapel.tiff", "Tiefe16.TIFF"] {
        std::fs::write(t.0.join(name), b"kein Quellbild").unwrap();
        let e = Reihe::lesen(&t.0).unwrap_err();
        assert!(e.to_string().contains("Stapelergebnisse"));
        std::fs::remove_file(t.0.join(name)).unwrap();
    }
}

#[test]
fn pyramide_tiefe_ist_pyramide_bitgleich_und_schreibt_relative_tiefe() {
    use fokus_stapler::Verfahren;
    let t = Temp::new();
    let mut r = fixture(&t, 3);
    r.startschritt = Some(23);
    r.inkrement = Some(5);
    let p = t.0.join("nur-p");
    let pt = t.0.join("p-und-t");
    let mut flag = AtomicBool::new(false);
    stapeln(&r, &options(), &mut flag, &p).unwrap();
    let o = Optionen {
        verfahren: Verfahren::PyramideTiefe,
        ..options()
    };
    let result = stapeln(&r, &o, &mut flag, &pt).unwrap();
    assert_eq!(result.befund.tiefenbild_regulaer, Some(false));
    assert_eq!(
        std::fs::read(p.join("stapel.tiff")).unwrap(),
        std::fs::read(pt.join("stapel-pyramide.tiff")).unwrap()
    );
    assert_eq!(
        std::fs::read(pt.join("stapel.tiff")).unwrap(),
        std::fs::read(pt.join("stapel-pyramide.tiff")).unwrap()
    );
    assert!(!pt.join(".arbeit").exists());
    let depth: serde_json::Value =
        serde_json::from_slice(&std::fs::read(pt.join("tiefe.json")).unwrap()).unwrap();
    assert_eq!(depth["N"], 3);
    assert_eq!(depth["startschritt"], 23);
    assert_eq!(depth["inkrement"], 5);
    assert!(depth["tiefe_mm_je_inkrement"].is_null());
    let side: serde_json::Value =
        serde_json::from_slice(&std::fs::read(pt.join("stapel-tiefe.json")).unwrap()).unwrap();
    assert_eq!(side["verfahren"]["name"], "tiefe");
    assert_eq!(side["befund"]["roh"].as_array().unwrap().len(), 3);
    let mut decoder =
        tiff::decoder::Decoder::new(std::fs::File::open(pt.join("tiefe16.tiff")).unwrap()).unwrap();
    assert_eq!(decoder.colortype().unwrap(), tiff::ColorType::Gray(16));
    assert_eq!(decoder.dimensions().unwrap(), (74, 58));
    // Rückfall: `tiefe` allein liefert die Pyramide und dieselbe Tiefe; das Tiefenbild
    // nur bei `pyramide,tiefe`.
    let tonly = t.0.join("nur-t");
    stapeln(
        &r,
        &Optionen {
            verfahren: Verfahren::Tiefe,
            ..options()
        },
        &mut flag,
        &tonly,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(tonly.join("stapel.tiff")).unwrap(),
        std::fs::read(pt.join("stapel-pyramide.tiff")).unwrap()
    );
    assert_eq!(
        std::fs::read(tonly.join("tiefe16.tiff")).unwrap(),
        std::fs::read(pt.join("tiefe16.tiff")).unwrap()
    );
}

#[test]
fn abbruch_bei_tiefe_laesst_keine_fertigen_produkte_zurueck() {
    struct Stop(AtomicBool);
    impl Fortschritt for Stop {
        fn stufe(&self, s: Stufe, _: u64, _: u64) {
            if s == Stufe::FusionTiefe {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        fn abgebrochen(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }
    let t = Temp::new();
    let r = fixture(&t, 3);
    let target = t.0.join("abbruch-t");
    let result = stapeln(
        &r,
        &Optionen {
            verfahren: fokus_stapler::Verfahren::PyramideTiefe,
            ..options()
        },
        &mut Stop(AtomicBool::new(false)),
        &target,
    );
    assert!(matches!(result, Err(StaplerFehler::Abgebrochen)));
    for name in ["fertig", "stapel.tiff", "stapel-tiefe.tiff", "tiefe16.tiff"] {
        assert!(!target.join(name).exists());
    }
    stapeln(
        &r,
        &Optionen {
            verfahren: fokus_stapler::Verfahren::PyramideTiefe,
            ..options()
        },
        &mut AtomicBool::new(false),
        &target,
    )
    .unwrap();
    assert!(target.join("fertig").is_file());
    assert!(!target.join(".arbeit").exists());
}

#[test]
fn k_gemeinsam_und_allein_masken_und_bitgleiche_basis() {
    use fokus_stapler::Verfahren;
    let t = Temp::new();
    let r = fixture(&t, 3);
    let mut f = AtomicBool::new(false);
    let pt = t.0.join("pt");
    stapeln(
        &r,
        &Optionen {
            verfahren: Verfahren::PyramideTiefe,
            ..options()
        },
        &mut f,
        &pt,
    )
    .unwrap();
    let ptk = t.0.join("ptk");
    stapeln(
        &r,
        &Optionen {
            verfahren: Verfahren::PyramideTiefeKombination,
            ..options()
        },
        &mut f,
        &ptk,
    )
    .unwrap();
    for name in ["stapel.tiff", "stapel-tiefe.tiff", "tiefe16.tiff"] {
        assert_eq!(
            std::fs::read(pt.join(name)).unwrap(),
            std::fs::read(ptk.join(name)).unwrap()
        );
    }
    let k = t.0.join("k");
    stapeln(
        &r,
        &Optionen {
            verfahren: Verfahren::Kombination,
            ..options()
        },
        &mut f,
        &k,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(k.join("stapel.tiff")).unwrap(),
        std::fs::read(ptk.join("stapel.tiff")).unwrap()
    );
    assert_eq!(
        std::fs::read(k.join("stapel-kombination.tiff")).unwrap(),
        std::fs::read(ptk.join("stapel-kombination.tiff")).unwrap()
    );
    for root in [&k, &ptk] {
        assert!(!root.join(".arbeit").exists());
        for name in ["maske-kombination.png", "maske-unsicher.png"] {
            let b = image::open(root.join(name)).unwrap();
            let output = image::open(root.join("stapel.tiff")).unwrap();
            assert_eq!(b.width(), output.width());
            assert_eq!(b.height(), output.height());
        }
        let side: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("stapel-kombination.json")).unwrap())
                .unwrap();
        assert_eq!(side["verfahren"]["name"], "kombination");
        assert!(side["eigene_qualitaet"]["echo_promille"].is_number());
    }
    let kw = t.0.join("kw");
    let mut o = Optionen {
        verfahren: Verfahren::PyramideTiefeKombination,
        ..options()
    };
    o.parameter.lichthof_waechter = true;
    stapeln(&r, &o, &mut f, &kw).unwrap();
    for name in [
        "stapel.tiff",
        "stapel-tiefe.tiff",
        "stapel-kombination.tiff",
    ] {
        assert_eq!(
            std::fs::read(kw.join(name)).unwrap(),
            std::fs::read(ptk.join(name)).unwrap()
        );
    }
}
