//! Feinschärfe führt die groben Bänder und Basis; Burt/Kolczynski im feinsten Band.
//! Dieselben geglätteten Gewichte gelten für RGB.
use crate::{
    pipeline::{Fortschritt, Optionen, Stufe},
    pyramide::{self, Ebene},
    Bild, StaplerFehler,
};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{io::Read, time::Instant};

mod grundkorrektur;

fn lum(p: [f32; 3]) -> f64 {
    0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64
}
fn at(b: &Bild, x: isize, y: isize) -> [f32; 3] {
    b.rgb[y.clamp(0, b.hoehe as isize - 1) as usize * b.breite
        + x.clamp(0, b.breite as isize - 1) as usize]
}
fn energy(b: &Bild, x: usize, y: usize) -> f64 {
    let mut s = 0.0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            s += lum(at(b, x as isize + dx, y as isize + dy)).powi(2);
        }
    }
    s / 9.0
}
fn matching(a: &Bild, b: &Bild, x: usize, y: usize, sa: f64, sb: f64) -> f64 {
    if sa + sb < 1e-24 {
        return 1.0;
    }
    let mut s = 0.0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            s += lum(at(a, x as isize + dx, y as isize + dy))
                * lum(at(b, x as isize + dx, y as isize + dy));
        }
    }
    (2.0 * s / 9.0 / (sa + sb)).clamp(-1.0, 1.0)
}
#[derive(Clone, Copy, Default)]
struct Wahl {
    a: usize,
    b: usize,
    w: f64,
}
struct Kachel {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}
struct Ergebnis {
    k: Kachel,
    rgb: Vec<[f32; 3]>,
    index: Vec<usize>,
    konflikte: usize,
    waechter_ersetzungen: usize,
}
struct Kontext<'a> {
    quellen: &'a [Vec<Ebene>],
    level: usize,
    coarse: Option<(&'a [usize], &'a [f64], usize, usize)>,
    o: &'a Optionen,
    fein: &'a Bild,
    rang: &'a [[u8; 32]],
}
impl Kontext<'_> {
    fn erlaubt(&self, k: usize, x: usize, y: usize) -> bool {
        let scale = 1usize << self.level;
        let gx = (x * scale / 4).min(self.fein.breite - 1);
        let gy = (y * scale / 4).min(self.fein.hoehe - 1);
        let prior = self.fein.rgb[gy * self.fein.breite + gx][0] as usize;
        if self.level > 0 {
            return k == prior;
        }
        if k.abs_diff(prior) > self.o.parameter.k_ebene {
            return false;
        }
        let Some((idx, median, w, h)) = self.coarse else {
            return true;
        };
        let i = (y / 2).min(h - 1) * w + (x / 2).min(w - 1);
        k.abs_diff(idx[i]) <= self.o.parameter.k_ebene
            && (k as f64 - median[i]).abs() <= self.o.parameter.k_tiefe as f64
    }
    fn kachel(&self, k: Kachel, f: &dyn Fortschritt) -> Result<Ergebnis, StaplerFehler> {
        let e = &self.quellen[0][self.level];
        // RMS (1) + Mehrheit (1) + Gewichts-Gauß (1), alle im globalen Ebenenraster.
        let (x0, y0) = (k.x.saturating_sub(3), k.y.saturating_sub(3));
        let (w, h) = (
            (k.x + k.w + 3).min(e.breite) - x0,
            (k.y + k.h + 3).min(e.hoehe) - y0,
        );
        let bands = self
            .quellen
            .iter()
            .map(|p| p[self.level].fenster(x0, y0, w, h))
            .collect::<Result<Vec<_>, _>>()?;
        let n = bands.len();
        let sal: Vec<Vec<f64>> = bands
            .iter()
            .map(|b| (0..w * h).map(|i| energy(b, i % w, i / w)).collect())
            .collect();
        let mut raw = vec![0; w * h];
        let mut konflikte = 0;
        for (i, raw_value) in raw.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            let mut best = None;
            for a in 0..n {
                if !self.erlaubt(a, x + x0, y + y0) {
                    continue;
                }
                if best.is_none_or(|b| besser(a, b, i, &sal, &bands, self.rang)) {
                    best = Some(a);
                }
            }
            // Fenster können sich nach einem Tiefensprung widersprechen. Dann gilt
            // der lokale grobe Median; der Befund bleibt reproduzierbar.
            if best.is_none()
                && x + x0 >= k.x
                && x + x0 < k.x + k.w
                && y + y0 >= k.y
                && y + y0 < k.y + k.h
            {
                konflikte += 1;
            }
            *raw_value = best.unwrap_or_else(|| {
                let m = self.coarse.map_or((n - 1) as f64 / 2.0, |(_, m, cw, ch)| {
                    m[((y + y0) / 2).min(ch - 1) * cw + ((x + x0) / 2).min(cw - 1)]
                });
                naechster_median(m, i, &sal, &bands, self.rang)
            });
        }
        let mut choices = vec![Wahl::default(); w * h];
        let mut counts = vec![0usize; n];
        for i in 0..w * h {
            let (x, y) = (i % w, i / w);
            counts.fill(0);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let j = (y as isize + dy).clamp(0, h as isize - 1) as usize * w
                        + (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    counts[raw[j]] += 1;
                }
            }
            let mut a = raw[i];
            for b in 0..n {
                if self.erlaubt(b, x + x0, y + y0)
                    && (counts[b] > counts[a]
                        || (counts[b] == counts[a] && besser(b, a, i, &sal, &bands, self.rang)))
                {
                    a = b;
                }
            }
            let mut b = a;
            for c in 0..n {
                if c != a
                    && self.erlaubt(c, x + x0, y + y0)
                    && (b == a || besser(c, b, i, &sal, &bands, self.rang))
                {
                    b = c;
                }
            }
            let m = matching(&bands[a], &bands[b], x, y, sal[a][i], sal[b][i]);
            let weight = if a == b || m < self.o.parameter.alpha {
                1.0
            } else {
                0.5 + 0.5 * (1.0 - m) / (1.0 - self.o.parameter.alpha)
            };
            choices[i] = Wahl { a, b, w: weight };
        }
        let mut waechter_ersetzungen = 0;
        // Nur feinster Koeffizient; unveränderter Standardpfad ohne Zusatzarbeit.
        // Dilatation der Maximalsalienz im 3×3-Fenster (Energy selbst 3×3).
        // Kachelreserve 3 deckt Energie + Dilatation + Render-Gauß ab.
        if self.level == 0 && self.o.parameter.lichthof_waechter {
            if let Some((_, med, cw, ch)) = self.coarse {
                for i in 0..w * h {
                    let (x, y) = (i % w, i / w);
                    let median = med[((y + y0) / 2).min(ch - 1) * cw + ((x + x0) / 2).min(cw - 1)];
                    let chosen = choices[i].a;
                    let mut dilated = 0.0_f64;
                    for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                        for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                            for values in &sal {
                                dilated = dilated.max(values[yy * w + xx]);
                            }
                        }
                    }
                    if (chosen as f64 - median).abs() > self.o.parameter.k_tiefe as f64
                        && sal[chosen][i] < dilated
                    {
                        let source = median.round().clamp(0.0, (n - 1) as f64) as usize;
                        // Halo-Pixel werden für Rendernachbarn mitberechnet,
                        // der Zähler zählt jeden globalen Koeffizienten einmal.
                        if x + x0 >= k.x
                            && x + x0 < k.x + k.w
                            && y + y0 >= k.y
                            && y + y0 < k.y + k.h
                        {
                            waechter_ersetzungen += 1;
                        }
                        choices[i] = Wahl {
                            a: source,
                            b: source,
                            w: 1.0,
                        };
                    }
                }
            }
        }
        let mut result = render(
            &bands,
            &choices,
            k,
            [x0, y0],
            if self.level == 0 {
                self.o.parameter.grit_sigma
            } else {
                0.0
            },
            f,
        )?;
        result.konflikte = konflikte;
        result.waechter_ersetzungen = waechter_ersetzungen;
        Ok(result)
    }
}
fn render(
    bands: &[Bild],
    choices: &[Wahl],
    k: Kachel,
    ursprung: [usize; 2],
    grit_sigma: f64,
    f: &dyn Fortschritt,
) -> Result<Ergebnis, StaplerFehler> {
    let [x0, y0] = ursprung;
    let (w, h) = (bands[0].breite, bands[0].hoehe);
    let grit_aktiv = grit_sigma > 0.0;
    let mut rgb = Vec::with_capacity(k.w * k.h);
    let mut index = Vec::with_capacity(k.w * k.h);
    for yy in k.y..k.y + k.h {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        for xx in k.x..k.x + k.w {
            let (x, y) = (xx - x0, yy - y0);
            let i = y * w + x;
            let mut out = [0.0_f64; 3];
            for dy in -1_isize..=1 {
                for dx in -1_isize..=1 {
                    let j = (y as isize + dy).clamp(0, h as isize - 1) as usize * w
                        + (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    let q = choices[j];
                    let g = (if dx == 0 { 2.0 } else { 1.0 }) * (if dy == 0 { 2.0 } else { 1.0 })
                        / 16.0;
                    for (c, v) in out.iter_mut().enumerate() {
                        *v += g
                            * (q.w * bands[q.a].rgb[i][c] as f64
                                + (1.0 - q.w) * bands[q.b].rgb[i][c] as f64);
                    }
                }
            }
            let grit = if grit_aktiv { grit_sigma } else { 0.0 };
            rgb.push(out.map(|v| (v.signum() * (v.abs() - grit).max(0.0)) as f32));
            index.push(choices[i].a);
        }
    }
    Ok(Ergebnis {
        k,
        rgb,
        index,
        konflikte: 0,
        waechter_ersetzungen: 0,
    })
}
fn naechster_median(
    m: f64,
    i: usize,
    sal: &[Vec<f64>],
    bands: &[Bild],
    rang: &[[u8; 32]],
) -> usize {
    let n = bands.len();
    let mut nearest = 0;
    for candidate in 1..n {
        let d = (candidate as f64 - m).abs();
        let old = (nearest as f64 - m).abs();
        if d < old || (d == old && besser(candidate, nearest, i, sal, bands, rang)) {
            nearest = candidate;
        }
    }
    nearest
}
fn besser(
    a: usize,
    b: usize,
    i: usize,
    sal: &[Vec<f64>],
    bands: &[Bild],
    rang: &[[u8; 32]],
) -> bool {
    sal[a][i]
        .total_cmp(&sal[b][i])
        .then_with(|| {
            for c in 0..3 {
                let cmp = bands[a].rgb[i][c].total_cmp(&bands[b].rgb[i][c]);
                if !cmp.is_eq() {
                    return cmp;
                }
            }
            rang[a].cmp(&rang[b])
        })
        .is_gt()
}
/// Median der groben Indexkarte im 31×31-Fenster, gleitendes Histogramm.
fn median(src: &[usize], w: usize, h: usize, n: usize, r: usize) -> Vec<f64> {
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(h));
        let mut hist = vec![0usize; n];
        for yy in y0..y1 {
            for x in 0..(r + 1).min(w) {
                hist[src[yy * w + x]] += 1;
            }
        }
        for x in 0..w {
            let count = (y1 - y0) * ((x + r + 1).min(w) - x.saturating_sub(r));
            let mut sum = 0;
            let mut lower = None;
            for (k, c) in hist.iter().enumerate() {
                sum += c;
                if sum > (count - 1) / 2 && lower.is_none() {
                    lower = Some(k);
                }
                if sum > count / 2 {
                    out[y * w + x] = (lower.unwrap_or(k) + k) as f64 / 2.0;
                    break;
                }
            }
            if x >= r {
                for yy in y0..y1 {
                    hist[src[yy * w + x - r]] -= 1;
                }
            }
            if x + r + 1 < w {
                for yy in y0..y1 {
                    hist[src[yy * w + x + r + 1]] += 1;
                }
            }
        }
    }
    out
}
/// Summenbild der feinsten Laplace-Energie. Die Grundhelligkeit der
/// groben Ebenen entscheidet nicht über die zulässige Quelle.
fn feinenergie(
    p: &[Ebene],
    w: usize,
    h: usize,
    f: &dyn Fortschritt,
) -> Result<(Vec<f64>, [u8; 32]), StaplerFehler> {
    let e = &p[0];
    let mut hash = Sha256::new();
    let mut integral = vec![0.0_f64; (w + 1) * (h + 1)];
    for y in 0..h {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let band = p[0].fenster(0, y * 4, e.breite, 4.min(e.hoehe - y * 4))?;
        let mut row = 0.0;
        for x in 0..w {
            let mut score = 0.0;
            for yy in 0..band.hoehe {
                for xx in x * 4..((x + 1) * 4).min(e.breite) {
                    score += lum(band.rgb[yy * e.breite + xx]).powi(2);
                }
            }
            row += score;
            integral[(y + 1) * (w + 1) + x + 1] = integral[y * (w + 1) + x + 1] + row;
        }
    }
    // Ebenendateien sind exakt dieselben Little-Endian-f32-Bytes, die bisher
    // kanalweise neu kodiert wurden. Große Digest-Blöcke erhalten den Rang bitgleich.
    let mut bytes = vec![0_u8; 1024 * 1024];
    for e in [
        &p[0],
        p.last()
            .ok_or_else(|| crate::profil::fehler("Leere Pyramide"))?,
    ] {
        let mut file = std::fs::File::open(&e.pfad)?;
        loop {
            if f.abgebrochen() {
                return Err(StaplerFehler::Abgebrochen);
            }
            let n = file.read(&mut bytes)?;
            if n == 0 {
                break;
            }
            hash.update(&bytes[..n]);
        }
    }
    let rank = hash.finalize().into();
    Ok((integral, rank))
}
/// Gauß-Grundhelligkeit im Viertelraster, aus den gespeicherten Bändern
/// rekonstruiert. Keine erneute Entwicklung und kein Zugriff auf Originaldateien.
fn grundlicht(p: &[Ebene]) -> Result<Vec<f64>, StaplerFehler> {
    let mut b = p
        .last()
        .ok_or_else(|| crate::profil::fehler("Leere Pyramide"))?
        .lesen()?;
    for l in (2..p.len().saturating_sub(1)).rev() {
        let mut band = p[l].lesen()?;
        band.rgb
            .par_chunks_mut(band.breite)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, pixel) in row.iter_mut().enumerate() {
                    let up = pyramide::expand(&b, x, y);
                    for c in 0..3 {
                        pixel[c] += up[c];
                    }
                }
            });
        b = band;
    }
    for _ in p.len()..3 {
        b = pyramide::halb(&b);
    }
    Ok(b.rgb.into_iter().map(lum).collect())
}
/// Regionsentscheidung aus der feinsten Laplace-Energie. Im Viertelraster
/// trägt ein Fenster mit ceil(tiefe_radius/4) Radius scharfe Textur in
/// dunkle Spalten und den Randbereich (Standard: 9×9 Zellen, etwa 36 px).
/// Kein Helligkeitsmaximum der Basis darf diese Entscheidung überschreiben.
struct Feinvorgabe {
    sicher: Vec<bool>,
    index: Bild,
    rang: Vec<[u8; 32]>,
    hell: f64,
    rauschen: Vec<f64>,
    grundpegel: Vec<f64>,
}
fn feinprior(
    quellen: &[Vec<Ebene>],
    radius: usize,
    texturschutz: bool,
    f: &dyn Fortschritt,
) -> Result<Feinvorgabe, StaplerFehler> {
    let e = &quellen[0][0];
    let (w, h) = (e.breite.div_ceil(4), e.hoehe.div_ceil(4));
    let mut best = vec![-1.0_f64; w * h];
    let mut out = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.0; 3]; w * h],
    };
    let mut ranks = Vec::new();
    let mut rauschvarianzen = Vec::new();
    let mut licht = Vec::new();
    let mut hell = 0.0_f64;
    let mut sicher = vec![false; w * h];
    let mut signal = vec![0.0_f64; w * h];
    let mut textur = vec![false; w * h];
    let mut texturquellen = Vec::new();
    let mut grundpegel = Vec::new();
    let mut kontrast = 1e-16_f64;
    // Je Quelle unabhängige Summenbilder und Inhaltsränge. Die spätere
    // Reduktion bleibt in Aufnahmefolge, inklusive aller Gleichstandsregeln.
    let energien = quellen
        .par_iter()
        .map(|p| feinenergie(p, w, h, f))
        .collect::<Result<Vec<_>, _>>()?;
    for (k, (p, (integral, rank))) in quellen.iter().zip(energien).enumerate() {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        ranks.push(rank);
        let l = grundlicht(p)?;
        let mut sortiert = l.clone();
        let q99 = sortiert.len() * 99 / 100;
        let q20 = sortiert.len() / 5;
        hell = hell.max(*sortiert.select_nth_unstable_by(q99, f64::total_cmp).1);
        grundpegel.push(*sortiert.select_nth_unstable_by(q20, f64::total_cmp).1);
        licht.push(l);
        // 4×4-Hochpassenergie: unteres Quintil als robuste Schätzung der
        // Hintergrundvarianz. Eine relative Kontrastgrenze verwirft auch bei
        // rauschfreien Quellen die schwachen Kanten großer Unschärfescheiben.
        let mut zellen: Vec<f64> = (0..h)
            .flat_map(|y| {
                let integral = &integral;
                (0..w).map(move |x| {
                    (integral[(y + 1) * (w + 1) + x + 1]
                        - integral[y * (w + 1) + x + 1]
                        - integral[(y + 1) * (w + 1) + x]
                        + integral[y * (w + 1) + x])
                        .max(0.0)
                        / 16.0
                })
            })
            .collect();
        let energie = zellen.clone();
        let mut quotienten: Vec<_> = zellen
            .iter()
            .zip(&licht[k])
            .map(|(e, l)| e / l.max(1e-4))
            .collect();
        let q20 = quotienten.len() / 5;
        let schrotrauschen = *quotienten.select_nth_unstable_by(q20, f64::total_cmp).1;
        let q20 = zellen.len() / 5;
        let q99 = zellen.len() * 99 / 100;
        let rauschen = *zellen.select_nth_unstable_by(q20, f64::total_cmp).1;
        rauschvarianzen.push(rauschen);
        kontrast = kontrast.max(*zellen.select_nth_unstable_by(q99, f64::total_cmp).1 * 0.001);
        // Schwache echte Textur kann unter dem globalen Kontrastquantil
        // liegen. Sie bleibt geschützt, wenn irgendeine Quelle über dem
        // Rauschen liegt und ihr feinstes Band gegenüber dem nächsten Band
        // trägt. Glatte Defokussäume haben überwiegend gröbere Energie.
        // Der Helligkeitsquotient kann echtes Detail im Rauschboden
        // mitzählen; hier gilt deshalb der direkte Varianzschätzer.
        let grob = p.get(1).map(Ebene::lesen).transpose()?;
        let mut quelltextur = vec![false; w * h];
        for (i, valid) in quelltextur.iter_mut().enumerate() {
            let coarse = grob.as_ref().map_or(0.0, |b| {
                let (x, y) = (i % w * 2, i / w * 2);
                let mut sum = 0.0;
                for yy in y..(y + 2).min(b.hoehe) {
                    for xx in x..(x + 2).min(b.breite) {
                        sum += lum(b.rgb[yy * b.breite + xx]).powi(2);
                    }
                }
                sum / 4.0
            });
            *valid =
                texturschutz && energie[i] > 9.0 * rauschen && energie[i] > 0.2 * coarse.max(1e-16);
        }
        for y in 0..h {
            for x in 0..w {
                let (x0, y0) = (
                    x.saturating_sub(radius.div_ceil(4)),
                    y.saturating_sub(radius.div_ceil(4)),
                );
                let (x1, y1) = (
                    (x + radius.div_ceil(4) + 1).min(w),
                    (y + radius.div_ceil(4) + 1).min(h),
                );
                let v = integral[y1 * (w + 1) + x1]
                    - integral[y0 * (w + 1) + x1]
                    - integral[y1 * (w + 1) + x0]
                    + integral[y0 * (w + 1) + x0];
                let i = y * w + x;
                // Inhaltsrang macht Gleichstände unabhängig von der Aufnahmefolge.
                let old = out.rgb[i][0] as usize;
                if v > best[i] || (v == best[i] && rank > ranks[old]) {
                    best[i] = v;
                    out.rgb[i] = [k as f32; 3];
                    signal[i] = energie[i];
                    sicher[i] =
                        signal[i] > 9.0 * rauschen.max(schrotrauschen * licht[k][i].max(1e-4));
                }
            }
        }
        texturquellen.push(quelltextur);
    }
    // Die grobe Karte schützt angeschlossene Feintextur aus allen Quellen.
    // Helligkeitskonsistenz allein im Viertelraster verwarf reale Motivtextur;
    // der Widerspruch zum dunklen Schärfezeugen wird deshalb erst pixelweise
    // im Renderer beurteilt.
    for i in 0..w * h {
        textur[i] = texturquellen.iter().any(|t| t[i]);
    }
    let mut verbunden = vec![false; w * h];
    let mut anschluss = std::collections::VecDeque::new();
    for i in 0..w * h {
        let k = out.rgb[i][0] as usize;
        if (sicher[i] && signal[i] > kontrast)
            || (textur[i] && licht[k][i] > grundpegel[k] + 3.0 * rauschvarianzen[k].sqrt())
        {
            verbunden[i] = true;
            anschluss.push_back(i);
        }
    }
    while let Some(i) = anschluss.pop_front() {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let (x, y) = (i % w, i / w);
        for j in [
            y * w + x.saturating_sub(1),
            y * w + (x + 1).min(w - 1),
            y.saturating_sub(1) * w + x,
            (y + 1).min(h - 1) * w + x,
        ] {
            if !verbunden[j] && textur[j] {
                verbunden[j] = true;
                anschluss.push_back(j);
            }
        }
    }
    for i in 0..w * h {
        textur[i] &= verbunden[i];
    }
    let original = out.rgb.clone();
    // Mehrquellen-Breitensuche: unsichere Pixel übernehmen die Wahl des
    // nächsten sicheren Nachbarn (Manhattan-Distanz im Viertelraster).
    // Feste Rasterfolge und Inhaltsrang erhalten den Umkehrdeterminismus.
    let mut queue = std::collections::VecDeque::new();
    for (i, valid) in sicher.iter_mut().enumerate() {
        *valid = (*valid && signal[i] > kontrast) || textur[i];
        if *valid {
            queue.push_back(i);
        }
    }
    let lokal_sicher = sicher.clone();
    if queue.is_empty() {
        // Ohne irgendeine sichere Stütze gibt es keine Tiefe zu interpolieren.
        // Dann bleibt die rauschärmste ganze Quelle erhalten, Gleichstand per
        // Inhaltsrang. Kein lokales Rauschmaximum erzeugt eine Scheinstruktur.
        let k = (0..quellen.len())
            .min_by(|&a, &b| {
                rauschvarianzen[a]
                    .total_cmp(&rauschvarianzen[b])
                    .then_with(|| ranks[b].cmp(&ranks[a]))
            })
            .unwrap_or(0);
        out.rgb.fill([k as f32, 0.0, 0.0]);
        return Ok(Feinvorgabe {
            sicher: lokal_sicher,
            index: out,
            rang: ranks,
            hell,
            rauschen: rauschvarianzen,
            grundpegel,
        });
    }
    while let Some(i) = queue.pop_front() {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let (x, y) = (i % w, i / w);
        for (xx, yy) in [
            (x.saturating_sub(1), y),
            ((x + 1).min(w - 1), y),
            (x, y.saturating_sub(1)),
            (x, (y + 1).min(h - 1)),
        ] {
            let j = yy * w + xx;
            if !sicher[j] {
                sicher[j] = true;
                out.rgb[j] = out.rgb[i];
                queue.push_back(j);
            }
        }
    }
    for i in 0..w * h {
        let k = (0..quellen.len())
            .min_by(|&a, &b| {
                licht[a][i]
                    .total_cmp(&licht[b][i])
                    .then_with(|| ranks[b].cmp(&ranks[a]))
            })
            .unwrap_or(0);
        let prior = out.rgb[i][0] as usize;
        let background = if licht[prior][i] - licht[k][i] > 3.0 * rauschvarianzen[prior].sqrt() {
            k
        } else {
            prior
        };
        // Die Pyramidenfusion behält überall das Grundkomposit. Nur die spätere direkte
        // Hintergrundübernahme verwendet den interpolierten, ggf. korrigierten Index.
        out.rgb[i][0] = original[i][0];
        let x = i % w;
        let y = i / w;
        // Das feinste Laplaceband trägt die Filterstütze über die reale
        // Kante hinaus. Zwei Viertelzellen Sicherheitsabstand vermeiden,
        // dass diese Filterantwort als Motivdetail im Hintergrund gilt.
        // Bestätigte feine Textur braucht diese Erosion nicht: sie darf
        // auch am Motivrand nicht durch ein dunkleres Quellpixel verschwinden.
        let innen_sicher = (y.saturating_sub(2)..=(y + 2).min(h - 1)).all(|yy| {
            (x.saturating_sub(2)..=(x + 2).min(w - 1)).all(|xx| lokal_sicher[yy * w + xx])
        });
        out.rgb[i][1] = if innen_sicher || textur[i] || licht[k][i] >= 0.25 * hell {
            0.0
        } else {
            1.0
        };
        out.rgb[i][2] = background as f32;
    }
    Ok(Feinvorgabe {
        sicher: lokal_sicher,
        index: out,
        rang: ranks,
        hell,
        rauschen: rauschvarianzen,
        grundpegel,
    })
}

