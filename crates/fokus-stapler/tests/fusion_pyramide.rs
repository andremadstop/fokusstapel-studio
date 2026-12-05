#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
use fokus_stapler::{fusion_pyramide, pyramide, Bild, Fortschritt, Optionen, Stufe};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "fusion-p-{}-{}",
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
fn textur(w: usize, h: usize) -> Bild {
    Bild {
        breite: w,
        hoehe: h,
        rgb: (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let v = if x > 12 && x < w - 13 && y > 12 && y < h - 13 {
                    0.3 + 0.15 * ((x as f64 * 0.81).sin() * (y as f64 * 0.63).cos()) as f32
                } else {
                    0.01
                };
                [v, v * 0.83, v * 0.66]
            })
            .collect(),
    }
}
/// Unabhängiger diskreter Gaußfilter, kein Produktionsfilter.
fn gauss(b: &Bild, sigma: f64) -> Bild {
    let r = (3.0 * sigma).ceil() as isize;
    let k: Vec<_> = (-r..=r)
        .map(|x| (-(x * x) as f64 / (2.0 * sigma * sigma)).exp())
        .collect();
    let z = k.iter().sum::<f64>();
    let mut q = b.clone();
    for axis in 0..2 {
        let src = q.clone();
        for y in 0..b.hoehe {
            for x in 0..b.breite {
                q.rgb[y * b.breite + x] = std::array::from_fn(|c| {
                    (-r..=r)
                        .zip(&k)
                        .map(|(d, k)| {
                            let xx = (x as isize + if axis == 0 { d } else { 0 })
                                .clamp(0, b.breite as isize - 1)
                                as usize;
                            let yy = (y as isize + if axis == 1 { d } else { 0 })
                                .clamp(0, b.hoehe as isize - 1)
                                as usize;
                            k * src.rgb[yy * b.breite + xx][c] as f64 / z
                        })
                        .sum::<f64>() as f32
                });
            }
        }
    }
    q
}
fn stapel(typ: usize) -> Vec<Bild> {
    let truth = textur(129, 97);
    let blur = gauss(&truth, 2.0);
    (0..3)
        .map(|k| Bild {
            breite: truth.breite,
            hoehe: truth.hoehe,
            rgb: (0..truth.rgb.len())
                .map(|i| {
                    let x = i % truth.breite;
                    let focus = if typ == 0 {
                        x * 3 / truth.breite == k
                    } else if typ == 1 {
                        k == 1
                    } else {
                        (i / truth.breite) * 3 / truth.hoehe == k
                    };
                    let mut p = if focus { truth.rgb[i] } else { blur.rgb[i] };
                    if typ == 2 {
                        let noise = ((i * 7919 + k * 37) % 101) as f32 / 100.0 - 0.5;
                        for v in &mut p {
                            *v += noise * 0.0001;
                        }
                    }
                    p
                })
                .collect(),
        })
        .collect()
}
fn run(
    b: &[Bild],
    o: &Optionen,
    f: &dyn Fortschritt,
) -> Result<Bild, fokus_stapler::StaplerFehler> {
    let t = Temp::new();
    let p = b
        .iter()
        .enumerate()
        .map(|(i, b)| pyramide::speichern(b.clone(), &t.0, i).unwrap())
        .collect::<Vec<_>>();
    fusion_pyramide::fusion(&p, o, f)
}
fn difference(a: &Bild, b: &Bild) -> f32 {
    a.rgb
        .iter()
        .zip(&b.rgb)
        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
        .fold(0.0, f32::max)
}
fn options() -> Optionen {
    Optionen {
        threads: 2,
        speicher_mb: 64,
        kachel_kante: 32,
        ..Optionen::default()
    }
}
#[test]
fn einzelbild_und_identische_bilder_bleiben_erhalten() {
    let b = textur(129, 97);
    let f = AtomicBool::new(false);
    let o = options();
    assert!(difference(&b, &run(std::slice::from_ref(&b), &o, &f).unwrap()) < 1.0 / 65535.0);
    assert!(
        difference(
            &b,
            &run(&[b.clone(), b.clone(), b.clone()], &o, &f).unwrap()
        ) < 1.0 / 65535.0
    );
}
#[test]
fn kacheln_und_threads_sind_bitgleich() {
    let b = stapel(2);
    let mut o = options();
    let f = AtomicBool::new(false);
    let a = run(&b, &o, &f).unwrap();
    o.threads = 1;
    o.kachel_kante = 4096;
    let c = run(&b, &o, &f).unwrap();
    assert_eq!(difference(&a, &c), 0.0);
    o.threads = 4;
    o.kachel_kante = 17;
    assert_eq!(difference(&a, &run(&b, &o, &f).unwrap()), 0.0);
}
#[test]
fn reihenfolge_umkehr_innerhalb_eines_lsb() {
    let mut b = stapel(0);
    let f = AtomicBool::new(false);
    let a = run(&b, &options(), &f).unwrap();
    b.reverse();
    let c = run(&b, &options(), &f).unwrap();
    assert!(
        difference(&a, &c) < 1.0 / 65535.0,
        "Abweichung {}",
        difference(&a, &c)
    );
}
#[test]
fn kantenerhalt_und_keine_doppelkante_auf_synthetischer_textur() {
    use fokus_qualitaet::{
        pruefmetrik::{messen, Referenz},
        Messbild, Parameter,
    };
    let truth = textur(129, 97);
    let b = stapel(0);
    let out = run(&b, &options(), &AtomicBool::new(false)).unwrap();
    let convert = |b: &Bild| {
        Messbild::from_fn(b.breite as u32, b.hoehe as u32, |x, y| {
            let p = b.rgb[y as usize * b.breite + x as usize];
            image::Rgba([
                (p[0] * 65535.0) as u16,
                (p[1] * 65535.0) as u16,
                (p[2] * 65535.0) as u16,
                65535,
            ])
        })
    };
    let p = Parameter {
        raster: 16,
        ..Parameter::default()
    };
    let mut r = Referenz::neu(129, 97, &p).unwrap();
    r.hinzufuegen(&convert(&truth)).unwrap();
    r.hinzufuegen(&convert(&truth)).unwrap();
    r.abschliessen();
    let z = messen(&r, &convert(&out), &p).unwrap();
    println!(
        "QABF {:?}; Echo {:?}; Lichthof {:?}",
        z.qabf, z.echo_promille, z.lichthof_index
    );
    assert!(z.qabf.unwrap() >= 0.9);
    assert!(z.echo_promille.unwrap() < 1.0);
}
#[test]
fn drei_golden_hashes() {
    let mut hashes = Vec::new();
    for k in 0..3 {
        let b = run(&stapel(k), &options(), &AtomicBool::new(false)).unwrap();
        let mut h = Sha256::new();
        for p in b.rgb {
            for v in p {
                h.update(((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes());
            }
        }
        hashes.push(format!("{:x}", h.finalize()));
    }
    println!("Golden: {hashes:?}");
    // Der Konturbeleg erhält alle drei Hashes der Standardkorrektur. Die große
    // Defokusszene wird zusätzlich gegen Rauschboden und Motivkontrast geprüft. Keine
    // LSB-Toleranz. Die Hashes spiegeln zwei Regeln:
    // Die Fusion bleibt je Pixel und Kanal über dem Minimum der Quellen
    // (`grundkorrektur::boden_anwenden`; hebt hier 22–56 % der Werte um höchstens 0,0087), und das
    // Hintergrundziel mittelt die dunklen Quellen mit Schwellenfaktor 3
    // (`grundkorrektur::DunklerGrund`, nur die verrauschte dritte Reihe). Das Grundfeld wirkt bei
    // diesen kleinen Bildern nicht.
    let expected = [
        "c5c6a5e873bfc547566608949b2c326ed9e9200a5cbff27e3281de1c1782d91c",
        "49613e9174e8753f226aaa98cefe109edb2ef826f8e8d01e9db714de1f3971f7",
        "27ca92d021046fa1ac3cee86bcf10ae275ba039436babd5bc0c47fd2b213c1b0",
    ];
    assert_eq!(hashes, expected);
}
#[test]
fn abbruch_in_der_fusion_und_budgetfehler() {
    struct Stop(AtomicUsize);
    impl Fortschritt for Stop {
        fn stufe(&self, _: Stufe, _: u64, _: u64) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn abgebrochen(&self) -> bool {
            self.0.load(Ordering::Relaxed) > 2
        }
    }
    assert!(matches!(
        run(&stapel(0), &options(), &Stop(AtomicUsize::new(0))),
        Err(fokus_stapler::StaplerFehler::Abgebrochen)
    ));
    let mut o = options();
    o.speicher_mb = 1;
    assert!(matches!(
        run(&stapel(0), &o, &AtomicBool::new(false)),
        Err(fokus_stapler::StaplerFehler::Speicher(_))
    ));
}

#[test]
fn helle_kante_vor_dunklem_unscharfem_hintergrund() {
    let mut truth = Bild {
        breite: 128,
        hoehe: 96,
        rgb: vec![[0.02; 3]; 128 * 96],
    };
    for y in 16..80 {
        for x in 48..80 {
            truth.rgb[y * 128 + x] = [0.8, 0.7, 0.6];
        }
    }
    let blurred = gauss(&truth, 3.0);
    let out = run(
        &[truth.clone(), blurred],
        &options(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let mut halo = 0.0_f32;
    let mut echo = 0;
    for y in 25..71 {
        for x in 34..94 {
            let i = y * 128 + x;
            if !(48..80).contains(&x) {
                halo = halo.max(out.rgb[i][0] - 0.02);
            }
            if (out.rgb[i + 1][0] - out.rgb[i][0]).abs() > 0.1 && ![47, 79].contains(&x) {
                echo += 1;
            }
        }
    }
    println!("Helle Kante: Überschuss {halo}; zusätzliche Kanten {echo}");
    // Gleiche 2-%-Schwelle wie der bestehende Prüfstand; keine neue Toleranz.
    let schwelle = fokus_qualitaet::Parameter::default().halo_toleranz;
    assert!(halo < schwelle);
    assert!(gauss(&truth, 3.0).rgb[48 * 128 + 47][0] - 0.02 > schwelle);
    assert_eq!(echo, 0);
}
#[test]
fn parameter_haben_eine_messbare_wirkung() {
    let truth = textur(129, 97);
    let mut b: Vec<_> = (0..7)
        .map(|i| gauss(&truth, 0.5 + i as f64 * 0.35))
        .collect();
    for (k, b) in b.iter_mut().enumerate() {
        for (i, p) in b.rgb.iter_mut().enumerate() {
            let noise = ((i * 7927 + k * 37) % 113) as f32 / 112.0 - 0.5;
            for c in p {
                *c += noise * 0.008;
            }
        }
    }
    let o = options();
    let f = AtomicBool::new(false);
    let base = run(&b, &o, &f).unwrap();
    for key in ["alpha", "k_ebene", "k_tiefe", "tiefe_radius", "grit"] {
        let mut changed = o.clone();
        match key {
            "alpha" => changed.parameter.alpha = 0.2,
            "k_ebene" => changed.parameter.k_ebene = 0,
            "k_tiefe" => changed.parameter.k_tiefe = 0,
            "tiefe_radius" => changed.parameter.tiefe_radius = 0,
            _ => changed.parameter.grit_sigma = 0.001,
        }
        let diff = difference(&base, &run(&b, &changed, &f).unwrap());
        println!("Parameter {key}: max Δ {diff}");
        assert!(diff > 0.0, "{key} wirkungslos");
    }
}

#[test]
fn vierzig_bilder_leere_pyramide_und_ungueltige_parameter() {
    let b = textur(32, 32);
    let frames = vec![b.clone(); 40];
    let f = AtomicBool::new(false);
    assert!(difference(&b, &run(&frames, &options(), &f).unwrap()) < 1.0 / 65535.0);
    assert!(fusion_pyramide::fusion(&[vec![]], &options(), &f).is_err());
    let mut o = options();
    o.parameter.alpha = 1.0;
    assert!(run(&[b], &o, &f).is_err());
}

#[test]
fn umkehr_auch_mit_wirksamen_tiefenfenstern() {
    let truth = textur(129, 97);
    let mut frames: Vec<_> = (0..7)
        .map(|i| gauss(&truth, 0.5 + i as f64 * 0.35))
        .collect();
    for (k, b) in frames.iter_mut().enumerate() {
        for (i, p) in b.rgb.iter_mut().enumerate() {
            let noise = ((i * 7927 + k * 37) % 113) as f32 / 112.0 - 0.5;
            for c in p {
                *c += noise * 0.008;
            }
        }
    }
    let f = AtomicBool::new(false);
    let a = run(&frames, &options(), &f).unwrap();
    frames.reverse();
    let b = run(&frames, &options(), &f).unwrap();
    let d = difference(&a, &b);
    println!("Umkehr mit Tiefenprior: {d}");
    assert!(d < 1.0 / 65535.0);
}

#[test]
fn starke_defokussierung_helle_strukturen_mit_dunklem_spalt() {
    defokus_pruefen(0.0);
}

#[test]
fn starke_defokussierung_mit_quellenabhaengigem_hintergrundrauschen() {
    defokus_pruefen(0.002);
}

fn defokus_pruefen(rauschweite: f32) {
    let (w, h) = (193, 129);
    let mut truth = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.005; 3]; w * h],
    };
    for y in 24..105 {
        for x in 70..123 {
            if !(94..99).contains(&x) {
                let v = if (x / 2 + y / 2) % 2 == 0 { 0.75 } else { 0.4 };
                truth.rgb[y * w + x] = [v * 0.7, v, v * 0.4];
            }
        }
    }
    let mut frames = vec![
        truth.clone(),
        gauss(&truth, 2.0),
        gauss(&truth, 5.0),
        gauss(&truth, 10.0),
        gauss(&truth, 18.0),
        gauss(&truth, 25.0),
        gauss(&truth, 32.0),
    ];
    for (k, frame) in frames.iter_mut().enumerate() {
        for (i, p) in frame.rgb.iter_mut().enumerate() {
            let noise = ((i * 7927 + k * 37) % 113) as f32 / 112.0 - 0.5;
            for c in p {
                *c += noise * rauschweite * (1.0 + k as f32 / 3.0);
            }
        }
    }
    let out = run(&frames, &options(), &AtomicBool::new(false)).unwrap();
    let mut saum = 0;
    let mut halo = 0;
    let mut outside = 0;
    let mut gap = 0;
    let mut echo = 0;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let dx = if x < 70 {
                70 - x
            } else {
                x.saturating_sub(122)
            };
            let dy = if y < 24 {
                24 - y
            } else {
                y.saturating_sub(104)
            };
            let abstand = ((dx * dx + dy * dy) as f64).sqrt();
            if (5.0..=80.0).contains(&abstand) && out.rgb[i][1] - truth.rgb[i][1] > 0.005 {
                saum += 1;
                if saum <= 20 {
                    println!("Saum ({x},{y}): {:?}", out.rgb[i]);
                }
            }
            if truth.rgb[i][1] < 0.01 {
                outside += 1;
                if out.rgb[i][1] - truth.rgb[i][1] > 0.02 {
                    halo += 1;
                    if (94..99).contains(&x) && (30..99).contains(&y) {
                        gap += 1;
                    }
                }
                if x + 1 < w
                    && truth.rgb[i + 1][1] < 0.01
                    && (out.rgb[i + 1][1] - out.rgb[i][1]).abs() > 0.02
                {
                    echo += 1;
                }
            }
        }
    }
    println!(
        "Grundkomposit: Lichthof-Fläche {halo}/{outside}, Spalt {gap}, Echo {} ‰",
        1000.0 * echo as f64 / outside as f64
    );
    println!("Texturmaske: Hintergrundsaum > 0,5 % in 5–80 px: {saum}");
    assert_eq!(saum, 0, "Hintergrundsaum im Abstand 5–80 px");
    assert_eq!(halo, 0, "Überschuss > 2 % außerhalb der scharfen Maske");
    assert_eq!(gap, 0);
    assert_eq!(echo, 0);
    let errors: Vec<_> = truth
        .rgb
        .iter()
        .zip(&out.rgb)
        .filter(|(a, _)| a[1] > 0.1)
        .map(|(a, b)| (a[1] - b[1]).abs())
        .collect();
    let mae = errors.iter().sum::<f32>() / errors.len() as f32;
    println!("Grundkomposit: MAE im hellen Motiv {mae}");
    assert!(mae < 0.02, "Scharfe Motivtextur muss erhalten bleiben");
    // Zusätzlich derselbe Echo-Index wie am realen Prüfstand, gegen die
    // bekannte scharfe Wahrheit statt einer aus unscharfen Quellen geschätzten Karte.
    let convert = |b: &Bild| {
        fokus_qualitaet::Messbild::from_fn(w as u32, h as u32, |x, y| {
            let p = b.rgb[y as usize * w + x as usize];
            image::Rgba([
                (p[0].clamp(0.0, 1.0) * 65535.0) as u16,
                (p[1].clamp(0.0, 1.0) * 65535.0) as u16,
                (p[2].clamp(0.0, 1.0) * 65535.0) as u16,
                65535,
            ])
        })
    };
    let parameter = fokus_qualitaet::Parameter {
        raster: 16,
        ..Default::default()
    };
    let mut reference =
        fokus_qualitaet::pruefmetrik::Referenz::neu(w as u32, h as u32, &parameter).unwrap();
    reference.hinzufuegen(&convert(&truth)).unwrap();
    reference.hinzufuegen(&convert(&truth)).unwrap();
    reference.abschliessen();
    let metrics =
        fokus_qualitaet::pruefmetrik::messen(&reference, &convert(&out), &parameter).unwrap();
    println!(
        "Grundkomposit: Prüfstand-Echo {:?} ‰",
        metrics.echo_promille
    );
    assert!(metrics.echo_promille.unwrap() < 1.0);
    let mut reversed = frames.clone();
    reversed.reverse();
    let back = run(&reversed, &options(), &AtomicBool::new(false)).unwrap();
    assert!(
        difference(&out, &back) < 1.0 / 65535.0,
        "Umkehr mit Defokus: {}",
        difference(&out, &back)
    );
}

