#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
use fokus_stapler::{fusion_tiefe, pyramide, Bild, Optionen};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "fusion-t-{}-{}",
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
fn bild(w: usize, h: usize, fun: impl Fn(usize, usize) -> f32) -> Bild {
    Bild {
        breite: w,
        hoehe: h,
        rgb: (0..w * h)
            .map(|i| {
                let v = fun(i % w, i / w);
                [v, v * 0.8, v * 0.6]
            })
            .collect(),
    }
}
fn rechnen(sources: &[Bild], guide: &Bild) -> fusion_tiefe::Ergebnis {
    let tmp = Temp::new();
    let pyramids: Vec<_> = sources
        .iter()
        .enumerate()
        .map(|(k, b)| pyramide::speichern(b.clone(), &tmp.0, k).unwrap())
        .collect();
    fusion_tiefe::fusion(
        &pyramids,
        guide,
        &Optionen {
            speicher_mb: 256,
            threads: 2,
            ..Optionen::default()
        },
        &AtomicBool::new(false),
        &tmp.0,
    )
    .unwrap()
}
const SIGMA: f32 = 1e-5;
fn noise(i: usize, k: usize) -> f32 {
    let mut z = i as u64 + 1234567 * (k + 1) as u64;
    z = (z ^ (z >> 16)).wrapping_mul(0x45d9f3b);
    z = (z ^ (z >> 16)).wrapping_mul(0x45d9f3b);
    ((z % 10001) as f32 / 10000.0 - 0.5) * 12.0_f32.sqrt() * SIGMA
}
fn szene(ebene: bool) -> (Vec<Bild>, Bild, Vec<f32>) {
    let (w, h) = (137, 101);
    // Texturfreier Rand erlaubt eine unabhängige Rauschmessung; bei einem
    // vollflächigen hochfrequenten Muster ist Rauschen nicht identifizierbar.
    let texture = |x: usize, y: usize| {
        if (19..118).contains(&x) && (19..82).contains(&y) {
            (x as f32 * 1.4).sin() * (y as f32 * 1.2).cos()
        } else {
            0.0
        }
    };
    let depth: Vec<f32> = (0..w * h)
        .map(|i| {
            if ebene {
                0.8 + 2.4 * (i % w) as f32 / (w - 1) as f32
            } else if i % w < w / 2 {
                1.0
            } else {
                3.0
            }
        })
        .collect();
    let guide = bild(w, h, |x, y| {
        let base = if !ebene && x < w / 2 { 0.25 } else { 0.55 };
        base + 0.05 * (texture(x, y))
    });
    let sources = (0..5)
        .map(|k| {
            bild(w, h, |x, y| {
                let d = depth[y * w + x];
                let base = if !ebene && x < w / 2 { 0.25 } else { 0.55 };
                // Analytisch defokussierte Sinustextur; Wahrheit ist unabhängig vom SML.
                base + 0.05 * (-0.9 * (k as f32 - d).powi(2)).exp() * texture(x, y)
                    + noise(y * w + x, k)
            })
        })
        .collect();
    (sources, guide, depth)
}
#[test]
fn schiefe_ebene_und_treppe_indexfehler() {
    for ebene in [false, true] {
        let (sources, guide, truth) = szene(ebene);
        let out = rechnen(&sources, &guide);
        let mut errors = Vec::new();
        for y in 30..71 {
            for x in 30..107 {
                if !ebene && (x as isize - 68).abs() < 18 {
                    continue;
                }
                let i = y * 137 + x;
                assert!(out.tiefe.index[i].is_finite());
                errors.push((out.tiefe.index[i] - truth[i]).abs());
            }
        }
        let max = errors.iter().copied().fold(0.0, f32::max);
        eprintln!("ebene={ebene} Indexfehler max={max}");
        assert!(max <= 0.5, "{max}");
    }
}
#[test]
fn strukturlose_reihe_bleibt_unbekannt_und_erhaelt_quellrauschen() {
    let sources: Vec<_> = (0..5_u64)
        .map(|k| {
            bild(97, 81, |x, y| {
                let mut z = (y * 97 + x) as u64 + 1234567 * (k + 1);
                z = (z ^ (z >> 16)).wrapping_mul(0x45d9f3b);
                z = (z ^ (z >> 16)).wrapping_mul(0x45d9f3b);
                0.3 + ((z % 10001) as f32 / 10000.0 - 0.5) * 0.0001
            })
        })
        .collect();
    let source = &sources[0];
    let out = rechnen(&sources, source);
    let unknown =
        out.tiefe.index.iter().filter(|v| v.is_nan()).count() as f64 / out.tiefe.index.len() as f64;
    eprintln!("Unbekannter Anteil in unabhängigen Rauschquellen {unknown}");
    assert!(unknown >= 0.99);
    let error = out
        .bild
        .rgb
        .iter()
        .zip(&source.rgb)
        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
        .fold(0.0, f32::max);
    assert!(error < 2e-7, "Rekonstruktionsfehler {error}");
    let var = |b: &Bild| {
        let mean = b.rgb.iter().map(|p| p[0] as f64).sum::<f64>() / b.rgb.len() as f64;
        b.rgb
            .iter()
            .map(|p| (p[0] as f64 - mean).powi(2))
            .sum::<f64>()
    };
    let ratio = var(&out.bild) / var(source);
    eprintln!("Varianzverhältnis {ratio}");
    assert!((ratio - 1.0).abs() < 0.001);
}
#[test]
fn tiefensprung_kein_ueberschwingen_und_golden() {
    let (sources, guide, _) = szene(false);
    let out = rechnen(&sources, &guide);
    let mut halo = 0.0_f32;
    for (i, p) in out.bild.rgb.iter().enumerate() {
        for (c, value) in p.iter().enumerate() {
            let lo = sources
                .iter()
                .map(|b| b.rgb[i][c])
                .fold(f32::INFINITY, f32::min);
            let hi = sources
                .iter()
                .map(|b| b.rgb[i][c])
                .fold(f32::NEG_INFINITY, f32::max);
            halo = halo.max((value - hi).max(lo - value));
        }
    }
    eprintln!("Halo außerhalb Quellhülle {halo}");
    assert!(halo < 3.0 * SIGMA);
    let seam_error = (30..71)
        .flat_map(|y| (63..74).map(move |x| y * 137 + x))
        .map(|i| (out.bild.rgb[i][0] - guide.rgb[i][0]).abs())
        .fold(0.0, f32::max);
    eprintln!("Tiefensprung: max Fehler gegen scharfe Wahrheit {seam_error}");
    assert!(seam_error < 3.0 * SIGMA);
    let mut hash = Sha256::new();
    for p in &out.bild.rgb {
        for v in p {
            hash.update(v.to_le_bytes());
        }
    }
    let digest = format!("{:x}", hash.finalize());
    assert_eq!(
        digest,
        "3a0d10f2ee6b6b9ee418d0d8f2dc02e4dee44533c16cdd933858ae43843edd5d"
    );
}

