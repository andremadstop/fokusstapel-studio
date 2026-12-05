//! Verfahren Tiefenkarte: je Pixel die schärfste Quelle.
//!
//! 1. **Rohkarte (kachelweise):** Je Pixel und Quelle das Schärfemaß im Fenster
//!    `fenster_radius` (`kachelung::schaerfe`), Index der schärfsten Quelle, Subpixel per
//!    Parabel durch die beiden Nachbarquellen. Dazu eine maßstabsfreie Zuverlässigkeit
//!    [`zuverlaessigkeit`] = 1 − schwächste/stärkste Quelle: wie deutlich die Spitze über
//!    dem Rauschboden liegt (Helligkeit und Belichtung kürzen sich heraus). Zählt erst
//!    ab [`UNZUVERLAESSIG`] (Spitze 3,3-mal über dem Boden), voll ab
//!    [`VOLL_ZUVERLAESSIG`] (10-mal). Im verrauschten Nachtgrund der Prüfstandsreihen
//!    liegt die Spitze nur 1,5- bis 2-mal über dem Boden, ebenso der Lichthof eines
//!    unscharfen Stiels, eine echte Kante 5- bis 10-mal.
//!    Zusätzlich zählt der Kontrast relativ zur stärksten Kante der Umgebung (±128 px,
//!    Wurzel des Schärfeverhältnisses, ab [`KONTRAST_UNTEN`], voll ab [`KONTRAST_VOLL`]):
//!    Der Lichthof einer hellen Kante hat in den unscharfen Bildern eine echte, aber
//!    schwache Spitze. Ohne diesen Schritt stieg der Lichthof-Index bei Reihe 3
//!    von 0,028 auf 0,174.
//! 2. **Löcher füllen (ganzes Bild):** Pull-Push über alle Maßstäbe, gewichtet mit der
//!    Zuverlässigkeit. Texturlose Flächen (dunkler Grund) übernehmen die Tiefe ihrer
//!    zuverlässigen Umgebung, auch wenn diese hunderte Pixel entfernt liegt. So nimmt der
//!    Grund neben einem Stiel das Bild, in dem der Stiel scharf ist, und nicht ein Bild,
//!    in dem dessen Unschärfe als heller Fleck in den Grund strahlt.
//! 3. **Glätten (ganzes Bild):** gewichteter Median im Fenster der Halbbreite
//!    `glaettung` (Histogramm über 1/[`STUFEN`] Bild), Gewicht = Zuverlässigkeit; die
//!    gefüllte Karte geht mit kleinem Gewicht ein. Ein Median erzeugt an einem
//!    Tiefensprung keine Zwischentiefen (ein Boxfilter schon: das war der unscharfe Saum)
//!    und entfernt Ausreißerflecken, die kleiner als das halbe Fenster sind. Innerhalb
//!    ±0,5 Bild um den Median wird gewichtet gemittelt, damit schräge Flächen stetig
//!    bleiben (keine Treppen).
//! 4. **Bild (kachelweise):** aus den Quellbildern entlang der Karte, linear zwischen
//!    den beiden benachbarten Quellen interpoliert. Die Bildwerte jeder Quelle werden
//!    dabei durch ihr Grundfeld geteilt (`fusion_gewichtet::Grundfeld`, Helligkeit relativ zum
//!    Quellmittel auf Zellen von 256 px, Vignettierung *und* Belichtung); Rohkarte und
//!    Zuverlässigkeit rechnen auf den unveränderten Quellen. Ohne diesen Schritt nahm Tiefenkarte
//!    im verrauschten Grund die am stärksten vignettierten, kaum hochskalierten
//!    Aufnahmen, und der Grund lag bei starker Fokusatmung 13 % unter dem Quellmittel.
//!    Die Belichtung gehört dazu, weil Tiefenkarte den Grund aus einer einzigen Aufnahme füllt
//!    (bei Reihe 1 aus den frühen, 9 % dunkleren: nur mit der Form −4,5 %). Nebenbei
//!    entfallen so Helligkeitsstufen, wo die Karte zwischen verschieden belichteten
//!    Aufnahmen wechselt. Lichter bleiben wie in ihrer Aufnahme
//!    (`fusion_gewichtet::Lichterschutz`, Faktor als Tonkurve nur im Dunkeln voll): Sonst hob Tiefenkarte
//!    die hellsten Stellen dunkler belichteter Aufnahmen an, und die Lichter ≥ 98 %
//!    stiegen um bis zu 39 %.
//!
//! Umgebungskontrast und die Schritte 2 und 3 rechnen auf dem ganzen Bild, damit Löcher
//! beliebiger Größe gefüllt werden und die Kachelung das Ergebnis nicht verändert.
//! Schritt 1 liest Quellfenster mit Rand `fenster_radius + 1`, Schritt 4 ohne Rand.
//! Eine Mischung im Laplace-Pyramidenraum statt der linearen Interpolation wurde an
//! den drei Prüfstandsreihen gemessen und verworfen: gleicher Lichthof-Index,
//! 0,3–1 % weniger Schärfe, vereinzelt dunkle Flecken im Grund.
//!
//! Eigenständig statt auf der Tiefendiagnose (`fusion_tiefe`), weil diese an die
//! Pyramidenentscheidung gebunden ist und das ganze Bild mehrfach im Speicher hält.
use crate::{
    fusion_gewichtet::{Angleichung, Grundfeld, Lichterschutz},
    kachelung::{self, Kachel},
    pipeline::{Fortschritt, Optionen, Stufe},
    pyramide::Ebene,
    tiefe::Tiefenkarte,
    Bild, StaplerFehler,
};
use rayon::prelude::*;