#[test]
fn detailfreie_quellen_ohne_sichere_stuetze_bleiben_homogen() {
    let mut frames: Vec<_> = [0.01, 0.02, 0.03]
        .iter()
        .map(|&v| Bild {
            breite: 65,
            hoehe: 49,
            rgb: vec![[v; 3]; 65 * 49],
        })
        .collect();
    let f = AtomicBool::new(false);
    let out = run(&frames, &options(), &f).unwrap();
    let spread = out
        .rgb
        .iter()
        .map(|p| (p[0] - out.rgb[0][0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        spread < 1.0 / 65535.0,
        "Scheinstruktur ohne scharfe Quelle: {spread}"
    );
    assert!(frames.iter().any(|b| difference(&out, b) < 1.0 / 65535.0));
    frames.reverse();
    assert!(difference(&out, &run(&frames, &options(), &f).unwrap()) < 1.0 / 65535.0);
}

#[test]
fn schwache_motivtextur_oberhalb_rauschen_bleibt_scharf() {
    // Helles Detail setzt ein hohes globales p99; das getrennte dunkle
    // Motiv trägt echte, schwache Textur ausschließlich in Fokusebene 1.
    let (w, h) = (257, 161);
    let mut truth = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.005; 3]; w * h],
    };
    for y in 24..137 {
        for x in 24..72 {
            let v = if (x / 2 + y / 2) % 2 == 0 { 0.7 } else { 0.3 };
            truth.rgb[y * w + x] = [v; 3];
        }
        for x in 120..233 {
            let v = 0.025 + 0.001 * (x as f32 * 1.3).sin() * (y as f32 * 0.9).cos();
            truth.rgb[y * w + x] = [v; 3];
        }
    }
    let blur = gauss(&truth, 3.0);
    let mut frames = vec![blur.clone(), truth.clone(), blur];
    for (k, b) in frames.iter_mut().enumerate() {
        for (i, p) in b.rgb.iter_mut().enumerate() {
            let noise = (((i * 7919 + k * 37) % 101) as f32 / 100.0 - 0.5) * 0.0003;
            for v in p {
                *v += noise;
            }
        }
    }
    let out = run(&frames, &options(), &AtomicBool::new(false)).unwrap();
    let mut covariance = 0.0;
    let mut variance = 0.0;
    for y in 48..113 {
        for x in 144..209 {
            let i = y * w + x;
            let detail = truth.rgb[i][1] - 0.025;
            covariance += detail * (out.rgb[i][1] - 0.025);
            variance += detail * detail;
        }
    }
    let kontrast = covariance / variance;
    println!("Texturschutz: erhaltener Texturkontrast {kontrast}");
    assert!(
        kontrast > 0.9 && kontrast < 1.1,
        "Schwache Textur aus Fokusebene 1: {kontrast}"
    );
    frames.reverse();
    let back = run(&frames, &options(), &AtomicBool::new(false)).unwrap();
    assert!(difference(&out, &back) < 1.0 / 65535.0);
}