#[test]
fn t_und_tiefe_sind_threadunabhaengig_mit_golden_fuer_die_ebene() {
    let (sources, guide, _) = szene(true);
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| rechnen(&sources, &guide));
    let many = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .unwrap()
        .install(|| rechnen(&sources, &guide));
    assert_eq!(one.bild.rgb, many.bild.rgb);
    assert_eq!(one.tiefe.codes(), many.tiefe.codes());
    let mut hash = Sha256::new();
    for p in &one.bild.rgb {
        for v in p {
            hash.update(v.to_le_bytes());
        }
    }
    for v in one.tiefe.codes() {
        hash.update(v.to_le_bytes());
    }
    assert_eq!(
        format!("{:x}", hash.finalize()),
        "ba4d07916e49ec557dbdefecdb44c6ceadedf732c23da1923327bc6416f8e5f9"
    );
}

#[test]
fn heller_defokussierter_blattrand_laesst_grund_unbekannt() {
    let (w, h) = (161, 101);
    let sources: Vec<_> = (0..5)
        .map(|k| {
            bild(w, h, |x, y| {
                let radius = [12.0_f32, 6.0, 0.35, 6.0, 12.0][k];
                let edge = 0.5 + 0.5 * ((x as f32 - 80.0) / radius).tanh();
                let texture = if x >= 81 {
                    0.025
                        * (x as f32 * 1.4).sin()
                        * (y as f32 * 1.2).cos()
                        * (-0.9 * (k as f32 - 2.0).powi(2)).exp()
                } else {
                    0.0
                };
                0.005 + 0.6 * edge + texture + noise(y * w + x, k)
            })
        })
        .collect();
    let tmp = Temp::new();
    let pyramids: Vec<_> = sources
        .iter()
        .enumerate()
        .map(|(k, b)| pyramide::speichern(b.clone(), &tmp.0, k).unwrap())
        .collect();
    let options = Optionen {
        threads: 2,
        speicher_mb: 256,
        ..Optionen::default()
    };
    let f = AtomicBool::new(false);
    let p = fokus_stapler::fusion_pyramide::fusion_mit_befund(&pyramids, &options, &f).unwrap();
    let out = fusion_tiefe::fusion_mit_entscheidung(
        &pyramids,
        &p.bild,
        &p.entscheidung,
        &options,
        &f,
        &tmp.0,
    )
    .unwrap();
    for (i, value) in out.tiefe.index.iter().enumerate() {
        if !p.entscheidung.sicher[i] {
            assert!(value.is_nan());
        }
        if value.is_nan() {
            assert_eq!(
                out.bild.rgb[i], p.bild.rgb[i],
                "Unbekannt muss P exakt übernehmen"
            );
        }
    }
    // Separater scharfer Rückfall als analytische Halo-Wahrheit. Das reale
    // Pyramide kann selbst Restsäume enthalten; seine Pixel dürfen wir nicht ändern.
    let sharp = rechnen(&sources, &sources[2]);
    let mut known = 0;
    for y in 15..h - 15 {
        for x in 15..78 {
            known += usize::from(out.tiefe.index[y * w + x].is_finite());
            assert!(
                (sharp.bild.rgb[y * w + x][0] - sources[2].rgb[y * w + x][0]).abs() < 0.002,
                "Lichthof bei {x},{y}"
            );
        }
    }
    eprintln!("Tiefenbelege im Grund jenseits 2 px: {known}");
    assert_eq!(known, 0);
    assert!(
        out.tiefe.index[50 * w + 110].is_finite(),
        "Motiv darf nicht vollständig verworfen werden"
    );
}