/// Bytes je Fensterpixel ohne die Schärfekarten (4 je Quelle): Quellfenster 12,
/// Luminanz/Laplace/Box 16, Rohwerte 8, Reserve.
const JE_FENSTERPIXEL: usize = 56;
/// Bytes je Bildpixel für das ganze Bild, Spitze beim Füllen: Rohindex,
/// Zuverlässigkeit, Gewicht, Füllkarte je 4, Pull-Push-Ebenen (zwei Karten, 4/3) 11;
/// beim Bild Ergebnis 12 plus Karte und Zuverlässigkeit 8. Reserve.
const FEST_JE_PIXEL: usize = 48;
/// Histogrammstufen je Bild Tiefe im gewichteten Median.
pub const STUFEN: usize = 8;
/// Zuverlässigkeit, ab der ein Pixel voll zählt (siehe [`zuverlaessigkeit`]).
pub const VOLL_ZUVERLAESSIG: f32 = 0.9;
/// Zuverlässigkeit, unter der ein Pixel gar nicht zählt.
pub const UNZUVERLAESSIG: f32 = 0.7;
/// Gewicht der gefüllten Karte im Median, relativ zu einem voll zuverlässigen Pixel.
const FUELLGEWICHT: f32 = 0.05;

#[derive(Debug)]
pub struct Ergebnis {
    pub bild: Bild,
    /// Geglättete, interpolierte Quellindizes (nullbasiert), keine unbekannten Pixel.
    pub tiefe: Tiefenkarte,
}

/// Parameter für den Sidecar.
pub fn parameter(o: &Optionen) -> serde_json::Value {
    serde_json::json!({
        "schaerfemass": "Mittel des quadrierten Laplace der Luminanz im Fenster",
        "fenster_halbbreite_px": o.parameter.fenster_radius,
        "subpixel": "Parabel durch Nachbarquellen, höchstens ±0,5",
        "zuverlaessigkeit": "1 - Minimum/Maximum der Schärfe über die Quellen, mal Kontrast zur stärksten Kante der Umgebung",
        "zuverlaessig_ab": [UNZUVERLAESSIG, VOLL_ZUVERLAESSIG],
        "umgebungskontrast_ab": [KONTRAST_UNTEN, KONTRAST_VOLL],
        "umgebung_halbbreite_px": BLOCK * UMGEBUNG_BLOECKE,
        "loecher": "Pull-Push über alle Maßstäbe, gewichtet mit Zuverlässigkeit",
        "glaettung_halbbreite_px": o.parameter.glaettung,
        "glaettung_filter": "gewichteter Median (Zuverlässigkeit), Mittel ±0,5 Bild um den Median",
        "median_stufen_je_bild": STUFEN,
        "bild": "lineare Interpolation zwischen den beiden benachbarten Quellen",
        "grundfeld": crate::fusion_gewichtet::GRUNDFELD_BESCHREIBUNG,
        "grundfeld_zelle_px": crate::fusion_gewichtet::GRUNDFELD_ZELLE,
        "grundfeld_lichterschutz": "Faktor des Grundfelds als Tonkurve am hellsten Kanal (linearer Ausgabetonwert): voll bis zur unteren Grenze, Steigung 1 ab der oberen",
        "grundfeld_lichterschutz_ausgabe_linear": [crate::fusion_gewichtet::LICHTER_UNTEN, crate::fusion_gewichtet::LICHTER_OBEN],
    })
}