#[test]
fn hintergrundschutz_ist_begrenzt_und_alte_parameter_bleiben_lesbar() {
    let mut o = options();
    for v in [-0.1, 1.1, f64::NAN, f64::INFINITY] {
        o.parameter.hintergrund_schutz = v;
        assert!(o.pruefen().is_err());
    }
    o.parameter.hintergrund_schutz = 0.0;
    assert!(o.pruefen().is_ok());
    let mut alt = serde_json::to_value(fokus_stapler::Parameter::default()).unwrap();
    alt.as_object_mut().unwrap().remove("hintergrund_schutz");
    alt.as_object_mut().unwrap().remove("textur_schutz");
    alt.as_object_mut().unwrap().remove("kontur_korrektur");
    let gelesen: fokus_stapler::Parameter = serde_json::from_value(alt).unwrap();
    assert_eq!(gelesen.hintergrund_schutz, 1.0);
    assert!(gelesen.textur_schutz);
    assert!(!gelesen.kontur_korrektur);
    // Der Schalter muss die Ausgabe bei identischen Quellen messbar ändern.
    let frames = stapel(1);
    let aus = run(&frames, &o, &AtomicBool::new(false)).unwrap();
    o.parameter.hintergrund_schutz = 1.0;
    let an = run(&frames, &o, &AtomicBool::new(false)).unwrap();
    assert!(difference(&aus, &an) > 1.0 / 65535.0);
    o.parameter.textur_schutz = false;
    let legacy = run(&frames, &o, &AtomicBool::new(false)).unwrap();
    assert!(difference(&legacy, &an) > 1.0 / 65535.0);
}

