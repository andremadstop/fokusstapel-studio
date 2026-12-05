//! Prüfstandsmetriken. Alle Größen vergleichen einen
//! fertigen Stapel mit der **je Kachel energiereichsten Quelle** („Referenz-
//! komposit“) im selben Pixelrahmen. Quellen und Stapel müssen vorher
//! deckungsgleich gemacht sein (`geometrie`). Die Werte sind Indikatoren, kein
//! Beweis (Nacht 21); Rangfolgen an Geisterkanten bleiben Sache der Sichtung.
use crate::{
    auswerten, luminanz, motivmaske, Ergebnis, Maskierung, Messbild, Parameter, Quellen, Raster,
};
use rayon::prelude::*;
use serde::Serialize;

/// Streaming-Sammler: Quellen + RGB der je Kachel energiereichsten Quelle.
pub struct Referenz {
    pub quellen: Quellen,
    pub komposit: Messbild,
}

impl Referenz {
    pub fn neu(breite: u32, hoehe: u32, p: &Parameter) -> Ergebnis<Self> {
        Ok(Self {
            quellen: Quellen::neu(Raster::neu(breite, hoehe, p.raster)?),
            komposit: Messbild::new(breite, hoehe),
        })
    }
    pub fn hinzufuegen(&mut self, bild: &Messbild) -> Ergebnis<()> {
        let vorher = self.quellen.anzahl;
        self.quellen.hinzufuegen(bild)?;
        let r = &self.quellen.raster;
        for k in 0..r.len() {
            if self.quellen.gewinner[k] != vorher {
                continue;
            }
            let [x, y, w, h] = r.rechteck(k);
            for yy in y..y + h {
                for xx in x..x + w {
                    self.komposit.put_pixel(xx, yy, *bild.get_pixel(xx, yy));
                }
            }
        }
        Ok(())
    }
    /// Alpha = in allen Quellen gültig.
    pub fn abschliessen(&mut self) {
        let breite = self.quellen.raster.breite;
        for (i, g) in self.quellen.gueltig.iter().enumerate() {
            let p = self
                .komposit
                .get_pixel_mut(i as u32 % breite, i as u32 / breite);
            p[3] = if *g { 65535 } else { 0 };
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Pruefzahlen {
    /// K1: Xydeas & Petrovic Q^AF (eine Quelle = Referenzkomposit), Motivkacheln.
    pub qabf: Option<f64>,
    /// K1: Median Energieverhältnis Stapel/Quelle in Motivkacheln (wie bisher).
    pub median_verhaeltnis: Option<f64>,
    /// K1: wie oben, beide Energien um den Hintergrund-Median (Rauschboden) vermindert.
    pub median_verhaeltnis_rauschbereinigt: Option<f64>,
    pub hintergrund_median_verhaeltnis: Option<f64>,
    /// K2 (bestehend, Nacht 15/21).
    pub halo_promille: Option<f64>,
    pub saum_promille: Option<f64>,
    /// K2: mittlerer positiver Luminanzüberschuss Stapel − Quelle im 40-px-Kantenband,
    /// geteilt durch den mittleren Kantenkontrast (5×5-Spannweite der Quelle an Kanten).
    pub lichthof_index: Option<f64>,
    /// K2: Anteil Bandpixel mit Überschuss > `halo_toleranz`, in ‰.
    pub lichthof_flaeche_promille: Option<f64>,
    /// K3: Kantenpixel des Stapels ohne Quellkante im Abstand ≤ 2 px, in ‰.
    pub echo_promille: Option<f64>,
    /// K4: mittleres CIEDE2000 je Motivkachel (Kachelmittel linear → Lab D65).
    pub delta_e_mittel: Option<f64>,
    pub delta_e_p95: Option<f64>,
    /// K4: Hochpass-σ im Hintergrund (Laplace-RMS/√20), Stapel und Quelle.
    pub rauschen_sigma: Option<f64>,
    pub rauschen_sigma_quelle: Option<f64>,
    /// K4b: Anteil Pixel mit einem Kanal ≥ 99,5 % in %, Motiv/Hintergrund.
    pub lichter_motiv_prozent: Option<f64>,
    pub lichter_hintergrund_prozent: Option<f64>,
    pub lichter_quelle_motiv_prozent: Option<f64>,
    pub lichter_quelle_hintergrund_prozent: Option<f64>,
    pub motivkacheln: usize,
    pub kantenpixel_quelle: usize,
    pub gueltig_prozent: f64,
}

fn sobel(g: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let mut gx = vec![0.0f32; g.len()];
    let mut gy = vec![0.0f32; g.len()];
    gx.par_chunks_mut(w)
        .zip(gy.par_chunks_mut(w))
        .enumerate()
        .for_each(|(y, (zx, zy))| {
            if y == 0 || y + 1 >= h {
                return;
            }
            for x in 1..w - 1 {
                let a = |dx: isize, dy: isize| {
                    g[((y as isize + dy) as usize) * w + (x as isize + dx) as usize]
                };
                zx[x] =
                    (a(1, -1) + 2.0 * a(1, 0) + a(1, 1) - a(-1, -1) - 2.0 * a(-1, 0) - a(-1, 1))
                        / 8.0;
                zy[x] =
                    (a(-1, 1) + 2.0 * a(0, 1) + a(1, 1) - a(-1, -1) - 2.0 * a(0, -1) - a(1, -1))
                        / 8.0;
            }
        });
    (gx, gy)
}

/// Quadratische Dilatation (Chebyshev-Radius), zwei separable Durchläufe.
fn dilatieren(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let mut zeilen = vec![false; m.len()];
    zeilen.par_chunks_mut(w).enumerate().for_each(|(y, z)| {
        let mut letzte: Option<usize> = None;
        for x in 0..w {
            if m[y * w + x] {
                letzte = Some(x);
            }
        }
        if letzte.is_none() {
            return;
        }
        let mut naechste = vec![usize::MAX; w];
        let mut n = usize::MAX;
        for x in (0..w).rev() {
            if m[y * w + x] {
                n = x;
            }
            naechste[x] = n;
        }
        let mut v = usize::MAX;
        for x in 0..w {
            if m[y * w + x] {
                v = x;
            }
            z[x] = (v != usize::MAX && x - v <= r)
                || (naechste[x] != usize::MAX && naechste[x] - x <= r);
        }
    });
    let mut aus = vec![false; m.len()];
    aus.par_chunks_mut(w).enumerate().for_each(|(y, z)| {
        let lo = y.saturating_sub(r);
        let hi = (y + r).min(h - 1);
        for (x, zx) in z.iter_mut().enumerate() {
            *zx = (lo..=hi).any(|yy| zeilen[yy * w + x]);
        }
    });
    aus
}

/// Rec.709-Transferkurve (Gamma 0,45, Toe 4,5) zurück nach linear.
pub fn linearisieren(v: f64) -> f64 {
    if v < 0.081 {
        v / 4.5
    } else {
        ((v + 0.099) / 1.099).powf(1.0 / 0.45)
    }
}

fn kennlinie(v: f64, srgb: bool) -> f64 {
    if !srgb {
        linearisieren(v)
    } else if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Lineares sRGB/Rec.709 (D65) → CIELAB (D65).
pub fn lab(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb;
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
    let f = |t: f64| {
        if t > 216.0 / 24389.0 {
            t.cbrt()
        } else {
            (24389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIEDE2000 (Sharma, Wu & Dalal 2005), kL = kC = kH = 1.
pub fn ciede2000(l1: [f64; 3], l2: [f64; 3]) -> f64 {
    use std::f64::consts::PI;
    let grad = |d: f64| d * PI / 180.0;
    let c1 = l1[1].hypot(l1[2]);
    let c2 = l2[1].hypot(l2[2]);
    let cm = (c1 + c2) / 2.0;
    let g = 0.5 * (1.0 - (cm.powi(7) / (cm.powi(7) + 25f64.powi(7))).sqrt());
    let a1 = (1.0 + g) * l1[1];
    let a2 = (1.0 + g) * l2[1];
    let c1s = a1.hypot(l1[2]);
    let c2s = a2.hypot(l2[2]);
    let h = |b: f64, a: f64| {
        if a == 0.0 && b == 0.0 {
            0.0
        } else {
            let v = b.atan2(a).to_degrees();
            if v < 0.0 {
                v + 360.0
            } else {
                v
            }
        }
    };
    let h1 = h(l1[2], a1);
    let h2 = h(l2[2], a2);
    let dl = l2[0] - l1[0];
    let dc = c2s - c1s;
    let dh = if c1s * c2s == 0.0 {
        0.0
    } else if (h2 - h1).abs() <= 180.0 {
        h2 - h1
    } else if h2 - h1 > 180.0 {
        h2 - h1 - 360.0
    } else {
        h2 - h1 + 360.0
    };
    let dhh = 2.0 * (c1s * c2s).sqrt() * grad(dh / 2.0).sin();
    let lm = (l1[0] + l2[0]) / 2.0;
    let cms = (c1s + c2s) / 2.0;
    let hm = if c1s * c2s == 0.0 {
        h1 + h2
    } else if (h1 - h2).abs() <= 180.0 {
        (h1 + h2) / 2.0
    } else if h1 + h2 < 360.0 {
        (h1 + h2 + 360.0) / 2.0
    } else {
        (h1 + h2 - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * grad(hm - 30.0).cos()
        + 0.24 * grad(2.0 * hm).cos()
        + 0.32 * grad(3.0 * hm + 6.0).cos()
        - 0.20 * grad(4.0 * hm - 63.0).cos();
    let dtheta = 30.0 * (-((hm - 275.0) / 25.0).powi(2)).exp();
    let rc = 2.0 * (cms.powi(7) / (cms.powi(7) + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (lm - 50.0).powi(2) / (20.0 + (lm - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * cms;
    let sh = 1.0 + 0.015 * cms * t;
    let rt = -grad(2.0 * dtheta).sin() * rc;
    ((dl / sl).powi(2) + (dc / sc).powi(2) + (dhh / sh).powi(2) + rt * (dc / sc) * (dhh / sh))
        .sqrt()
}

fn qaf(ga: f32, aa: f32, gf: f32, af: f32) -> f64 {
    let g = if ga > gf {
        f64::from(gf / ga)
    } else if gf > 0.0 {
        f64::from(ga / gf)
    } else {
        1.0
    };
    let d = (f64::from(aa) - f64::from(af)).abs();
    let d = d.min(std::f64::consts::PI - d);
    let a = 1.0 - d / std::f64::consts::FRAC_PI_2;
    let qg = 0.9994 / (1.0 + (-15.0 * (g - 0.5)).exp());
    let qa = 0.9879 / (1.0 + (-22.0 * (a - 0.8)).exp());
    qg * qa
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable_by(f64::total_cmp);
    let n = v.len();
    Some((v[(n - 1) / 2] + v[n / 2]) / 2.0)
}

fn quantil(mut v: Vec<f64>, q: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable_by(f64::total_cmp);
    Some(v[((v.len() - 1) as f64 * q).round() as usize])
}

fn energie_kacheln(r: &Raster, g: &[f32], gueltig: &[bool]) -> Vec<f64> {
    let w = r.breite as usize;
    let mut sum = vec![0.0f64; r.len()];
    let mut n = vec![0u64; r.len()];
    for y in 1..r.hoehe as usize - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if gueltig[i] && gueltig[i - 1] && gueltig[i + 1] && gueltig[i - w] && gueltig[i + w] {
                let l = g[i - 1] + g[i + 1] + g[i - w] + g[i + w] - 4.0 * g[i];
                let k = r.index(x as u32, y as u32);
                sum[k] += f64::from(l).powi(2);
                n[k] += 1;
            }
        }
    }
    sum.iter()
        .zip(n)
        .map(|(s, n)| s / n.max(1) as f64)
        .collect()
}

/// Motiv-/Hintergrundkacheln: Motiv = ≥ 50 % Motivpixel und vollständig gültig;
/// Hintergrund = vollständig gültig, ohne Motiv im 1-Kachel-Umkreis.
fn kacheln(r: &Raster, maske: &[u8], gueltig: &[bool]) -> (Vec<bool>, Vec<bool>) {
    let w = r.breite as usize;
    let mut zaehler = vec![0usize; r.len()];
    let mut ok = vec![0usize; r.len()];
    for (i, (m, g)) in maske.iter().zip(gueltig).enumerate() {
        let k = r.index((i % w) as u32, (i / w) as u32);
        zaehler[k] += usize::from(*m >= 128);
        ok[k] += usize::from(*g);
    }
    let flaeche = |k: usize| {
        let [_, _, a, b] = r.rechteck(k);
        (a * b) as usize
    };
    let motiv = (0..r.len())
        .map(|k| zaehler[k] * 2 >= flaeche(k) && ok[k] == flaeche(k))
        .collect();
    let (sp, ze) = (r.spalten as usize, r.zeilen as usize);
    let grund = (0..r.len())
        .map(|k| {
            let (kx, ky) = (k % sp, k / sp);
            ok[k] == flaeche(k)
                && (ky.saturating_sub(1)..=(ky + 1).min(ze - 1)).all(|yy| {
                    (kx.saturating_sub(1)..=(kx + 1).min(sp - 1))
                        .all(|xx| zaehler[yy * sp + xx] == 0)
                })
        })
        .collect();
    (motiv, grund)
}

/// K1 rauschbereinigt und Rauschböden (Median der Hintergrundkachel-Energien).
fn schaerfe(
    r: &Raster,
    gs: &[f32],
    gr: &[f32],
    gueltig: &[bool],
    motiv: &[bool],
    grund: &[bool],
) -> (Option<f64>, Option<f64>, Option<f64>) {
    let es = energie_kacheln(r, gs, gueltig);
    let er = energie_kacheln(r, gr, gueltig);
    let boden = |e: &[f64]| median((0..r.len()).filter(|&k| grund[k]).map(|k| e[k]).collect());
    let (ns, nr) = (boden(&es), boden(&er));
    let bereinigt = match (ns, nr) {
        (Some(ns), Some(nr)) => median(
            (0..r.len())
                .filter(|&k| motiv[k] && er[k] - nr > 0.0)
                .map(|k| (es[k] - ns).max(0.0) / (er[k] - nr))
                .collect(),
        ),
        _ => None,
    };
    (bereinigt, ns, nr)
}

struct Kanten {
    qabf: Option<f64>,
    echo_promille: Option<f64>,
    quelle: Vec<bool>,
}

/// Q^AF (Xydeas & Petrovic, Gewicht = Gradientenbetrag der Quelle) und Echo-Index.
fn kanten(r: &Raster, gs: &[f32], gr: &[f32], gueltig: &[bool], motiv: &[bool]) -> Kanten {
    let (w, h) = (r.breite as usize, r.hoehe as usize);
    let (sxs, sys) = sobel(gs, w, h);
    let (sxr, syr) = sobel(gr, w, h);
    let betrag =
        |x: &[f32], y: &[f32]| -> Vec<f32> { x.iter().zip(y).map(|(a, b)| a.hypot(*b)).collect() };
    let bs = betrag(&sxs, &sys);
    let br = betrag(&sxr, &syr);
    // Kantenschwelle aus der Quelle, für alle Verfahren derselben Position gleich.
    let tau = quantil(
        br.iter()
            .zip(gueltig)
            .filter(|(_, g)| **g)
            .step_by(7)
            .map(|(v, _)| f64::from(*v))
            .collect(),
        0.995,
    )
    .unwrap_or(0.0) as f32
        * 0.25;
    let winkel = |x: f32, y: f32| (y / x.abs().max(1e-12) * x.signum()).atan();
    let (mut qsum, mut wsum) = (0.0f64, 0.0f64);
    for i in 0..w * h {
        let k = r.index((i % w) as u32, (i / w) as u32);
        if motiv[k] && br[i] > 0.0 {
            let q = qaf(br[i], winkel(sxr[i], syr[i]), bs[i], winkel(sxs[i], sys[i]));
            qsum += q * f64::from(br[i]);
            wsum += f64::from(br[i]);
        }
    }
    let quelle: Vec<bool> = (0..w * h).map(|i| gueltig[i] && br[i] > tau).collect();
    let stapel: Vec<bool> = (0..w * h).map(|i| gueltig[i] && bs[i] > tau).collect();
    let nahe = dilatieren(&quelle, w, h, 2);
    let ks = stapel.iter().filter(|v| **v).count();
    let echo = stapel
        .iter()
        .zip(&nahe)
        .filter(|(s, n)| **s && !**n)
        .count();
    Kanten {
        qabf: (wsum > 0.0).then(|| qsum / wsum),
        echo_promille: (ks > 0).then(|| 1000.0 * echo as f64 / ks as f64),
        quelle,
    }
}

/// Lichthof-Index und Überschussfläche im Kantenband.
fn lichthof(
    r: &Raster,
    gs: &[f32],
    gr: &[f32],
    gueltig: &[bool],
    kante: &[bool],
    p: &Parameter,
) -> (Option<f64>, Option<f64>) {
    let (w, h) = (r.breite as usize, r.hoehe as usize);
    let band = dilatieren(kante, w, h, p.saum_radius as usize);
    let (mut ueber, mut flaeche_n, mut band_n) = (0.0f64, 0usize, 0usize);
    for i in (0..w * h).filter(|&i| band[i] && gueltig[i]) {
        let d = f64::from(gs[i] - gr[i]);
        ueber += d.max(0.0);
        flaeche_n += usize::from(d > f64::from(p.halo_toleranz));
        band_n += 1;
    }
    let (mut kontrast, mut kanten_n) = (0.0f64, 0usize);
    for y in 2..h - 2 {
        for x in (2..w - 2).filter(|&x| kante[y * w + x]) {
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for yy in y - 2..=y + 2 {
                for &v in &gr[yy * w + x - 2..=yy * w + x + 2] {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
            kontrast += f64::from(hi - lo);
            kanten_n += 1;
        }
    }
    (
        (band_n > 0 && kontrast > 0.0)
            .then(|| (ueber / band_n as f64) / (kontrast / kanten_n as f64)),
        (band_n > 0).then(|| 1000.0 * flaeche_n as f64 / band_n as f64),
    )
}

/// ΔE2000 je Motivkachel (Kachelmittel linear → Lab D65).
fn delta_e(
    r: &Raster,
    stapel: &Messbild,
    quelle: &Messbild,
    motiv: &[bool],
    srgb: bool,
) -> Vec<f64> {
    (0..r.len())
        .filter(|&k| motiv[k])
        .map(|k| {
            let [x, y, a, b] = r.rechteck(k);
            let (mut ms, mut mr) = ([0.0f64; 3], [0.0f64; 3]);
            for yy in y..y + b {
                for xx in x..x + a {
                    let (ps, pr) = (stapel.get_pixel(xx, yy), quelle.get_pixel(xx, yy));
                    for c in 0..3 {
                        ms[c] += kennlinie(f64::from(ps[c]) / 65535.0, srgb);
                        mr[c] += kennlinie(f64::from(pr[c]) / 65535.0, srgb);
                    }
                }
            }
            let n = f64::from(a * b);
            ciede2000(lab(mr.map(|v| v / n)), lab(ms.map(|v| v / n)))
        })
        .collect()
}

/// Anteil gültiger Pixel mit einem Kanal ≥ 99,5 % in %, im Motiv oder außerhalb.
fn lichter(bild: &Messbild, gueltig: &[bool], motiv: &[bool], im_motiv: bool) -> Option<f64> {
    let (mut n, mut z) = (0usize, 0usize);
    for (i, px) in bild.pixels().enumerate() {
        if gueltig[i] && motiv[i] == im_motiv {
            n += 1;
            z += usize::from(px.0[..3].iter().any(|v| *v >= 65207));
        }
    }
    (n > 0).then(|| 100.0 * z as f64 / n as f64)
}

/// Misst einen Stapel gegen das abgeschlossene Referenzkomposit.
pub fn messen(referenz: &Referenz, stapel: &Messbild, p: &Parameter) -> Ergebnis<Pruefzahlen> {
    let q = &referenz.quellen;
    let r = &q.raster;
    if stapel.dimensions() != (r.breite, r.hoehe) {
        return Err("Stapel und Referenz haben unterschiedliche Größen".into());
    }
    let maske = motivmaske(&referenz.komposit, p)?;
    let auswertung = auswerten(q, stapel, None, p, Maskierung::Extern(&maske))?;
    let gs = luminanz(stapel);
    let gr = luminanz(&referenz.komposit);
    let gueltig: Vec<bool> = stapel
        .pixels()
        .zip(referenz.komposit.pixels())
        .map(|(a, b)| a[3] == 65535 && b[3] == 65535)
        .collect();
    let motiv: Vec<bool> = maske
        .as_raw()
        .iter()
        .zip(&gueltig)
        .map(|(m, g)| *m >= 128 && *g)
        .collect();
    let (motivkachel, grundkachel) = kacheln(r, maske.as_raw(), &gueltig);
    let (bereinigt, ns, nr) = schaerfe(r, &gs, &gr, &gueltig, &motivkachel, &grundkachel);
    let k = kanten(r, &gs, &gr, &gueltig, &motivkachel);
    let (lichthof_index, lichthof_flaeche_promille) = lichthof(r, &gs, &gr, &gueltig, &k.quelle, p);
    let de = delta_e(
        r,
        stapel,
        &referenz.komposit,
        &motivkachel,
        p.pruefmetrik_srgb,
    );
    let rauschen = |e: Option<f64>| e.map(|e| (e / 20.0).sqrt());
    let z = &auswertung.zahlen;
    Ok(Pruefzahlen {
        qabf: k.qabf,
        median_verhaeltnis: z.median_verhaeltnis,
        median_verhaeltnis_rauschbereinigt: bereinigt,
        hintergrund_median_verhaeltnis: z.hintergrund_median_verhaeltnis,
        halo_promille: z.halo_promille,
        saum_promille: z.saum_promille,
        lichthof_index,
        lichthof_flaeche_promille,
        echo_promille: k.echo_promille,
        delta_e_mittel: (!de.is_empty()).then(|| de.iter().sum::<f64>() / de.len() as f64),
        delta_e_p95: quantil(de, 0.95),
        rauschen_sigma: rauschen(ns),
        rauschen_sigma_quelle: rauschen(nr),
        lichter_motiv_prozent: lichter(stapel, &gueltig, &motiv, true),
        lichter_hintergrund_prozent: lichter(stapel, &gueltig, &motiv, false),
        lichter_quelle_motiv_prozent: lichter(&referenz.komposit, &gueltig, &motiv, true),
        lichter_quelle_hintergrund_prozent: lichter(&referenz.komposit, &gueltig, &motiv, false),
        motivkacheln: motivkachel.iter().filter(|v| **v).count(),
        kantenpixel_quelle: k.quelle.iter().filter(|v| **v).count(),
        gueltig_prozent: 100.0 * gueltig.iter().filter(|v| **v).count() as f64
            / gueltig.len() as f64,
    })
}

/// 100-%-Fenster für den Seitenvergleich (Auswahl nach Lichthof, Detail und Tiefensprung im
/// erodierten Motivinneren, siehe `ausschnitte_anzahl`), bezogen auf
/// `stapel` im Rahmen der Referenz.
pub fn fenster(
    referenz: &Referenz,
    stapel: &Messbild,
    p: &Parameter,
    anzahl: usize,
) -> Ergebnis<Vec<(String, [u32; 4])>> {
    let maske = motivmaske(&referenz.komposit, p)?;
    let a = auswerten(
        &referenz.quellen,
        stapel,
        None,
        p,
        Maskierung::Extern(&maske),
    )?;
    Ok(crate::ausschnitte_anzahl(&referenz.quellen, &a, anzahl))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn farbmetrik_unterscheidet_srgb_und_rec709() {
        assert!((kennlinie(0.5, true) - 0.21404114048223255).abs() < 1e-12);
        assert_eq!(kennlinie(0.5, false), linearisieren(0.5));
        assert!((kennlinie(0.5, true) - kennlinie(0.5, false)).abs() > 0.01);
    }
    #[test]
    fn ciede2000_sharma_referenzpaare() {
        // Sharma, Wu & Dalal 2005, Tabelle 1, Paare 1 und 17.
        let d = ciede2000([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485]);
        assert!((d - 2.0425).abs() < 1e-4, "{d}");
        let d = ciede2000([50.0, 2.5, 0.0], [73.0, 25.0, -18.0]);
        assert!((d - 27.1492).abs() < 1e-4, "{d}");
        assert_eq!(ciede2000([40.0, 10.0, -5.0], [40.0, 10.0, -5.0]), 0.0);
    }

    #[test]
    fn lab_weiss_und_linearisierung() {
        let l = lab([1.0, 1.0, 1.0]);
        assert!((l[0] - 100.0).abs() < 1e-3 && l[1].abs() < 1e-2 && l[2].abs() < 1e-2);
        assert!((linearisieren(1.0) - 1.0).abs() < 1e-12);
        assert!((linearisieren(0.045) - 0.01).abs() < 1e-12);
    }

    fn szene(w: u32, h: u32, unschaerfe: f64, halo: f64) -> Messbild {
        // Heller Streifen vor Schwarz, Kante bei x = w/2 und Struktur im Streifen.
        Messbild::from_fn(w, h, |x, y| {
            let xf = f64::from(x) - f64::from(w) / 2.0;
            let rampe = 1.0 / (1.0 + (-xf / unschaerfe.max(0.3)).exp());
            let struktur = 0.5 + 0.4 * (f64::from(y) / 3.0).sin() * (f64::from(x) / 4.0).cos();
            let hof = if xf < 0.0 {
                halo * (xf / 15.0).exp()
            } else {
                0.0
            };
            let v = ((0.05 + 0.6 * rampe * struktur + hof).min(1.0) * 65535.0) as u16;
            Rgba([v, v, v, 65535])
        })
    }

    #[test]
    fn identischer_stapel_ist_perfekt_und_lichthof_wird_erkannt() {
        let p = Parameter {
            raster: 16,
            ..Parameter::default()
        };
        let scharf = szene(256, 256, 0.5, 0.0);
        let mut r = Referenz::neu(256, 256, &p).unwrap();
        r.hinzufuegen(&szene(256, 256, 6.0, 0.0)).unwrap();
        r.hinzufuegen(&scharf).unwrap();
        r.abschliessen();
        let komposit = r.komposit.clone();
        let gut = messen(&r, &komposit, &p).unwrap();
        assert!(gut.qabf.unwrap() > 0.9, "{gut:?}");
        assert!(gut.delta_e_mittel.unwrap() < 1e-6);
        assert_eq!(gut.echo_promille, Some(0.0));
        assert_eq!(gut.lichthof_index, Some(0.0));
        let hof = messen(&r, &szene(256, 256, 0.5, 0.15), &p).unwrap();
        assert!(hof.lichthof_index.unwrap() > 0.01, "{hof:?}");
        assert!(hof.lichthof_flaeche_promille.unwrap() > 0.0);
        let weich = messen(&r, &szene(256, 256, 3.0, 0.0), &p).unwrap();
        assert!(weich.qabf.unwrap() < gut.qabf.unwrap());
    }

    #[test]
    fn doppelkante_erhoeht_echo() {
        let p = Parameter {
            raster: 16,
            ..Parameter::default()
        };
        let scharf = szene(256, 256, 0.5, 0.0);
        let mut r = Referenz::neu(256, 256, &p).unwrap();
        r.hinzufuegen(&scharf).unwrap();
        r.hinzufuegen(&szene(256, 256, 5.0, 0.0)).unwrap();
        r.abschliessen();
        let mut echo = scharf.clone();
        for y in 0..256 {
            for x in 100..104 {
                echo.put_pixel(x, y, Rgba([40000, 40000, 40000, 65535]));
            }
        }
        let z = messen(&r, &echo, &p).unwrap();
        assert!(z.echo_promille.unwrap() > 10.0, "{z:?}");
    }
}