/// Diagnose im Viertelraster: Rot = lokal unsicher, Grün = direkte
/// Hintergrundkorrektur, Blau = gewählte Quellenposition (unnormiert).
/// Erwartet dieselben geprüften, ausgerichteten Pyramiden wie `fusion`.
/// `texturschutz = false` liefert die Maske ohne Texturschutz für Vergleiche.
pub fn unsicherheitskarte(
    quellen: &[Vec<Ebene>],
    radius: usize,
    texturschutz: bool,
    f: &dyn Fortschritt,
) -> Result<Bild, StaplerFehler> {
    quellen_pruefen(quellen)?;
    if radius > 127 {
        return Err(crate::profil::fehler("Ungültiger Diagnoseradius"));
    }
    let prior = feinprior(quellen, radius, texturschutz, f)?;
    let mut out = prior.index;
    for (i, p) in out.rgb.iter_mut().enumerate() {
        *p = [if prior.sicher[i] { 0.0 } else { 1.0 }, p[1], p[0]];
    }
    Ok(out)
}

/// Separable gleitende Boxmittel: O(n), keine r²-Fenstersuche.
/// An den Bildrändern wird durch die tatsächlich vorhandene Stütze geteilt.
pub(crate) fn boxmittel(
    src: &[f32],
    w: usize,
    h: usize,
    r: usize,
    f: &dyn Fortschritt,
) -> Result<Vec<f32>, StaplerFehler> {
    let mut tmp = vec![0.0; src.len()];
    for y in 0..h {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let row = &src[y * w..(y + 1) * w];
        let mut sum: f64 = row[..(r + 1).min(w)].iter().map(|v| *v as f64).sum();
        for x in 0..w {
            tmp[y * w + x] = (sum / ((x + r + 1).min(w) - x.saturating_sub(r)) as f64) as f32;
            if x >= r {
                sum -= row[x - r] as f64;
            }
            if x + r + 1 < w {
                sum += row[x + r + 1] as f64;
            }
        }
    }
    let mut out = vec![0.0; src.len()];
    let mut sums = vec![0.0_f64; w];
    for row in tmp.chunks(w).take((r + 1).min(h)) {
        for (s, v) in sums.iter_mut().zip(row) {
            *s += *v as f64;
        }
    }
    for y in 0..h {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let count = ((y + r + 1).min(h) - y.saturating_sub(r)) as f64;
        for x in 0..w {
            out[y * w + x] = (sums[x] / count) as f32;
            if y >= r {
                sums[x] -= tmp[(y - r) * w + x] as f64;
            }
            if y + r + 1 < h {
                sums[x] += tmp[(y + r + 1) * w + x] as f64;
            }
        }
    }
    Ok(out)
}
/// Lokales lineares Modell q = a I + b (Guided-Filter-Prinzip).
/// I ist die Luminanz des Grundkomposits, auf p99 normiert; epsilon = 0,01².
/// Radius 4 überdeckt die Viertelzellen, ohne einen breiten Saum einzuführen.
/// Die Koeffizienten werden nochmals gemittelt; es bleibt kein harter
/// Zellschalter an der Anwendung. Dieselbe skalare Karte gilt für alle Farben.
fn korrekturgewichte<const N: usize>(
    bild: &Bild,
    inputs: [&[f32]; N],
    hell: f64,
    f: &dyn Fortschritt,
) -> Result<[Vec<f32>; N], StaplerFehler> {
    guided(bild, inputs, hell, 4, f)
}
/// Gemeinsamer Guided Filter für Hintergrundkorrektur und Tiefendiagnose.
pub(crate) fn guided<const N: usize>(
    bild: &Bild,
    inputs: [&[f32]; N],
    hell: f64,
    radius: usize,
    f: &dyn Fortschritt,
) -> Result<[Vec<f32>; N], StaplerFehler> {
    let (w, h) = (bild.breite, bild.hoehe);
    let guide: Vec<f32> = bild
        .rgb
        .iter()
        .map(|p| (lum(*p) / hell.max(1e-6)) as f32)
        .collect();
    let mi = boxmittel(&guide, w, h, radius, f)?;
    let ii: Vec<_> = guide.iter().map(|v| v * v).collect();
    let corr_i = boxmittel(&ii, w, h, radius, f)?;
    drop(ii);
    let mut result = Vec::with_capacity(N);
    for input in inputs {
        let mp = boxmittel(input, w, h, radius, f)?;
        let ip: Vec<_> = guide.iter().zip(input).map(|(i, p)| i * p).collect();
        let corr_ip = boxmittel(&ip, w, h, radius, f)?;
        let mut a = vec![0.0; w * h];
        let mut b = vec![0.0; w * h];
        for i in 0..w * h {
            a[i] = (corr_ip[i] - mi[i] * mp[i]) / ((corr_i[i] - mi[i] * mi[i]).max(0.0) + 0.0001);
            b[i] = mp[i] - a[i] * mi[i];
        }
        drop((mp, ip, corr_ip));
        let ma = boxmittel(&a, w, h, radius, f)?;
        drop(a);
        let mb = boxmittel(&b, w, h, radius, f)?;
        result.push(
            (0..w * h)
                .map(|i| (ma[i] * guide[i] + mb[i]).clamp(0.0, 1.0))
                .collect(),
        );
    }
    result
        .try_into()
        .map_err(|_| crate::profil::fehler("Falsche Anzahl Filterkarten"))
}
/// Dunkler Quellzeuge allein trennt Hintergrund und dunkle Motivtäler nicht.
/// Die Zusatzkorrektur braucht einen Anschluss an den äußeren Bildhintergrund.
/// Viertelraster für die Topologie, bilineare Anwendung verhindert Zellschalter.
fn hintergrund_anschluss(
    b: &Bild,
    energie: &[f32],
    noise: &[f32],
    hell: f64,
    f: &dyn Fortschritt,
) -> Result<Vec<f32>, StaplerFehler> {
    let (w, h) = (b.breite.div_ceil(4), b.hoehe.div_ceil(4));
    let mut kandidat = vec![false; w * h];
    for y in 0..h {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        for x in 0..w {
            let mut e = 0.0_f64;
            let mut n = 0.0_f64;
            let mut dunkel = true;
            for yy in y * 4..((y + 1) * 4).min(b.hoehe) {
                for xx in x * 4..((x + 1) * 4).min(b.breite) {
                    let i = yy * b.breite + xx;
                    dunkel &= lum(b.rgb[i]) < 0.04 * hell;
                    e += energie[i] as f64;
                    n += noise[i] as f64;
                }
            }
            kandidat[y * w + x] = dunkel && e <= 9.0 * n.max(1e-14);
        }
    }
    let mut verbunden = vec![false; w * h];
    let mut queue = std::collections::VecDeque::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if (x == 0 || y == 0 || x + 1 == w || y + 1 == h) && kandidat[i] {
                verbunden[i] = true;
                queue.push_back(i);
            }
        }
    }
    while let Some(i) = queue.pop_front() {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let (x, y) = (i % w, i / w);
        for j in [
            y * w + x.saturating_sub(1),
            y * w + (x + 1).min(w - 1),
            y.saturating_sub(1) * w + x,
            (y + 1).min(h - 1) * w + x,
        ] {
            if kandidat[j] && !verbunden[j] {
                verbunden[j] = true;
                queue.push_back(j);
            }
        }
    }
    Ok((0..b.rgb.len())
        .into_par_iter()
        .map(|i| {
            let x = ((i % b.breite) as f64 + 0.5) / 4.0 - 0.5;
            let y = ((i / b.breite) as f64 + 0.5) / 4.0 - 0.5;
            let x = x.clamp(0.0, (w - 1) as f64);
            let y = y.clamp(0.0, (h - 1) as f64);
            let (x0, y0) = (x.floor() as usize, y.floor() as usize);
            let (tx, ty) = (x - x0 as f64, y - y0 as f64);
            let v = |xx, yy| if verbunden[yy * w + xx] { 1.0 } else { 0.0 };
            ((1.0 - ty) * ((1.0 - tx) * v(x0, y0) + tx * v((x0 + 1).min(w - 1), y0))
                + ty * ((1.0 - tx) * v(x0, (y0 + 1).min(h - 1))
                    + tx * v((x0 + 1).min(w - 1), (y0 + 1).min(h - 1)))) as f32
        })
        .collect())
}

