use fokus_stapler::{kombination, tiefe::Tiefenkarte, Bild, Optionen};
use std::sync::atomic::AtomicBool;
fn szene(jump: bool) -> (Bild, Bild, Tiefenkarte, Vec<f32>) {
    let (w, h) = (129, 97);
    let p = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.3; 3]; w * h],
    };
    let mut t = p.clone();
    for (i, v) in t.rgb.iter_mut().enumerate() {
        let noise = (((i * 7919 + 1237) % 10007) as f32 / 10007.0 - 0.5) * 0.002;
        *v = [0.3 + noise; 3];
    }
    let depth = Tiefenkarte {
        breite: w,
        hoehe: h,
        index: (0..w * h)
            .map(|i| if jump && i % w >= 64 { 4.0 } else { 0.0 })
            .collect(),
        zuverlaessigkeit: vec![0.8; w * h],
        quellen: 5,
    };
    (p, t, depth, vec![0.1; w * h])
}
#[test]
fn flaeche_uebernimmt_t_mit_quellrauschen() {
    let (p, t, d, textur) = szene(false);
    let k = kombination::fusion(
        &p,
        &t,
        &d,
        &textur,
        &Optionen::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let mut max = 0.0_f32;
    for i in 0..p.rgb.len() {
        max = max.max((k.bild.rgb[i][0] - t.rgb[i][0]).abs());
    }
    eprintln!("Rauscherhalt Tiefenbild: max Fehler {max}");
    assert!(max < 2e-7);
    assert!(k.maske.iter().all(|v| *v == 1.0));
}
#[test]
fn haare_am_tiefensprung_bleiben_aus_p() {
    let (mut p, mut t, d, textur) = szene(true);
    for y in 0..97 {
        p.rgb[y * 129 + 64] = [0.8; 3];
        t.rgb[y * 129 + 64] = [0.15; 3];
    }
    let k = kombination::fusion(
        &p,
        &t,
        &d,
        &textur,
        &Optionen::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    for y in 20..77 {
        assert_eq!(k.maske[y * 129 + 64], 0.0);
        assert!((k.bild.rgb[y * 129 + 64][0] - 0.8).abs() < 1e-6);
    }
}
#[test]
fn grenzmaske_erzeugt_keine_naht_ueber_rauschgrenze() {
    let (p, t, mut d, textur) = szene(false);
    for y in 0..97 {
        for x in 0..64 {
            d.zuverlaessigkeit[y * 129 + x] = 0.0;
            d.index[y * 129 + x] = f32::NAN;
        }
    }
    let k = kombination::fusion(
        &p,
        &t,
        &d,
        &textur,
        &Optionen::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let max = k
        .bild
        .rgb
        .iter()
        .map(|v| (v[0] - 0.3).abs())
        .fold(0.0, f32::max);
    eprintln!("Naht max Abweichung {max}, Rauschamplitude 0.001");
    assert!(max <= 0.00101);
    assert!(k.maske.iter().any(|v| *v > 0.0 && *v < 1.0));
}
#[test]
fn kein_t_bei_fehlender_textur_oder_unzuverlaessiger_tiefe() {
    let (p, t, mut d, mut textur) = szene(false);
    for (i, v) in textur.iter_mut().enumerate() {
        if i % 129 < 64 {
            *v = 0.0;
        } else {
            d.zuverlaessigkeit[i] = 0.0;
        }
    }
    let k = kombination::fusion(
        &p,
        &t,
        &d,
        &textur,
        &Optionen::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(k.bild.rgb, p.rgb);
    assert!(k.maske.iter().all(|v| *v == 0.0));
}