#[test]
fn keine_zellbloecke_an_schraeger_defokuskante() {
    let (w, h) = (257, 193);
    let mut truth = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.005; 3]; w * h],
    };
    for y in 0..h {
        for x in 0..w {
            // Schräge Kante; echte feine Textur ausschließlich im Motiv.
            if x as f32 > 100.3 + 0.31 * y as f32 {
                let v = 0.3 + 0.1 * (x as f32 * 1.3).sin() * (y as f32 * 0.9).cos();
                truth.rgb[y * w + x] = [v; 3];
            }
        }
    }
    let mut frames = vec![
        truth.clone(),
        gauss(&truth, 3.0),
        gauss(&truth, 11.0),
        gauss(&truth, 23.0),
    ];
    for (k, b) in frames.iter_mut().enumerate() {
        for (i, p) in b.rgb.iter_mut().enumerate() {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let distance = 100.3 + 0.31 * y - x;
            let envelope = (-((distance - 25.0) / 22.0).powi(2)).exp();
            let grain = if k > 0 {
                0.0015
                    * envelope
                    * (0.5 + 0.5 * (x * 0.11 + y * 0.07).sin())
                    * (x * 1.7 + y * 1.1).sin()
            } else {
                0.0
            };
            // Reproduzierbares Quellenrauschen, keine Rasterperiode 4.
            let noise = (((i * 7919 + k * 37) % 101) as f32 / 100.0 - 0.5) * 0.0003;
            for v in p {
                *v += noise + grain;
            }
        }
    }
    let out = run(&frames, &options(), &AtomicBool::new(false)).unwrap();
    let mut energy = [0.0_f64; 2];
    let mut count = [0_usize; 2];
    for y in 24..h - 24 {
        for x in 24..w - 24 {
            let distance = 100.3 + 0.31 * y as f32 - x as f32;
            if !(5.0..60.0).contains(&distance) {
                continue;
            }
            let i = y * w + x;
            for (offset, boundary) in [(1, (x + 1) % 4 == 0), (w, (y + 1) % 4 == 0)] {
                let group = usize::from(boundary);
                energy[group] += (out.rgb[i + offset][1] as f64 - out.rgb[i][1] as f64).powi(2);
                count[group] += 1;
            }
        }
    }
    let means = std::array::from_fn::<_, 2, _>(|k| energy[k] / count[k] as f64);
    let ratio = means[1] / means[0].max(1e-20);
    println!("Hintergrundkorrektur: Rastergradienten {means:?}, Stichproben {count:?}, Verhältnis {ratio}");
    // Gleicher Gradient je benachbartem Pixelpaar, pro Gruppe normiert.
    // 50 % Reserve toleriert die schräge Geometrie und das Rauschen,
    // aber keine durch Zellkanten dominierte zusätzliche Energie.
    assert!(
        ratio <= 1.5,
        "Zellgrenzen tragen zusätzliche Gradientenenergie: {ratio}"
    );
    // Ein flaches schwarzes Ergebnis hätte ebenfalls keine Zellgrenzen.
    // Deshalb muss dieselbe Szene ihre scharfe Motivtextur behalten.
    let mut error = 0.0_f64;
    let mut samples = 0;
    for y in 24..h - 24 {
        for x in 24..w - 24 {
            if x as f32 > 108.3 + 0.31 * y as f32 {
                let i = y * w + x;
                error += (out.rgb[i][1] - truth.rgb[i][1]).abs() as f64;
                samples += 1;
            }
        }
    }
    let mae = error / samples as f64;
    println!("Hintergrundkorrektur: MAE in der scharfen schrägen Motivfläche {mae}");
    assert!(
        mae < 0.02,
        "Keine Rasterblöcke durch Verlust des Motivs: {mae}"
    );
}