/// Tiefenkarten-Fusion der ausgerichteten Vollbilder `quellen`.
///
/// # Errors
/// Ungleiche Quellen, Speicherbudget, Abbruch, Dateizugriff.
pub fn fusion(
    quellen: &[Ebene],
    o: &Optionen,
    f: &dyn Fortschritt,
) -> Result<Ergebnis, StaplerFehler> {
    o.pruefen()?;
    let pool = kachelung::pool(o)?;
    fusion_mit_pool(quellen, o, f, &pool)
}

pub(crate) fn fusion_mit_pool(
    quellen: &[Ebene],
    o: &Optionen,
    f: &dyn Fortschritt,
    pool: &rayon::ThreadPool,
) -> Result<Ergebnis, StaplerFehler> {
    let (w, h) = kachelung::quellen_pruefen(quellen)?;
    let n = quellen.len();
    let r = o.parameter.fenster_radius;
    let g = o.parameter.glaettung;
    let rand = r + 1;
    let je_fensterpixel = n
        .checked_mul(4)
        .and_then(|v| v.checked_add(JE_FENSTERPIXEL))
        .ok_or_else(|| StaplerFehler::Speicher("Zu viele Quellen".into()))?;
    let (workers, kante) = kachelung::plan(w, h, FEST_JE_PIXEL, je_fensterpixel, rand, o)?;
    let liste = kachelung::kacheln(w, h, kante);
    // Zwei Kacheldurchgänge melden zusammen einen Balken 0 … 2·Kacheln.
    let kachelzahl = liste.len() as u64;
    let durchgang = |versatz| kachelung::Teilfortschritt {
        f,
        versatz,
        gesamt: 2 * kachelzahl,
    };
    // 1. Rohkarte.
    let mut roh = vec![0.0_f32; w * h];
    let mut spitze = vec![0.0_f32; w * h];
    let mut staerke = vec![0.0_f32; w * h];
    kachelung::ausfuehren(
        &liste,
        workers,
        pool,
        &durchgang(0),
        Stufe::FusionTiefenkarte,
        |k| rohkachel(quellen, k, rand, r, f),
        |k, (t, c, s)| {
            for yy in 0..k.h {
                let ziel = (k.y + yy) * w + k.x;
                let quelle = yy * k.w..(yy + 1) * k.w;
                roh[ziel..ziel + k.w].copy_from_slice(&t[quelle.clone()]);
                spitze[ziel..ziel + k.w].copy_from_slice(&c[quelle.clone()]);
                staerke[ziel..ziel + k.w].copy_from_slice(&s[quelle]);
            }
        },
    )?;
    let zuv = pool.install(|| umgebung_einbeziehen(&spitze, &staerke, w, h));
    drop((spitze, staerke));
    // 2./3. Füllen und Glätten auf dem ganzen Bild.
    let index = pool.install(|| karte_glaetten(&roh, &zuv, w, h, n, g, f))?;
    drop(roh);
    // 4. Bild entlang der Karte, Bildwerte auf die mittlere Grundhelligkeit bezogen.
    let feld = Grundfeld::neu(quellen, Angleichung::Voll, pool, f)?
        .mit_lichterschutz(Lichterschutz::fuer(o.ausgabe.belichtung_ev));
    let mut bild = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.0; 3]; w * h],
    };
    kachelung::ausfuehren(
        &liste,
        workers,
        pool,
        &durchgang(kachelzahl),
        Stufe::FusionTiefenkarte,
        |k| bildkachel(quellen, &feld, k, &index, w, f),
        |k, rgb| {
            for yy in 0..k.h {
                let ziel = (k.y + yy) * w + k.x;
                bild.rgb[ziel..ziel + k.w].copy_from_slice(&rgb[yy * k.w..(yy + 1) * k.w]);
            }
        },
    )?;
    bild.pruefen()?;
    Ok(Ergebnis {
        bild,
        tiefe: Tiefenkarte {
            breite: w,
            hoehe: h,
            index,
            zuverlaessigkeit: zuv,
            quellen: n,
        },
    })
}

