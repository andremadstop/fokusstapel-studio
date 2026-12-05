//! Dunkle, getrennte Druckpunkte: gewichtete Subpixel-Schwerpunkte, Gitter und Brown-Fit.
mod fit;
use crate::{
    geometrie::Grau,
    profil::{fehler, Profil, Verzeichnung},
    Bild, StaplerFehler,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Punkt {
    pub x: f64,
    pub y: f64,
    pub flaeche: usize,
}
#[derive(Debug, Serialize)]
pub struct RasterBefund {
    pub punkte_je_bild: Vec<usize>,
    pub zugeordnet_je_bild: Vec<usize>,
    pub residuum_px: Vec<f64>,
    pub massstab_residuum_prozent: Vec<f64>,
    pub maximum_residuum_px: f64,
    pub maximum_massstab_residuum_prozent: f64,
    pub kritisch: bool,
    pub grenze_px: f64,
    pub grenze_massstab_prozent: f64,
}
#[derive(Debug, Serialize)]
pub struct RasterErgebnis {
    pub profil: Profil,
    pub befund: RasterBefund,
}

pub fn punkte(bild: &Bild) -> Result<Vec<Punkt>, StaplerFehler> {
    let g = Grau::bild(bild)?;
    let mut sorted = g.p.clone();
    sorted.sort_unstable_by(f64::total_cmp);
    let hell = sorted[sorted.len() * 9 / 10];
    let dunkel = sorted[sorted.len() / 100];
    if hell - dunkel < 0.03 {
        return Err(fehler("Punktraster ohne ausreichenden Kontrast"));
    }
    let threshold = dunkel + (hell - dunkel) * 0.45;
    let mut seen = vec![false; g.p.len()];
    let mut out = Vec::new();
    for i in 0..g.p.len() {
        if seen[i] || g.p[i] >= threshold {
            continue;
        }
        let mut todo = vec![i];
        seen[i] = true;
        let mut n = 0;
        let (mut x0, mut x1, mut y0, mut y1) = (g.w, 0, g.h, 0);
        while let Some(j) = todo.pop() {
            let (x, y) = (j % g.w, j / g.w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            n += 1;
            for (xx, yy) in [
                (x.saturating_sub(1), y),
                (x + 1, y),
                (x, y.saturating_sub(1)),
                (x, y + 1),
            ] {
                if xx < g.w && yy < g.h {
                    let k = yy * g.w + xx;
                    if !seen[k] && g.p[k] < threshold {
                        seen[k] = true;
                        todo.push(k);
                    }
                }
            }
        }
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        if n >= 5
            && n < g.p.len() / 100
            && x0 > 1
            && y0 > 1
            && x1 + 2 < g.w
            && y1 + 2 < g.h
            && w < 3 * h
            && h < 3 * w
            // Runde Punkte füllen ihr Rechteck zu ~78 %, ein Mittelkreuz kaum.
            && 2 * n >= w * h
        {
            // Zweiter Durchgang einschließlich weicher Punktflanken, lokales Weiß.
            let (mut sx, mut sy, mut sw) = (0.0, 0.0, 0.0);
            for y in y0.saturating_sub(2)..=(y1 + 2).min(g.h - 1) {
                for x in x0.saturating_sub(2)..=(x1 + 2).min(g.w - 1) {
                    let w = (hell - g.p[y * g.w + x]).max(0.0);
                    sx += w * x as f64;
                    sy += w * y as f64;
                    sw += w;
                }
            }
            out.push(Punkt {
                x: sx / sw,
                y: sy / sw,
                flaeche: n,
            });
        }
    }
    // Staub und Fasern sind deutlich kleiner als Rasterpunkte; zusammengelaufene
    // unscharfe Punkte deutlich größer. Unschärfe allein bleibt unter 6× Median.
    if !out.is_empty() {
        let mut flaechen: Vec<usize> = out.iter().map(|p| p.flaeche).collect();
        flaechen.sort_unstable();
        let median = flaechen[flaechen.len() / 2] as f64;
        out.retain(|p| {
            let f = p.flaeche as f64;
            f >= 0.4 * median && f <= 6.0 * median
        });
    }
    if out.len() < 36 {
        return Err(fehler("Weniger als 36 vollständige Rasterpunkte erkannt"));
    }
    Ok(out)
}

/// Gitterkoordinaten, Rasterabstand und die zugeordneten Punkte in derselben Reihenfolge.
type Gitter = (Vec<[f64; 2]>, f64, Vec<Punkt>);

/// Nahezu achsenparalleles Gitter, leichte Neigung/Perspektive erlaubt.
fn gitter(p: &[Punkt], w: usize, h: usize) -> Result<Gitter, StaplerFehler> {
    let abstand = |a: &Punkt, b: &Punkt| (a.x - b.x).hypot(a.y - b.y);
    let nachbar = |o: &Punkt, horizontal: bool| {
        p.iter()
            .filter(|q| {
                let (x, y) = (q.x - o.x, q.y - o.y);
                if horizontal {
                    x > 1.0 && y.abs() < x * 0.4
                } else {
                    y > 1.0 && x.abs() < y * 0.4
                }
            })
            .min_by(|a, b| abstand(a, o).total_cmp(&abstand(b, o)))
    };
    // Typischer Rasterabstand aus den kürzesten Nachbarabständen aller Punkte.
    let mut naechste: Vec<f64> = p
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            p.iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, q)| abstand(o, q))
                .min_by(f64::total_cmp)
        })
        .collect();
    if naechste.is_empty() {
        return Err(fehler("Leeres Raster"));
    }
    naechste.sort_by(f64::total_cmp);
    let typisch = naechste[naechste.len() / 2];
    let passt = |o: &Punkt, q: &Punkt| (0.8..=1.25).contains(&(abstand(o, q) / typisch));
    // Ursprung: der mittennächste Punkt, dessen beide Nachbarn genau einen Rasterabstand
    // entfernt liegen. Neben einem Mittelkreuz fehlt ein Nachbar, die Achse würde sonst
    // auf den übernächsten Punkt springen.
    let mitte = Punkt {
        x: w as f64 / 2.0,
        y: h as f64 / 2.0,
        flaeche: 0,
    };
    let mut kandidaten: Vec<(usize, &Punkt)> = p.iter().enumerate().collect();
    kandidaten.sort_by(|a, b| abstand(a.1, &mitte).total_cmp(&abstand(b.1, &mitte)));
    let (start, origin, a, b) = kandidaten
        .into_iter()
        .find_map(|(k, o)| {
            let a = nachbar(o, true).filter(|a| passt(o, a))?;
            let b = nachbar(o, false).filter(|b| passt(o, b))?;
            Some((k, o, a, b))
        })
        .ok_or_else(|| fehler("Rasterachsen nicht gefunden"))?;
    let a0 = [a.x - origin.x, a.y - origin.y];
    let b0 = [b.x - origin.x, b.y - origin.y];
    if (a0[0] * b0[1] - a0[1] * b0[0]).abs() < 1.0 {
        return Err(fehler("Singuläres Raster"));
    }
    let pitch = (a0[0].hypot(a0[1]) * b0[0].hypot(b0[1])).sqrt();
    let mehrdeutig = || {
        fehler("Rasterzuordnung mehrdeutig; enger ausscheiden, weniger neigen oder Verzeichnung zu groß")
    };
    // Grobes Fächerraster für die Nachbarsuche.
    let fach = |x: f64, y: f64| ((x / typisch).floor() as i64, (y / typisch).floor() as i64);
    let mut faecher: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, q) in p.iter().enumerate() {
        faecher.entry(fach(q.x, q.y)).or_default().push(k);
    }
    let naechster = |x: f64, y: f64, radius: f64| {
        let (fx, fy) = fach(x, y);
        (fx - 1..=fx + 1)
            .flat_map(|i| (fy - 1..=fy + 1).map(move |j| (i, j)))
            .filter_map(|f| faecher.get(&f))
            .flatten()
            .map(|&k| (k, (p[k].x - x).hypot(p[k].y - y)))
            .filter(|&(_, d)| d < radius)
            .min_by(|l, r| l.1.total_cmp(&r.1))
            .map(|(k, _)| k)
    };
    // Die Zuordnung wächst vom Ursprung Nachbar für Nachbar und nimmt die örtlichen
    // Rastervektoren mit. Ein einziger Vektor fürs ganze Bild verfehlt bei vielen
    // Spalten und etwas Perspektive den Rand um mehr als eine halbe Zelle.
    let mut zelle_von: Vec<Option<(i32, i32)>> = vec![None; p.len()];
    let mut punkt_in: HashMap<(i32, i32), usize> = HashMap::new();
    zelle_von[start] = Some((0, 0));
    punkt_in.insert((0, 0), start);
    let mut offen = VecDeque::from([(start, (0, 0), a0, b0)]);
    while let Some((k, (i, j), a, b)) = offen.pop_front() {
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let ziel = (i + di, j + dj);
            if punkt_in.contains_key(&ziel) {
                continue;
            }
            let schritt = if di != 0 { a } else { b }.map(|c| c * f64::from(di + dj));
            let (x, y) = (p[k].x + schritt[0], p[k].y + schritt[1]);
            let Some(n) = naechster(x, y, 0.3 * schritt[0].hypot(schritt[1])) else {
                continue;
            };
            // Ein Punkt in zwei Zellen heißt: das Raster ist nicht eindeutig lesbar.
            if zelle_von[n].is_some() {
                return Err(mehrdeutig());
            }
            zelle_von[n] = Some(ziel);
            punkt_in.insert(ziel, n);
            let gemessen = [
                (p[n].x - p[k].x) * f64::from(di + dj),
                (p[n].y - p[k].y) * f64::from(di + dj),
            ];
            let (na, nb) = if di != 0 {
                (gemessen, b)
            } else {
                (a, gemessen)
            };
            offen.push_back((n, ziel, na, nb));
        }
    }
    // Einzelne Fremdkörper neben dem Gitter (Staub, Fasern) bleiben unzugeordnet.
    let (coords, kept): (Vec<[f64; 2]>, Vec<Punkt>) = zelle_von
        .iter()
        .zip(p)
        .filter_map(|(z, q)| z.map(|(i, j)| ([f64::from(i) * pitch, f64::from(j) * pitch], *q)))
        .unzip();
    if kept.len() * 4 < p.len() * 3 {
        return Err(mehrdeutig());
    }
    Ok((coords, pitch, kept))
}

