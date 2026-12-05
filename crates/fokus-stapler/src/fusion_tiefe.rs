//! Tiefendiagnose: relative Tiefe aus der Feinbandwahl der Pyramide; SML nur zur Subpixelinterpolation.
//! Quellen und SML-Karten liegen auf Platte; nur eine Quelle gleichzeitig im RAM.
use crate::{
    fusion_pyramide::{boxmittel, guided},
    pyramide::{self, Ebene},
    tiefe::Tiefenkarte,
    Bild, Fortschritt, Optionen, StaplerFehler,
};
use rayon::prelude::*;
use std::path::Path;
/// Feste Parameter der Tiefendiagnose werden im Sidecar protokolliert.
pub fn parameter(o: &Optionen) -> serde_json::Value {
    serde_json::json!({"sml_radien":[2,5],"rauschen":"diagonaler Hochpass-MAD / 0.67448974", "kontrast_sigma":3.0,"z_min":0.1,"guided_radius":o.parameter.tiefe_radius,"guided_epsilon":0.0001,"indexquelle":"Feinbandwahl der Pyramide; unsicher/korrigiert bleibt unbekannt","guided_stuetze":"vollständig sicher bis 2r","band_radius":3,"laplace_ebenen":2,"unbekannt_bildquelle":"pyramide"})
}
#[derive(Debug)]
pub struct Ergebnis {
    pub bild: Bild,
    pub tiefe: Tiefenkarte,
    /// Kontrast-/rauschbereinigte SML am gewählten Index.
    pub textur: Vec<f32>,
}
fn check(f: &dyn Fortschritt) -> Result<(), StaplerFehler> {
    if f.abgebrochen() {
        Err(StaplerFehler::Abgebrochen)
    } else {
        Ok(())
    }
}
fn lum(p: [f32; 3]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}
/// Exakte inverse Binomialpyramide bis auf Float-Rundung; keine zweite Ausrichtung.
pub(crate) fn quelle(p: &[Ebene], f: &dyn Fortschritt) -> Result<Bild, StaplerFehler> {
    let mut current = p
        .last()
        .ok_or_else(|| crate::profil::fehler("Leere Pyramide der Tiefendiagnose"))?
        .lesen()?;
    for e in p[..p.len() - 1].iter().rev() {
        check(f)?;
        let mut band = e.lesen()?;
        band.rgb
            .par_chunks_mut(band.breite)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, p) in row.iter_mut().enumerate() {
                    let up = pyramide::expand(&current, x, y);
                    for c in 0..3 {
                        p[c] += up[c];
                    }
                }
            });
        current = band;
    }
    current.pruefen()?;
    Ok(current)
}
/// Robustes sigma aus dem diagonalen Hochpass [1,-1;-1,1]/2.
/// Feste Stichprobe, Median/MAD; Textur kann sigma überschätzen, nie als Wahrheit ausgegeben.
fn sigma(b: &Bild) -> f32 {
    let mut samples = Vec::new();
    let step = (b.rgb.len() / 65536).max(1);
    for i in (0..b.rgb.len()).step_by(step) {
        let (x, y) = (i % b.breite, i / b.breite);
        if x + 1 < b.breite && y + 1 < b.hoehe {
            samples.push(
                ((lum(b.rgb[i]) - lum(b.rgb[i + 1]) - lum(b.rgb[i + b.breite])
                    + lum(b.rgb[i + b.breite + 1]))
                    * 0.5)
                    .abs(),
            );
        }
    }
    if samples.is_empty() {
        return 0.0;
    }
    let mid = samples.len() / 2;
    *samples.select_nth_unstable_by(mid, f32::total_cmp).1 / 0.67448974
}
fn sml(b: &Bild, f: &dyn Fortschritt) -> Result<Vec<f32>, StaplerFehler> {
    let noise = sigma(b);
    let bias = 6.0_f32.sqrt() * (2.0 / std::f32::consts::PI).sqrt() * noise;
    let (w, h) = (b.breite, b.hoehe);
    let mut raw = vec![0.0; w * h];
    raw.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, v) in row.iter_mut().enumerate() {
            let i = y * w + x;
            let center = 2.0 * lum(b.rgb[i]);
            let dx = (lum(b.rgb[y * w + x.saturating_sub(1)])
                + lum(b.rgb[y * w + (x + 1).min(w - 1)])
                - center)
                .abs();
            let dy = (lum(b.rgb[y.saturating_sub(1) * w + x])
                + lum(b.rgb[(y + 1).min(h - 1) * w + x])
                - center)
                .abs();
            *v = dx + dy;
        }
    });
    let fine = boxmittel(&raw, w, h, 2, f)?;
    let large = boxmittel(&raw, w, h, 5, f)?;
    Ok(fine
        .into_iter()
        .zip(large)
        .map(|(a, b)| {
            // Erst nach Mittelung abziehen: frühes Abschneiden negativer
            // Residuen erzeugt selbst auf reinem Rauschen positive Salienz.
            let a = (a - 2.0 * bias).max(0.0);
            let b = (b - 2.0 * bias).max(0.0);
            if a > 3.0 * noise && b > noise {
                (a * b).sqrt()
            } else {
                0.0
            }
        })
        .collect())
}
pub fn fusion(
    quellen: &[Vec<Ebene>],
    guide: &Bild,
    o: &Optionen,
    f: &dyn Fortschritt,
    arbeit: &Path,
) -> Result<Ergebnis, StaplerFehler> {
    let mut basis = o.clone();
    basis.parameter.lichthof_waechter = false;
    let p = crate::fusion_pyramide::fusion_mit_befund(quellen, &basis, f)?;
    fusion_mit_entscheidung(quellen, guide, &p.entscheidung, o, f, arbeit)
}
/// Verwendet dieselbe Pyramidenentscheidung wie die Dateipipeline, ohne zweite Fusion.
pub fn fusion_mit_entscheidung(
    quellen: &[Vec<Ebene>],
    guide: &Bild,
    entscheidung: &crate::fusion_pyramide::Indexentscheidung,
    o: &Optionen,
    f: &dyn Fortschritt,
    arbeit: &Path,
) -> Result<Ergebnis, StaplerFehler> {
    o.pruefen()?;
    guide.pruefen()?;
    check(f)?;
    let (w, h, n) = (guide.breite, guide.hoehe, quellen.len());
    if n == 0
        || quellen
            .iter()
            .any(|p| p.is_empty() || p[0].breite != w || p[0].hoehe != h)
    {
        return Err(crate::profil::fehler(
            "Ungleiche oder leere Quellen der Tiefendiagnose",
        ));
    }
    // Einschließlich Rekonstruktion, Summenbildern, Filterkarten und Führung der Pyramide.
    let need = w
        .checked_mul(h)
        .and_then(|v| v.checked_mul(248))
        .ok_or_else(|| StaplerFehler::Speicher("Bildmaße der Tiefendiagnose zu groß".into()))?;
    if need > o.speicher_mb as usize * 1024 * 1024 {
        return Err(crate::pipeline::speicher::zu_wenig(
            &format!("Die Verschmelzung (Tiefendiagnose) bei {w} × {h} px"),
            need,
            o,
        ));
    }
    let mut maps = Vec::new();
    let mut best = vec![0.0_f32; w * h];
    if entscheidung.index.len() != w * h
        || entscheidung.sicher.len() != w * h
        || entscheidung.index.iter().any(|k| *k >= n)
    {
        return Err(crate::profil::fehler(
            "Ungültige Indexentscheidung der Pyramide",
        ));
    }
    let winner = &entscheidung.index;
    for (k, p) in quellen.iter().enumerate() {
        check(f)?;
        let source = quelle(p, f)?;
        let score = sml(&source, f)?;
        drop(source);
        for i in 0..best.len() {
            if winner[i] == k {
                best[i] = score[i];
            }
        }
        let path = arbeit.join(format!("t-sml-{k:04}.f32"));
        // Wiederaufnahme nach Abbruch: nur dieser fest abgeleitete Auftragsname.
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        maps.push(Ebene::schreiben(
            &path,
            &Bild {
                breite: w,
                hoehe: h,
                rgb: score.into_iter().map(|v| [v, 0.0, 0.0]).collect(),
            },
        )?);
    }
    let mut second = vec![0.0_f32; w * h];
    let mut left = vec![0.0; w * h];
    let mut right = vec![0.0; w * h];
    for (k, map) in maps.iter().enumerate() {
        check(f)?;
        let b = map.lesen()?;
        for i in 0..best.len() {
            let value = b.rgb[i][0];
            if k.abs_diff(winner[i]) > 1 {
                second[i] = second[i].max(value);
            }
            if k + 1 == winner[i] {
                left[i] = value;
            }
            if k == winner[i] + 1 {
                right[i] = value;
            }
        }
    }
    let mut reliability = vec![0.0; w * h];
    let mut index = vec![f32::NAN; w * h];
    for i in 0..best.len() {
        let z = if best[i] > 1e-8 {
            (best[i] - second[i]) / best[i]
        } else {
            0.0
        };
        reliability[i] = if entscheidung.sicher[i] {
            z.max(0.0)
        } else {
            0.0
        };
        if z >= 0.1 && entscheidung.sicher[i] {
            let denominator = left[i] - 2.0 * best[i] + right[i];
            let delta = if winner[i] > 0 && winner[i] + 1 < n && denominator < -1e-12 {
                (0.5 * (left[i] - right[i]) / denominator).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            index[i] = winner[i] as f32 + delta;
        }
    }
    let textur = best;
    drop((second, left, right));

    let valid: Vec<_> = index
        .iter()
        .map(|v| if v.is_finite() { 1.0 } else { 0.0 })
        .collect();
    let normalized: Vec<_> = index
        .iter()
        .map(|v| {
            if v.is_finite() {
                *v / (n - 1).max(1) as f32
            } else {
                0.0
            }
        })
        .collect();
    let [smooth, weight] = guided(
        guide,
        [&normalized, &valid],
        1.0,
        o.parameter.tiefe_radius,
        f,
    )?;
    // Guided hat zwei Boxdurchläufe: nur vollständige sichere Stütze bis 2r.
    // An unbekannten Grenzen bleibt der lokale Parabelwert unverändert.
    let support = boxmittel(&valid, w, h, 2 * o.parameter.tiefe_radius, f)?;
    for i in 0..index.len() {
        if index[i].is_finite() && support[i] > 1.0 - 1e-6 && weight[i] > 1e-5 {
            index[i] = (smooth[i] / weight[i] * (n - 1) as f32).clamp(0.0, (n - 1) as f32);
        }
    }
    drop((smooth, weight, valid, normalized, support));
    let depth = Tiefenkarte {
        breite: w,
        hoehe: h,
        index,
        zuverlaessigkeit: reliability,
        quellen: n,
    };
    // Unbekannte Tiefe übernimmt die Pyramide, ohne erfundenen Quellindex.
    let selected: Vec<_> = depth
        .index
        .iter()
        .map(|v| if v.is_finite() { v.round() as usize } else { n })
        .collect();
    let mut output = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.0; 3]; w * h],
    };
    let mut adjacent = vec![true; w * h];
    adjacent.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, value) in row.iter_mut().enumerate() {
            let chosen = selected[y * w + x];
            *value = (y.saturating_sub(3)..=(y + 3).min(h - 1)).all(|yy| {
                (x.saturating_sub(3)..=(x + 3).min(w - 1)).all(|xx| {
                    selected[yy * w + xx] < n && selected[yy * w + xx].abs_diff(chosen) <= 1
                })
            });
        }
    });
    // Zwei Laplace-Ebenen: harter Feinbandindex, weiche Basis nur in einem
    // 3-px-Band an Übergängen zu DIREKT benachbarten Quellen. Tiefensprünge
    // werden nicht zwischen getrennten Objektebenen gemischt.
    for (k, p) in quellen.iter().enumerate() {
        check(f)?;
        let source = quelle(p, f)?;
        let low = pyramide::halb(&source);
        let mask: Vec<_> = selected
            .iter()
            .map(|v| if *v == k { 1.0 } else { 0.0 })
            .collect();
        let soft = boxmittel(&mask, w, h, 3, f)?;
        output
            .rgb
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, pixel) in row.iter_mut().enumerate() {
                    let i = y * w + x;
                    let chosen = selected[i];
                    if chosen == n {
                        *pixel = guide.rgb[i];
                        continue;
                    }
                    if !adjacent[i] {
                        if chosen == k {
                            *pixel = source.rgb[i];
                        }
                        continue;
                    }
                    if soft[i] == 0.0 && chosen != k {
                        continue;
                    }
                    let base = pyramide::expand(&low, x, y);
                    for c in 0..3 {
                        pixel[c] += soft[i] * base[c]
                            + if chosen == k {
                                source.rgb[i][c] - base[c]
                            } else {
                                0.0
                            };
                    }
                }
            });
    }
    for map in maps {
        std::fs::remove_file(map.pfad)?;
    }
    check(f)?;
    Ok(Ergebnis {
        bild: output,
        tiefe: depth,
        textur,
    })
}