/// Index der schärfsten Quelle mit Parabel-Subpixel und Zuverlässigkeit
/// `1 − Minimum/Maximum` (0 bei gleich scharfen Quellen, gegen 1, wenn die Spitze weit
/// über dem Rauschboden liegt). Eine Quelle: Index 0, Zuverlässigkeit 0.
fn schaerfste(werte: impl Fn(usize) -> f32, n: usize) -> (f32, f32) {
    let mut best = 0;
    let mut minimum = f32::INFINITY;
    for k in 0..n {
        let v = werte(k);
        if v > werte(best) {
            best = k;
        }
        minimum = minimum.min(v);
    }
    let sb = werte(best);
    let delta = if best > 0 && best + 1 < n {
        let (sl, sr) = (werte(best - 1), werte(best + 1));
        let nenner = sl - 2.0 * sb + sr;
        if nenner < -1e-30 {
            (0.5 * (sl - sr) / nenner).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    } else {
        0.0
    };
    (best as f32 + delta, zuverlaessigkeit(sb, minimum, n))
}

/// Maßstabsfreie Zuverlässigkeit `1 − minimum/beste` aus bestem und schwächstem
/// Schärfewert über `n` Quellen (0 bei einer Quelle oder ohne Schärfe).
pub fn zuverlaessigkeit(beste: f32, minimum: f32, n: usize) -> f32 {
    if n < 2 || beste <= 0.0 || !beste.is_finite() {
        return 0.0;
    }
    (1.0 - minimum.max(0.0) as f64 / beste as f64).clamp(0.0, 1.0) as f32
}

/// Gewicht eines Pixels aus seiner Zuverlässigkeit: 0 unter [`UNZUVERLAESSIG`], 1 ab
/// [`VOLL_ZUVERLAESSIG`], dazwischen glatt.
fn gewicht(z: f32) -> f32 {
    let (u, v) = (UNZUVERLAESSIG, VOLL_ZUVERLAESSIG);
    let t = ((z - u) / (v - u)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

type Rohkachel = (Vec<f32>, Vec<f32>, Vec<f32>);

fn rohkachel(
    quellen: &[Ebene],
    k: &Kachel,
    rand: usize,
    r: usize,
    f: &dyn Fortschritt,
) -> Result<Rohkachel, StaplerFehler> {
    let (w, h, n) = (quellen[0].breite, quellen[0].hoehe, quellen.len());
    let fw = k.fenster(rand, w, h);
    let mut karten = Vec::with_capacity(n);
    for q in quellen {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let b = q.fenster(fw.x0, fw.y0, fw.w, fw.h)?;
        karten.push(kachelung::schaerfe(&b, r, f)?);
    }
    let kern = k.w * k.h;
    let mut tiefe = Vec::with_capacity(kern);
    let mut zuv = Vec::with_capacity(kern);
    let mut staerke = Vec::with_capacity(kern);
    for yy in 0..k.h {
        for xx in 0..k.w {
            let j = k.im_fenster(&fw, xx, yy);
            let (d, c) = schaerfste(|q| karten[q][j], n);
            tiefe.push(d);
            zuv.push(c);
            staerke.push((0..n).map(|q| karten[q][j]).fold(0.0_f32, f32::max));
        }
    }
    Ok((tiefe, zuv, staerke))
}

/// Kantenlänge der Blöcke für das Umgebungsmaximum.
const BLOCK: usize = 16;
/// Halbbreite der Umgebung in Blöcken (8 · 16 = 128 px).
const UMGEBUNG_BLOECKE: usize = 8;
/// Kontrast relativ zur stärksten Kante der Umgebung, unter dem ein Pixel nicht zählt
/// bzw. ab dem es voll zählt (Wurzel des Schärfeverhältnisses).
pub const KONTRAST_UNTEN: f32 = 0.05;
pub const KONTRAST_VOLL: f32 = 0.2;

/// Zuverlässigkeit × Kontrast relativ zur stärksten Kante der Umgebung (Modulkommentar). Der Lichthof einer kräftigen
/// unscharfen Kante hat in den unscharfen Nachbarbildern eine echte, aber schwache
/// Schärfespitze; gemessen an der Kante selbst ist sie schwach und zählt nicht.
fn umgebung_einbeziehen(zuv: &[f32], staerke: &[f32], w: usize, h: usize) -> Vec<f32> {
    let (bw, bh) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
    let mut bloecke = vec![0.0_f32; bw * bh];
    for y in 0..h {
        for x in 0..w {
            let b = &mut bloecke[(y / BLOCK) * bw + x / BLOCK];
            *b = b.max(staerke[y * w + x]);
        }
    }
    let rb = UMGEBUNG_BLOECKE;
    let mut zeilen = vec![0.0_f32; bw * bh];
    for y in 0..bh {
        for x in 0..bw {
            zeilen[y * bw + x] = (x.saturating_sub(rb)..(x + rb + 1).min(bw))
                .map(|xx| bloecke[y * bw + xx])
                .fold(0.0, f32::max);
        }
    }
    let mut maxi = vec![0.0_f32; bw * bh];
    for y in 0..bh {
        for x in 0..bw {
            maxi[y * bw + x] = (y.saturating_sub(rb)..(y + rb + 1).min(bh))
                .map(|yy| zeilen[yy * bw + x])
                .fold(0.0, f32::max);
        }
    }
    let (ku, kv) = (KONTRAST_UNTEN, KONTRAST_VOLL);
    let mut aus = vec![0.0_f32; w * h];
    aus.par_chunks_mut(w).enumerate().for_each(|(y, zeile)| {
        let by = (y as f32 + 0.5) / BLOCK as f32 - 0.5;
        for (x, z) in zeile.iter_mut().enumerate() {
            let bx = (x as f32 + 0.5) / BLOCK as f32 - 0.5;
            let m = bilinear(&maxi, bw, bh, bx, by);
            let i = y * w + x;
            let k = if m > 0.0 {
                (staerke[i] / m).max(0.0).sqrt()
            } else {
                0.0
            };
            let t = ((k - ku) / (kv - ku)).clamp(0.0, 1.0);
            *z = zuv[i] * t * t * (3.0 - 2.0 * t);
        }
    });
    aus
}

/// Pull-Push: dichte Karte aus gewichteten Werten. Grobe Ebenen summieren Gewicht
/// (gekappt bei 1) und gewichtete Werte über 2×2; beim Zurückschieben füllt die gröbere
/// Ebene (bilinear) den Anteil `1 − Gewicht` jedes Pixels.
pub(crate) fn pull_push(
    wert: &[f32],
    gewicht: &[f32],
    w: usize,
    h: usize,
    ersatz: f32,
) -> Vec<f32> {
    // Ebene 0: gewichtete Mittel = wert, Gewicht gekappt.
    let mut ebenen: Vec<(Vec<f32>, Vec<f32>, usize, usize)> = vec![(
        wert.to_vec(),
        gewicht.iter().map(|g| g.clamp(0.0, 1.0)).collect(),
        w,
        h,
    )];
    while let Some((v, g, bw, bh)) = ebenen.last() {
        if *bw <= 1 && *bh <= 1 {
            break;
        }
        let (nw, nh) = (bw.div_ceil(2), bh.div_ceil(2));
        let (bw, bh) = (*bw, *bh);
        let mut nv = vec![0.0_f32; nw * nh];
        let mut ng = vec![0.0_f32; nw * nh];
        nv.par_chunks_mut(nw)
            .zip(ng.par_chunks_mut(nw))
            .enumerate()
            .for_each(|(y, (zv, zg))| {
                for x in 0..nw {
                    let (mut sg, mut sv) = (0.0_f64, 0.0_f64);
                    for yy in 2 * y..(2 * y + 2).min(bh) {
                        for xx in 2 * x..(2 * x + 2).min(bw) {
                            let i = yy * bw + xx;
                            sg += g[i] as f64;
                            sv += g[i] as f64 * v[i] as f64;
                        }
                    }
                    zv[x] = if sg > 0.0 { (sv / sg) as f32 } else { ersatz };
                    zg[x] = sg.min(1.0) as f32;
                }
            });
        ebenen.push((nv, ng, nw, nh));
    }
    // Zurückschieben von grob nach fein.
    let mut grob: Option<(Vec<f32>, usize, usize)> = None;
    while let Some((v, g, bw, bh)) = ebenen.pop() {
        let fein = match &grob {
            None => v
                .iter()
                .zip(&g)
                .map(|(v, g)| if *g > 0.0 { *v } else { ersatz })
                .collect(),
            Some((c, cw, ch)) => {
                let mut aus = vec![0.0_f32; bw * bh];
                aus.par_chunks_mut(bw).enumerate().for_each(|(y, zeile)| {
                    for (x, z) in zeile.iter_mut().enumerate() {
                        let i = y * bw + x;
                        let cv =
                            bilinear(c, *cw, *ch, (x as f32 - 0.5) / 2.0, (y as f32 - 0.5) / 2.0);
                        *z = g[i] * v[i] + (1.0 - g[i]) * cv;
                    }
                });
                aus
            }
        };
        grob = Some((fein, bw, bh));
    }
    grob.map(|(v, _, _)| v).unwrap_or_default()
}

fn bilinear(c: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let oben = c[y0 * w + x0] * (1.0 - tx) + c[y0 * w + x1] * tx;
    let unten = c[y1 * w + x0] * (1.0 - tx) + c[y1 * w + x1] * tx;
    oben * (1.0 - ty) + unten * ty
}

/// Füllen (Pull-Push) und gewichteter Median der Halbbreite `g` (Modulkommentar).
pub(crate) fn karte_glaetten(
    roh: &[f32],
    zuv: &[f32],
    w: usize,
    h: usize,
    n: usize,
    g: usize,
    f: &dyn Fortschritt,
) -> Result<Vec<f32>, StaplerFehler> {
    let max_index = (n.max(1) - 1) as f32;
    let gew: Vec<f32> = zuv.iter().map(|z| gewicht(*z)).collect();
    let mitte = max_index / 2.0;
    let fuell = pull_push(roh, &gew, w, h, mitte);
    if f.abgebrochen() {
        return Err(StaplerFehler::Abgebrochen);
    }
    let stufen = n.max(1).saturating_sub(1) * STUFEN + 1;
    let fach =
        |d: f32| ((d.clamp(0.0, max_index) * STUFEN as f32).round() as usize).min(stufen - 1);
    // Je Pixel zwei Beiträge: Rohwert mit Gewicht, Füllwert mit kleinem Gewicht.
    let beitrag = |i: usize| {
        let gw = gew[i];
        [
            (fach(roh[i]), gw, roh[i]),
            (fach(fuell[i]), FUELLGEWICHT * (1.0 - gw) + 1e-6, fuell[i]),
        ]
    };
    let mut aus = vec![0.0_f32; w * h];
    let abbruch = std::sync::atomic::AtomicBool::new(false);
    aus.par_chunks_mut(w).enumerate().for_each(|(y, zeile)| {
        if abbruch.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if f.abgebrochen() {
            abbruch.store(true, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        let (y0, y1) = (y.saturating_sub(g), (y + g + 1).min(h));
        let mut hg = vec![0.0_f64; stufen];
        let mut hv = vec![0.0_f64; stufen];
        let mut summe = 0.0_f64;
        let spalte = |x: usize, vz: f64, hg: &mut [f64], hv: &mut [f64], summe: &mut f64| {
            for yy in y0..y1 {
                for (b, gw, v) in beitrag(yy * w + x) {
                    let gw = vz * gw as f64;
                    hg[b] += gw;
                    hv[b] += gw * v as f64;
                    *summe += gw;
                }
            }
        };
        for x in 0..g.min(w - 1) + 1 {
            spalte(x, 1.0, &mut hg, &mut hv, &mut summe);
        }
        for (x, z) in zeile.iter_mut().enumerate() {
            if x > 0 {
                if x + g < w {
                    spalte(x + g, 1.0, &mut hg, &mut hv, &mut summe);
                }
                if x > g {
                    spalte(x - g - 1, -1.0, &mut hg, &mut hv, &mut summe);
                }
            }
            // Median-Fach suchen.
            let halb = 0.5 * summe;
            let mut kum = 0.0;
            let mut m = 0;
            for (b, v) in hg.iter().enumerate() {
                kum += v;
                if kum >= halb {
                    m = b;
                    break;
                }
            }
            // Gewichtetes Mittel ±0,5 Bild um den Median.
            let (a, e) = (
                m.saturating_sub(STUFEN / 2),
                (m + STUFEN / 2).min(stufen - 1),
            );
            let (sg, sv) = (a..=e).fold((0.0, 0.0), |(sg, sv), b| (sg + hg[b], sv + hv[b]));
            *z = if sg > 1e-12 {
                (sv / sg) as f32
            } else {
                m as f32 / STUFEN as f32
            }
            .clamp(0.0, max_index);
        }
    });
    if abbruch.into_inner() {
        return Err(StaplerFehler::Abgebrochen);
    }
    Ok(aus)
}

fn bildkachel(
    quellen: &[Ebene],
    feld: &Grundfeld,
    k: &Kachel,
    index: &[f32],
    w: usize,
    f: &dyn Fortschritt,
) -> Result<Vec<[f32; 3]>, StaplerFehler> {
    let n = quellen.len();
    let kern = k.w * k.h;
    let kern_tiefe: Vec<f32> = (0..kern)
        .map(|i| index[(k.y + i / k.w) * w + k.x + i % k.w])
        .collect();
    // Interpolation zwischen floor(d) und floor(d)+1; nur benötigte Quellen lesen.
    let anteil = |d: f32| {
        let k0 = (d.floor() as usize).min(n - 1);
        (k0, if k0 + 1 < n { d - k0 as f32 } else { 0.0 })
    };
    let mut benoetigt = vec![false; n];
    for d in &kern_tiefe {
        let (k0, t) = anteil(*d);
        benoetigt[k0] = true;
        if t > 0.0 {
            benoetigt[k0 + 1] = true;
        }
    }
    let mut rgb = vec![[0.0_f32; 3]; kern];
    for (q, quelle) in quellen.iter().enumerate() {
        if !benoetigt[q] {
            continue;
        }
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let mut b = quelle.fenster(k.x, k.y, k.w, k.h)?;
        feld.angleichen(q, &mut b, k.x, k.y);
        for (i, pixel) in rgb.iter_mut().enumerate() {
            let (k0, t) = anteil(kern_tiefe[i]);
            let gewicht = if q == k0 {
                1.0 - t
            } else if q == k0 + 1 {
                t
            } else {
                continue;
            };
            for c in 0..3 {
                pixel[c] += gewicht * b.rgb[i][c];
            }
        }
    }
    Ok(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parabel_findet_subpixel_zwischen_quellen() {
        // Symmetrische Parabel mit Scheitel bei 2,25.
        let s = |k: usize| 10.0 - (k as f32 - 2.25).powi(2);
        let (d, c) = schaerfste(s, 5);
        assert!((d - 2.25).abs() < 1e-4, "{d}");
        assert!(c > 0.0);
        // Rand: kein Nachbar, kein Subpixel.
        let (d, _) = schaerfste(|k| k as f32, 4);
        assert_eq!(d, 3.0);
        // Eine Quelle: Index 0, Zuverlässigkeit 0.
        assert_eq!(schaerfste(|_| 1.0, 1), (0.0, 0.0));
    }
    #[test]
    fn zuverlaessigkeit_ist_massstabsfrei() {
        let spitz = |k: usize| if k == 3 { 1.0 } else { 0.01 };
        let (_, a) = schaerfste(spitz, 8);
        let (_, b) = schaerfste(|k| 1000.0 * spitz(k), 8);
        assert!((a - b).abs() < 1e-6 && a > 0.8, "{a} {b}");
        // Flache Kurve (Rauschen, gleich scharfe Quellen): unzuverlässig.
        let (_, c) = schaerfste(|k| 1.0 + 0.05 * (k % 2) as f32, 8);
        assert!(c < UNZUVERLAESSIG, "{c}");
    }
    #[test]
    fn pull_push_fuellt_grosse_loecher_aus_der_umgebung() {
        // 64×64, nur die linke Spalte belegt (Wert 3), Rest Loch.
        let (w, h) = (64, 64);
        let mut v = vec![0.0; w * h];
        let mut g = vec![0.0; w * h];
        for y in 0..h {
            v[y * w] = 3.0;
            g[y * w] = 1.0;
        }
        let aus = pull_push(&v, &g, w, h, 9.0);
        assert!(
            aus.iter().all(|x| (x - 3.0).abs() < 1e-4),
            "{:?}",
            &aus[..8]
        );
        // Ganz ohne Gewicht: Ersatzwert.
        let leer = pull_push(&v, &vec![0.0; w * h], w, h, 9.0);
        assert!(leer.iter().all(|x| *x == 9.0));
    }
}