#[test]
fn grosser_defokussaum_bleibt_unter_dem_rauschboden() {
    let (w, h) = (385, 193);
    let mut truth = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.003; 3]; w * h],
    };
    for y in 0..h {
        for x in 0..w {
            if x as f32 > 200.3 + 0.31 * y as f32 {
                let v = 0.3 + 0.1 * (x as f32 * 1.3).sin() * (y as f32 * 0.9).cos();
                truth.rgb[y * w + x] = [v * 0.7, v, v * 0.4];
            }
        }
    }
    let mut frames = vec![
        truth.clone(),
        gauss(&truth, 12.0),
        gauss(&truth, 38.0),
        gauss(&truth, 70.0),
    ];
    let rauschweite = 0.0003;
    for (k, b) in frames.iter_mut().enumerate() {
        for (i, p) in b.rgb.iter_mut().enumerate() {
            // Heller Defokussaum trägt zusätzlich signalabhängiges Sensorrauschen.
            // Der scharfe dunkle Grund besitzt weiterhin denselben Rauschboden.
            let signal = if k > 0 {
                (p[1].max(0.003) / 0.003).sqrt() - 1.0
            } else {
                0.0
            };
            let noise =
                (((i * 7919 + k * 37) % 101) as f32 / 100.0 - 0.5) * rauschweite * (1.0 + signal);
            for v in p {
                *v += noise;
            }
        }
    }
    let mut o = options();
    let standard = run(&frames, &o, &AtomicBool::new(false)).unwrap();
    o.parameter.kontur_korrektur = true;
    let out = run(&frames, &o, &AtomicBool::new(false)).unwrap();
    let mut maximum = 0.0_f32;
    let mut standard_maximum = 0.0_f32;
    let mut ort = (0, 0);
    for y in 24..h - 24 {
        for x in 24..w - 24 {
            let abstand = 200.3 + 0.31 * y as f32 - x as f32;
            if abstand >= 12.0 {
                standard_maximum =
                    standard_maximum.max(standard.rgb[y * w + x][1] - truth.rgb[y * w + x][1]);
            }
            if abstand >= 12.0 && out.rgb[y * w + x][1] - truth.rgb[y * w + x][1] > maximum {
                maximum = out.rgb[y * w + x][1] - truth.rgb[y * w + x][1];
                ort = (x, y);
            }
        }
    }
    // Drei Standardabweichungen des eingespeisten Gleichverteilungsrauschens.
    let grenze = 3.0 * rauschweite / 12.0_f32.sqrt();
    println!("Konturbeleg: maximaler Saumüberschuss {maximum}, Rauschgrenze {grenze}, Ort {ort:?}");
    println!("Negativkontrolle ohne Konturbeleg: {standard_maximum} > {grenze}");
    assert!(
        standard_maximum > grenze,
        "Die Negativkontrolle muss den Saum enthalten"
    );
    assert!(
        maximum <= grenze,
        "Kontur über dem Rauschboden: {maximum} > {grenze}"
    );
    // Das Motiv muss zugleich erhalten bleiben, kein triviales Schwarzbild.
    let mut error = 0.0_f64;
    let mut count = 0;
    for y in 24..h - 24 {
        for x in 280..w - 24 {
            error += (out.rgb[y * w + x][1] - truth.rgb[y * w + x][1]).abs() as f64;
            count += 1;
        }
    }
    let mae = error / count as f64;
    println!("Konturbeleg: MAE im Motiv {mae}");
    assert!(mae < 0.02);
}