fn hintergrund_rendern(
    bild: &mut Bild,
    prior: &Bild,
    hell: f64,
    rauschmodell: (&[f64], &[f64]),
    optionen: &Optionen,
    quellen: &[Vec<Ebene>],
    f: &dyn Fortschritt,
) -> Result<Vec<bool>, StaplerFehler> {
    if !optionen.parameter.kontur_korrektur {
        return grundkorrektur::rendern(
            bild,
            prior,
            hell,
            rauschmodell.0,
            optionen.parameter.hintergrund_schutz,
            quellen,
            f,
        );
    }
    let staerke = optionen.parameter.hintergrund_schutz;
    if staerke == 0.0 || !prior.rgb.iter().any(|v| v[1] > 0.0) {
        return Ok(vec![false; bild.rgb.len()]);
    }
    let (rauschen, pegel) = rauschmodell;
    let phase = Instant::now();
    crate::messung::bild("komposit", bild)?;
    let original = bild.rgb.clone();
    let mut zeugenenergie = vec![0.0_f32; bild.rgb.len()];
    let mut quellenergie = vec![0.0_f32; bild.rgb.len()];
    let mut quellrauschen = vec![0.0_f32; bild.rgb.len()];
    let mut nachbar = vec![[0.0; 3]; bild.rgb.len()];
    let mut nachbarenergie = vec![0.0_f32; bild.rgb.len()];
    let mut gewaehlt = vec![false; bild.rgb.len()];
    for (k, p) in quellen.iter().enumerate() {
        let mut source = p
            .last()
            .ok_or_else(|| crate::profil::fehler("Leere Pyramide"))?
            .lesen()?;
        let grob = p.get(1).map(Ebene::lesen).transpose()?;
        for level in (1..p.len() - 1).rev() {
            if f.abgebrochen() {
                return Err(StaplerFehler::Abgebrochen);
            }
            let mut band = p[level].lesen()?;
            band.rgb
                .par_chunks_mut(band.breite)
                .enumerate()
                .for_each(|(y, row)| {
                    for (x, pixel) in row.iter_mut().enumerate() {
                        let up = pyramide::expand(&source, x, y);
                        for (v, u) in pixel.iter_mut().zip(up) {
                            *v += u;
                        }
                    }
                });
            source = band;
        }
        let feinband = if p.len() > 1 {
            Some(p[0].lesen()?)
        } else {
            None
        };
        let breite = bild.breite;
        bild.rgb
            .par_chunks_mut(breite)
            .zip(quellrauschen.par_chunks_mut(breite))
            .zip(zeugenenergie.par_chunks_mut(breite))
            .zip(gewaehlt.par_chunks_mut(breite))
            .zip(quellenergie.par_chunks_mut(breite))
            .zip(nachbar.par_chunks_mut(breite))
            .zip(nachbarenergie.par_chunks_mut(breite))
            .enumerate()
            .try_for_each(
                |(y, ((((((row, noise), energie), gewaehlt), textur), zeuge), zeugenenergie))| -> Result<(), StaplerFehler> {
                    if f.abgebrochen() {
                        return Err(StaplerFehler::Abgebrochen);
                    }
                    for x in 0..breite {
                        let i = y * bild.breite + x;
                        let pixel = if let Some(band) = &feinband {
                            let up = pyramide::expand(&source, x, y);
                            std::array::from_fn(|c| band.rgb[i][c] + up[c])
                        } else {
                            source.rgb[i]
                        };
                        let q = prior.rgb[(y/4).min(prior.hoehe-1)*prior.breite+(x/4).min(prior.breite-1)];
                        if q[0] as usize == k {
                            zeuge[x] = pixel;
                            zeugenenergie[x] = feinband.as_ref().map_or(0.0, |b| energy(b,x,y) as f32);
                        }
                        if let Some(band) = &feinband {
                            let fein = lum(band.rgb[i]).powi(2);
                            let grob = grob.as_ref().map_or(0.0, |b| {
                                lum(b.rgb[(y / 2).min(b.hoehe - 1) * b.breite
                                    + (x / 2).min(b.breite - 1)])
                                .powi(2)
                            });
                            let noise = rauschen[k] * (lum(pixel) / pegel[k].max(1e-4)).max(1.0);
                            if fein > 0.2 * grob && fein > 9.0 * noise {
                                textur[x] = textur[x].max((fein - 9.0 * noise).max(0.0) as f32);
                            }
                        }
                        let cmp = lum(pixel)
                            .total_cmp(&lum(row[x]))
                            .then_with(|| pixel[0].total_cmp(&row[x][0]))
                            .then_with(|| pixel[1].total_cmp(&row[x][1]))
                            .then_with(|| pixel[2].total_cmp(&row[x][2]));
                        if !gewaehlt[x] || cmp.is_lt() {
                            row[x] = pixel;
                            gewaehlt[x] = true;
                            energie[x] = feinband
                                .as_ref()
                                .map_or(0.0, |band| energy(band, x, y) as f32);
                            noise[x] = rauschen[k] as f32;
                        }
                    }
                    Ok(())
                },
            )?;
        if std::env::var_os("FOKUS_FUSION_DIAGNOSE").is_some() {
            let mut diagnose = if let Some(band) = &feinband {
                band.clone()
            } else {
                source.clone()
            };
            if feinband.is_some() {
                diagnose
                    .rgb
                    .par_chunks_mut(breite)
                    .enumerate()
                    .for_each(|(y, row)| {
                        for (x, pixel) in row.iter_mut().enumerate() {
                            let up = pyramide::expand(&source, x, y);
                            for c in 0..3 {
                                pixel[c] += up[c];
                            }
                        }
                    });
            }
            crate::messung::bild(&format!("quelle-{k:02}"), &diagnose)?;
        }
    }
    crate::messung::zeit("Hintergrund_Quellen", phase);
    crate::messung::bild("dunkel", bild)?;
    let phase = Instant::now();
    // Die dunkelste ausgerichtete Quelle ist der Hintergrundzeuge. Der
    // Regionszeuge der Standardkorrektur konnte im Saum auf die stark defokussierte
    // letzte Quelle wechseln und die Korrektur fälschlich verbieten.
    // Motivdetail muss in einer echten Quelle oberhalb des mit der Helligkeit
    // skalierten Rauschens liegen und feinere als grobe Bandenergie tragen.
    // Komposit-Ringing ist kein unabhängiger Detailbeleg. Der Faktor 10 lässt
    // den gemessenen dunklen Übergang korrigieren und erhält im Regressionstest
    // helle sowie schwache einzelne Haare oberhalb von 95 % Kontrast.
    // Die Standardkorrektur bleibt außerhalb eines durch den dunklen Quellzeugen
    // belegten Hintergrunds unverändert. Eine frühere Fassung des Konturbelegs
    // korrigierte auch dunkle Motivflächen und verlor an echten Reihen an Qualität,
    // obwohl die synthetischen Tests bestanden.
    let originalbild = Bild {
        breite: bild.breite,
        hoehe: bild.hoehe,
        rgb: original.clone(),
    };
    let half = pyramide::halb(&originalbild);
    let mut band = originalbild;
    band.rgb
        .par_chunks_mut(bild.breite)
        .enumerate()
        .try_for_each(|(y, row)| -> Result<(), StaplerFehler> {
            if f.abgebrochen() {
                return Err(StaplerFehler::Abgebrochen);
            }
            for (x, pixel) in row.iter_mut().enumerate() {
                let up = pyramide::expand(&half, x, y);
                for c in 0..3 {
                    pixel[c] -= up[c];
                }
            }
            Ok(())
        })?;
    drop(half);
    let quellenergie = boxmittel(&quellenergie, bild.breite, bild.hoehe, 1, f)?;
    crate::messung::karte("quellenergie", &quellenergie, bild.breite, bild.hoehe)?;
    crate::messung::karte("zeugenenergie", &zeugenenergie, bild.breite, bild.hoehe)?;
    crate::messung::karte("quellrauschen", &quellrauschen, bild.breite, bild.hoehe)?;
    let anschluss = hintergrund_anschluss(bild, &zeugenenergie, &quellrauschen, hell, f)?;
    crate::messung::karte("anschluss", &anschluss, bild.breite, bild.hoehe)?;
    // Nur ein belegter falscher Regionszeuge löst die Zusatzkorrektur aus:
    // heller als das Komposit, zugleich ohne Feinenergie über dem lokalen
    // Rauschmodell. Die Stütze umfasst Schärfewahl plus beide Filterradien.
    // Dunkler Hintergrund allein darf unveränderte Kanten der Standardkorrektur nicht ersetzen.
    let mut widerspruch = vec![0.0_f32; original.len()];
    let mut detailfreigabe = vec![0.0_f32; original.len()];
    widerspruch
        .par_iter_mut()
        .zip(detailfreigabe.par_iter_mut())
        .enumerate()
        .for_each(|(i, (value, detail))| {
            let (x, y) = (i % bild.breite, i / bild.breite);
            let q = prior.rgb
                [(y / 4).min(prior.hoehe - 1) * prior.breite + (x / 4).min(prior.breite - 1)];
            let k = q[0] as usize;
            let noise = (rauschen[k] * (lum(nachbar[i]) / pegel[k].max(1e-4)).max(1.0)).max(1e-14);
            // Überzeugende echte Feinenergie bleibt auch nach dem Filter
            // geschützt. Ein bloß benachbarter Saumbeleg darf sie nicht auswaschen.
            *detail =
                (1.0 - ((nachbarenergie[i] as f64 / noise - 3.0) / 3.0).clamp(0.0, 1.0)) as f32;
            let ueberschuss = lum(original[i]) - lum(bild.rgb[i]);
            if anschluss[i] > 0.0
                && ueberschuss > 3.0 * (quellrauschen[i] as f64).max(1e-14).sqrt()
                && nachbarenergie[i] as f64 <= 9.0 * noise
            {
                let sigma = noise.sqrt();
                *value = ((lum(nachbar[i]) - lum(original[i]) - 3.0 * sigma) / (3.0 * sigma))
                    .clamp(0.0, 1.0) as f32;
            }
        });
    crate::messung::karte("detailfreigabe", &detailfreigabe, bild.breite, bild.hoehe)?;
    crate::messung::karte("widerspruch", &widerspruch, bild.breite, bild.hoehe)?;
    let radius = optionen.parameter.tiefe_radius + 8;
    let geglaettet = boxmittel(&widerspruch, bild.breite, bild.hoehe, radius, f)?;
    drop(widerspruch);
    let anschluss: Vec<_> = anschluss
        .into_iter()
        .zip(geglaettet)
        .map(|(a, w)| a * (w * ((radius * 2 + 1).pow(2) as f32 / 4.0)).clamp(0.0, 1.0))
        .collect();
    crate::messung::karte("korrekturzone", &anschluss, bild.breite, bild.hoehe)?;

    let mut input = vec![0.0_f32; original.len()];
    let mut alt_input = vec![0.0_f32; original.len()];
    for y in 0..bild.hoehe {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        for x in 0..bild.breite {
            let i = y * bild.breite + x;
            let q = prior.rgb
                [(y / 4).min(prior.hoehe - 1) * prior.breite + (x / 4).min(prior.breite - 1)];
            let noise = (quellrauschen[i] as f64).max(1e-14);
            let delta = (lum(original[i]) - lum(bild.rgb[i])).max(0.0);
            let glatt =
                delta * delta / (delta * delta + 10.0 * quellenergie[i] as f64 + 9.0 * noise);
            let fehlend =
                25.0 * noise / ((zeugenenergie[i] as f64 - 9.0 * noise).max(0.0) + 25.0 * noise);
            let old_noise = rauschen[q[0] as usize].max(1e-14);
            let old_delta = (lum(original[i]) - lum(nachbar[i])).max(0.0);
            let grund = 1.0
                - ((lum(nachbar[i]) - lum(bild.rgb[i])) / (old_delta + 3.0 * old_noise.sqrt()))
                    .clamp(0.0, 1.0);
            let old_glatt = old_delta * old_delta
                / (old_delta * old_delta + 25.0 * energy(&band, x, y) + 9.0 * old_noise);
            let old_fehlend = 25.0 * old_noise / (nachbarenergie[i] as f64 + 25.0 * old_noise);
            let background =
                ((0.04 * hell - lum(bild.rgb[i])) / (0.02 * hell).max(1e-16)).clamp(0.0, 1.0);
            alt_input[i] = (q[1] as f64).max(grund * old_glatt * old_fehlend) as f32;
            input[i] = (alt_input[i] as f64).max(anschluss[i] as f64 * background * glatt * fehlend)
                as f32;
        }
    }
    crate::messung::karte("input", &input, bild.breite, bild.hoehe)?;
    crate::messung::zeit("Hintergrund_Beleg", phase);
    let phase = Instant::now();
    drop((quellenergie, zeugenenergie, nachbar, nachbarenergie, band));
    // Das Grundkomposit führt den Filter; bild enthält derzeit die dunkle Quelle.
    let guide = Bild {
        breite: bild.breite,
        hoehe: bild.hoehe,
        rgb: original.clone(),
    };
    let [alt_gewicht, gewicht] = korrekturgewichte(&guide, [&alt_input, &input], hell, f)?;
    crate::messung::zeit("Guided_Filter", phase);
    crate::messung::karte("gewicht", &gewicht, bild.breite, bild.hoehe)?;
    crate::messung::karte(
        "gewicht-grundkorrektur",
        &alt_gewicht,
        bild.breite,
        bild.hoehe,
    )?;
    drop((guide, input, alt_input));
    let mut korrigiert = vec![false; bild.rgb.len()];
    for y in 0..bild.hoehe {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        for x in 0..bild.breite {
            let i = y * bild.breite + x;
            if !gewaehlt[i] {
                continue;
            }
            // Das Korrekturziel wird pixelweise über alle Quellen bestimmt.
            // Kein Zellindex schaltet mehr zwischen zwei Zielbildern um.
            let pixel = bild.rgb[i];
            // Ein heller dunkler-als-alle-Zeuge ist kein dunkler Hintergrund.
            // Die Schutzgrenze hängt vom Ziel ab: der helle Defokussaum
            // im Komposit darf seine eigene Korrektur nicht abschalten.
            let background =
                ((0.04 * hell - lum(pixel)) / (0.02 * hell).max(1e-16)).clamp(0.0, 1.0);
            let old_detail =
                ((0.25 * hell - lum(original[i])) / (0.15 * hell).max(1e-16)).clamp(0.0, 1.0);
            let detail = old_detail.max(anschluss[i] as f64 * background);
            let t = detail * gewicht[i] as f64;
            let neu = staerke * t * t * (3.0 - 2.0 * t);
            let alt_t = old_detail * alt_gewicht[i] as f64;
            let alt = staerke * alt_t * alt_t * (3.0 - 2.0 * alt_t);
            let beleg = anschluss[i] as f64 * background * detailfreigabe[i] as f64;
            let weight = alt + beleg * (neu - alt).max(0.0);
            korrigiert[i] = weight > 0.0;
            bild.rgb[i] = std::array::from_fn(|c| {
                ((1.0 - weight) * original[i][c] as f64 + weight * pixel[c] as f64) as f32
            });
        }
    }
    crate::messung::bild("ergebnis", bild)?;
    Ok(korrigiert)
}
/// Feste Vollbildpuffer des Standardpfads (Hintergrundkorrektur) in Byte je Ausgabepixel, Spitze über
/// alle Phasen (die Quellpyramiden liegen auf der Platte, Kacheln zählen getrennt):
///
/// - Pyramidenfusion: Ergebnis 12, Index 8, nächstgröbere Stufe und Index 5, Feinvorgabe
///   im Viertelraster 3; zusammen 28.
/// - Quelldurchlauf der Hintergrundkorrektur: Bild 12, Komposit 12, Zeuge 12,
///   Zeugenenergie 4, Auswahl 1, Tiefpassminimum 4, Sammler 20, Quellboden 12, Tiefpass
///   der Quelle 3, Feinband 12, Fusionsindex 8, Feinvorgabe 3; zusammen 103.
/// - Guided Filter: Bild, Komposit, Zeuge je 12, Auswahl 1, Eingang 4, Führungsbild 12,
///   Fusionsindex 8, Feinvorgabe 3, im Filter acht f32-Karten und zwei Hilfspuffer 40;
///   zusammen 104.
///
/// Dazu je Quelle 1 Byte (Energieintegral und Grundlicht der Feinvorgabe im
/// Viertelraster). Gemessen bei Reihe 1 (26 MP, 18 Aufnahmen):
/// Die Prozessspitze (3,66 GiB) liegt im Quelldurchlauf der Hintergrundkorrektur; vor der
/// Fusion hält die Pipeline schon etwa 0,9 GiB (Vorschauen u. a.), der Zuwachs in der
/// Fusion entspricht etwa 113 Byte je Pixel, die Schätzung 130. Der Sockel der Pipeline
/// außerhalb der Fusion ist hier nicht enthalten.
const STANDARD_BYTE_JE_PIXEL: usize = 112;
/// Wie [`STANDARD_BYTE_JE_PIXEL`] für den optionalen Konturbeleg (`kontur_korrektur`) mit seinen
/// zusätzlichen Energiekarten; ursprüngliche Schätzung 204 plus Quellboden 12.
const KONTUR_BYTE_JE_PIXEL: usize = 216;
fn plan(quellen: &[Vec<Ebene>], o: &Optionen) -> Result<(usize, usize), StaplerFehler> {
    let e = &quellen[0][0];
    let je_pixel = if o.parameter.kontur_korrektur {
        KONTUR_BYTE_JE_PIXEL
    } else {
        STANDARD_BYTE_JE_PIXEL
    };
    let fixed = e
        .breite
        .checked_mul(e.hoehe)
        .and_then(|v| v.checked_mul(je_pixel.checked_add(quellen.len())?))
        .ok_or_else(|| StaplerFehler::Speicher("Bildmaße zu groß".into()))?;
    let budget = o.speicher_mb as usize * 1024 * 1024;
    let workers = o.threads.clamp(1, 32);
    let per_pixel = quellen
        .len()
        .checked_mul(24)
        .and_then(|v| v.checked_add(128))
        .ok_or_else(|| StaplerFehler::Speicher("Zu viele Quellen".into()))?;
    // Feste Puffer, 1 MiB Sockel und die kleinste Kachel (14 × 14) je Thread: der Bedarf,
    // den die Fehlermeldung nennt.
    let bedarf = (14 * 14 * per_pixel)
        .checked_mul(workers)
        .and_then(|v| v.checked_add(fixed + 1024 * 1024))
        .unwrap_or(usize::MAX);
    let zu_wenig = || {
        crate::pipeline::speicher::zu_wenig(
            &format!(
                "Die Methode Pyramide mit {} Aufnahmen bei {} × {} px",
                quellen.len(),
                e.breite,
                e.hoehe
            ),
            bedarf,
            o,
        )
    };
    if budget < fixed + 1024 * 1024 || (budget - fixed) / workers / per_pixel < 14 * 14 {
        return Err(zu_wenig());
    }
    let edge = (((budget - fixed) / workers / per_pixel) as f64).sqrt() as usize;
    let edge = edge.saturating_sub(6).clamp(8, o.kachel_kante);
    Ok((workers, edge))
}
/// Kachelreihenfolge und alle Summen sind fest; Rayon verändert nur die Ausführung.
pub fn fusion(
    quellen: &[Vec<Ebene>],
    o: &Optionen,
    f: &dyn Fortschritt,
) -> Result<Bild, StaplerFehler> {
    Ok(fusion_mit_befund(quellen, o, f)?.bild)
}
#[derive(Debug)]
pub struct Fusionsbefund {
    pub bild: Bild,
    pub prior_konflikte: usize,
    pub waechter_ersetzungen: usize,
    /// Dominante Wahl des feinsten Bandes; keine Behauptung einer einzigen RGB-Quelle.
    pub entscheidung: Indexentscheidung,
}
#[derive(Debug)]
pub struct Indexentscheidung {
    pub index: Vec<usize>,
    pub sicher: Vec<bool>,
}
fn quellen_pruefen(quellen: &[Vec<Ebene>]) -> Result<(), StaplerFehler> {
    if quellen.is_empty() || quellen.iter().any(Vec::is_empty) {
        return Err(crate::profil::fehler("Leere Fusion"));
    }
    let shape = &quellen[0];
    if shape
        .windows(2)
        .any(|w| w[1].breite != w[0].breite.div_ceil(2) || w[1].hoehe != w[0].hoehe.div_ceil(2))
    {
        return Err(crate::profil::fehler("Ungültige Pyramidenfolge"));
    }
    if quellen.iter().any(|q| {
        q.len() != shape.len()
            || q.iter().zip(shape).any(|(a, b)| {
                a.breite != b.breite || a.hoehe != b.hoehe || a.breite == 0 || a.hoehe == 0
            })
    }) {
        return Err(crate::profil::fehler(
            "Pyramiden haben unterschiedliche oder leere Ebenen",
        ));
    }
    Ok(())
}
/// Wie `fusion`, zusätzlich Zahl der leeren Schnittmengen beider Indexfenster.
pub fn fusion_mit_befund(
    quellen: &[Vec<Ebene>],
    o: &Optionen,
    f: &dyn Fortschritt,
) -> Result<Fusionsbefund, StaplerFehler> {
    o.pruefen()?;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(o.threads)
        .build()
        .map_err(|e| crate::profil::fehler(&format!("Threadpool: {e}")))?;
    fusion_mit_pool(quellen, o, f, &pool)
}
/// Die Dateipipeline verwendet denselben lokalen Pool für Warp und Fusion.
pub(crate) fn fusion_mit_pool(
    quellen: &[Vec<Ebene>],
    o: &Optionen,
    f: &dyn Fortschritt,
    pool: &rayon::ThreadPool,
) -> Result<Fusionsbefund, StaplerFehler> {
    o.pruefen()?;
    quellen_pruefen(quellen)?;
    let (workers, edge) = plan(quellen, o)?;
    let phase = Instant::now();
    let Feinvorgabe {
        index: fein,
        rang,
        hell,
        rauschen,
        grundpegel,
        sicher,
    } = pool.install(|| {
        feinprior(
            quellen,
            o.parameter.tiefe_radius,
            o.parameter.textur_schutz,
            f,
        )
    })?;
    crate::messung::zeit("Feinvorgabe", phase);
    let phase = Instant::now();
    let (mut coarse, mut idx): (Option<Bild>, Vec<usize>) = (None, Vec::new());
    let total: u64 = quellen[0]
        .iter()
        .map(|e| (e.breite.div_ceil(edge) * e.hoehe.div_ceil(edge)) as u64)
        .sum();
    let mut done = 0;
    let mut konflikte = 0;
    let mut waechter_ersetzungen = 0;
    for level in (0..quellen[0].len()).rev() {
        let e = &quellen[0][level];
        let med = coarse.as_ref().map(|b| {
            median(
                &idx,
                b.breite,
                b.hoehe,
                quellen.len(),
                o.parameter.tiefe_radius,
            )
        });
        let ctx = Kontext {
            quellen,
            level,
            o,
            fein: &fein,
            rang: &rang,
            coarse: coarse
                .as_ref()
                .zip(med.as_ref())
                .map(|(b, m)| (idx.as_slice(), m.as_slice(), b.breite, b.hoehe)),
        };
        let mut out = Bild {
            breite: e.breite,
            hoehe: e.hoehe,
            rgb: vec![[0.0; 3]; e.breite * e.hoehe],
        };
        let mut next_idx = vec![0; out.rgb.len()];
        let jobs: Vec<_> = (0..e.hoehe)
            .step_by(edge)
            .flat_map(|y| {
                (0..e.breite).step_by(edge).map(move |x| Kachel {
                    x,
                    y,
                    w: edge.min(e.breite - x),
                    h: edge.min(e.hoehe - y),
                })
            })
            .collect();
        for batch in jobs.chunks(workers) {
            if f.abgebrochen() {
                return Err(StaplerFehler::Abgebrochen);
            }
            let results: Vec<_> = pool.install(|| {
                batch
                    .par_iter()
                    .map(|k| {
                        ctx.kachel(
                            Kachel {
                                x: k.x,
                                y: k.y,
                                w: k.w,
                                h: k.h,
                            },
                            f,
                        )
                    })
                    .collect()
            });
            for result in results {
                let result = result?;
                konflikte += result.konflikte;
                waechter_ersetzungen += result.waechter_ersetzungen;
                let k = result.k;
                for y in 0..k.h {
                    for x in 0..k.w {
                        let dst = (k.y + y) * e.breite + k.x + x;
                        let src = y * k.w + x;
                        let up = coarse
                            .as_ref()
                            .map_or([0.0; 3], |b| pyramide::expand(b, k.x + x, k.y + y));
                        out.rgb[dst] = std::array::from_fn(|c| result.rgb[src][c] + up[c]);
                        next_idx[dst] = result.index[src];
                    }
                }
                done += 1;
                f.stufe(Stufe::FusionPyramide, done, total);
            }
        }
        idx = next_idx;
        coarse = Some(out);
    }
    let mut bild = coarse.ok_or_else(|| crate::profil::fehler("Leere Pyramide"))?;
    crate::messung::zeit("Pyramidenfusion", phase);
    // Diagnose: tatsächlicher Regionszeuge vor der Hintergrundkorrektur,
    // im Ausgaberaster; keine Ableitung aus dem fertigen RGB-Komposit.
    if std::env::var_os("FOKUS_FUSION_DIAGNOSE").is_some() {
        let zeugenindex = Bild {
            breite: bild.breite,
            hoehe: bild.hoehe,
            rgb: (0..bild.rgb.len())
                .map(|i| {
                    let j = ((i / bild.breite) / 4).min(fein.hoehe - 1) * fein.breite
                        + ((i % bild.breite) / 4).min(fein.breite - 1);
                    [fein.rgb[j][0]; 3]
                })
                .collect(),
        };
        crate::messung::bild("zeugenindex", &zeugenindex)?;
    }
    let korrigiert = pool.install(|| {
        hintergrund_rendern(
            &mut bild,
            &fein,
            hell,
            (&rauschen, &grundpegel),
            o,
            quellen,
            f,
        )
    })?;
    if o.parameter.kontur_korrektur {
        // Der Standardpfad begrenzt selbst (in seinem Quelldurchlauf).
        pool.install(|| grundkorrektur::boden_anwenden(&mut bild, quellen, f))?;
    }
    let sicher = idx
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let x = i % bild.breite;
            let y = i / bild.breite;
            let j = (y / 4).min(fein.hoehe - 1) * fein.breite + (x / 4).min(fein.breite - 1);
            sicher[j] && fein.rgb[j][1] == 0.0 && !korrigiert[i]
        })
        .collect();
    Ok(Fusionsbefund {
        entscheidung: Indexentscheidung { index: idx, sicher },
        bild,
        prior_konflikte: konflikte,
        waechter_ersetzungen,
    })
}