pub fn auswerten(
    bilder: &[Bild],
    start: u32,
    inkrement: u8,
) -> Result<RasterErgebnis, StaplerFehler> {
    auswerten_iter(bilder.iter().cloned().map(Ok), start, inkrement)
}
/// Streaming: nur die aktuelle Entwicklung und Punktkoordinaten verbleiben im RAM.
pub fn auswerten_iter(
    bilder: impl IntoIterator<Item = Result<Bild, StaplerFehler>>,
    start: u32,
    inkrement: u8,
) -> Result<RasterErgebnis, StaplerFehler> {
    if inkrement == 0 {
        return Err(fehler("Positives Inkrement erforderlich"));
    }
    let mut iter = bilder.into_iter();
    let erstes = iter.next().ok_or_else(|| fehler("Leere Reihe"))??;
    let (w, h) = (erstes.breite, erstes.hoehe);
    let erste_punkte = punkte(&erstes)?;
    let (coords, pitch, first) = gitter(&erste_punkte, w, h)?;
    let norm = w.max(h) as f64;
    let mitte = [(w - 1) as f64 / 2.0, (h - 1) as f64 / 2.0];
    let mut model = [
        1.0,
        0.0,
        (first[0].x - mitte[0] - coords[0][0]) / norm,
        0.0,
        1.0,
        (first[0].y - mitte[1] - coords[0][1]) / norm,
        0.0,
        0.0,
        0.0,
        0.0,
    ];
    let mut profile = Profil {
        version: 2,
        massstab_je_schritt: Vec::new(),
        verschiebung_je_schritt: Vec::new(),
        verzeichnung_je_schritt: Vec::new(),
        bildmasse: Some([w, h]),
        startschritt: Some(start),
        inkrement: Some(inkrement),
        zusatz: BTreeMap::new(),
    };
    let mut report = RasterBefund {
        punkte_je_bild: Vec::new(),
        zugeordnet_je_bild: Vec::new(),
        residuum_px: Vec::new(),
        massstab_residuum_prozent: Vec::new(),
        maximum_residuum_px: 0.0,
        maximum_massstab_residuum_prozent: 0.0,
        kritisch: false,
        grenze_px: 3.0,
        grenze_massstab_prozent: 0.5,
    };
    let mut baseline = None;
    // Das erste Bild ist schon über das Gitter zugeordnet; das noch unangepasste
    // Modell (nur Verschiebung) würde bei Perspektive den Rand verfehlen.
    let mut pairs = coords
        .iter()
        .zip(&first)
        .enumerate()
        .map(|(i, (c, q))| fit::Paar {
            u: c.map(|x| x / norm),
            v: [(q.x - mitte[0]) / norm, (q.y - mitte[1]) / norm],
            pruefen: i % 5 == 0,
        })
        .collect::<Vec<_>>();
    let mut found_len = erste_punkte.len();
    for (nr, bild) in std::iter::once(Ok(erstes)).chain(iter).enumerate() {
        let bild = bild?;
        if bild.breite != w || bild.hoehe != h {
            return Err(fehler("Unterschiedliche Bildmaße in der Reihe"));
        }
        if nr > 0 {
            let found = punkte(&bild)?;
            found_len = found.len();
            pairs = zuordnen(&coords, &found, model, norm, mitte, pitch)?;
        }
        model = fit::anpassen(&pairs, model)?;
        let (px, scale) = fit::residuum(&pairs, model, norm);
        let t = fit::aehnlichkeit(model, norm);
        let base = *baseline.get_or_insert(t);
        let relative = t.nach(base.invers());
        profile.massstab_je_schritt.push(relative.massstab());
        profile
            .verschiebung_je_schritt
            .push([relative.tx, relative.ty]);
        profile.verzeichnung_je_schritt.push(Verzeichnung {
            k1: model[8],
            k2: model[9],
            bildmitte: mitte,
        });
        report.punkte_je_bild.push(found_len);
        report.zugeordnet_je_bild.push(pairs.len());
        report.residuum_px.push(px);
        report.massstab_residuum_prozent.push(scale);
        report.maximum_residuum_px = report.maximum_residuum_px.max(px);
        report.maximum_massstab_residuum_prozent =
            report.maximum_massstab_residuum_prozent.max(scale);
    }
    if report.punkte_je_bild.len() < 2 {
        return Err(fehler("Mindestens zwei Bilder erforderlich"));
    }
    report.kritisch =
        report.maximum_residuum_px > 3.0 || report.maximum_massstab_residuum_prozent > 0.5;
    profile.zusatz.insert("modell".into(),serde_json::json!("Homographie + Brown k1/k2; Bildmitte fest auf Sensormitte; gehaltene Prüfpunkte jeder fünfte Punkt"));
    Ok(RasterErgebnis {
        profil: profile,
        befund: report,
    })
}
fn zuordnen(
    coords: &[[f64; 2]],
    found: &[Punkt],
    model: [f64; 10],
    norm: f64,
    mitte: [f64; 2],
    pitch: f64,
) -> Result<Vec<fit::Paar>, StaplerFehler> {
    let paaren = |model: [f64; 10], radius: f64| {
        let mut used = HashSet::new();
        let mut pairs = Vec::new();
        for (i, c) in coords.iter().enumerate() {
            if c[0].hypot(c[1]) > radius {
                continue;
            }
            let u = c.map(|x| x / norm);
            let expected = fit::abbilden(model, u).map(|x| x * norm);
            let nearest = found
                .iter()
                .enumerate()
                .map(|(j, p)| {
                    (
                        j,
                        ((p.x - mitte[0]) - expected[0]).hypot((p.y - mitte[1]) - expected[1]),
                    )
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((j, d)) = nearest {
                if d < pitch * 0.45 && used.insert(j) {
                    pairs.push(fit::Paar {
                        u,
                        v: [
                            (found[j].x - mitte[0]) / norm,
                            (found[j].y - mitte[1]) / norm,
                        ],
                        pruefen: i % 5 == 0,
                    });
                }
            }
        }
        pairs
    };
    // Von innen nach außen: Ein großer Fokusschritt ändert den Maßstab um einige
    // Prozent; mit dem Modell des Vorbilds liegt der Rand dann eine Zelle daneben.
    // Erst die Mitte zuordnen und anpassen, dann weiter außen.
    let aussen = coords.iter().map(|c| c[0].hypot(c[1])).fold(0.0, f64::max);
    let mut model = model;
    for anteil in [0.15, 0.3, 0.6] {
        let innen = paaren(model, anteil * aussen);
        if innen.len() >= 36 {
            // Die Verzeichnung ist aus der Mitte allein schlecht bestimmt und
            // ändert sich von Bild zu Bild kaum: die des Vorbilds behalten.
            if let Ok(m) = fit::anpassen(&innen, model) {
                model = [
                    m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], model[8], model[9],
                ];
            }
        }
    }
    let pairs = paaren(model, f64::INFINITY);
    if pairs.len() < 36 || pairs.len() * 4 < coords.len() * 3 {
        return Err(fehler(
            "Rasterpunkte nicht sicher über die Reihe zuordenbar (mindestens 36 und 75 % nötig)",
        ));
    }
    Ok(pairs)
}