#[test]
fn einzelne_helle_und_schwache_haare_bleiben_vor_dunklem_grund() {
    let (w, h) = (257, 161);
    let mut truth = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.003; 3]; w * h],
    };
    for y in 16..h - 16 {
        let x = 60 + y / 3;
        truth.rgb[y * w + x] = [0.6; 3];
        truth.rgb[y * w + x + 90] = [0.025; 3];
    }
    let frames = vec![
        truth.clone(),
        gauss(&truth, 3.0),
        gauss(&truth, 18.0),
        gauss(&truth, 38.0),
    ];
    let mut o = options();
    o.parameter.kontur_korrektur = true;
    let out = run(&frames, &o, &AtomicBool::new(false)).unwrap();
    let mut kontrast = [0.0_f64; 2];
    for y in 32..h - 32 {
        let x = 60 + y / 3;
        for (j, amp) in [0.6, 0.025].iter().enumerate() {
            kontrast[j] += (out.rgb[y * w + x + j * 90][1] - 0.003) as f64 / (*amp - 0.003);
        }
    }
    for value in &mut kontrast {
        *value /= (h - 64) as f64;
    }
    println!("Konturbeleg: Kontrasterhalt einzelner Haare {kontrast:?}");
    assert!(kontrast.iter().all(|v| *v > 0.9 && *v < 1.1));
}