#[test]
fn letzte_quelle_mischt_an_unbekanntgrenze_nicht_mit_fehlender_stuetze() {
    let (mut sources, guide, _) = szene(false);
    sources.truncate(4);
    let tmp = Temp::new();
    let pyramids: Vec<_> = sources
        .iter()
        .enumerate()
        .map(|(k, b)| pyramide::speichern(b.clone(), &tmp.0, k).unwrap())
        .collect();
    let choice = fokus_stapler::fusion_pyramide::Indexentscheidung {
        index: vec![3; 137 * 101],
        sicher: (0..137 * 101).map(|i| i % 137 >= 86).collect(),
    };
    let out = fusion_tiefe::fusion_mit_entscheidung(
        &pyramids,
        &guide,
        &choice,
        &Optionen {
            threads: 2,
            speicher_mb: 256,
            ..Optionen::default()
        },
        &AtomicBool::new(false),
        &tmp.0,
    )
    .unwrap();
    for y in 30..71 {
        for x in 83..89 {
            let i = y * 137 + x;
            if x < 86 {
                assert!(out.tiefe.index[i].is_nan());
                assert_eq!(out.bild.rgb[i], guide.rgb[i]);
            } else {
                assert!(out.tiefe.index[i].is_finite());
                for c in 0..3 {
                    assert!((out.bild.rgb[i][c] - sources[3].rgb[i][c]).abs() < 2e-7);
                }
            }
        }
    }
}
