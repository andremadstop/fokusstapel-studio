//! Kalibrierprofil einer Optik: Messgrundlage, keine automatische Empfehlung.
use crate::{luminanz, Ergebnis, Messbild};
use serde::{Deserialize, Serialize};

/// Kernfelder der Version 1; getrennte Begleitdatei kalibrierung.json.
/// Unbelegte Größen bleiben None. Ein Bericht ist keine automatische Empfehlung.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Kalibrierprofil {
    pub version: u32,
    pub kamera: String,
    pub objektiv: String,
    pub bilder_je_grobschritt: Option<f64>,
    pub quelle: String,
    pub inkrement: u8,
    pub abstand_mm: Option<f64>,
    pub vergroesserung: Option<f64>,
    pub tiefe_bildzeilen_je_inkrement: Option<f64>,
    pub tiefe_mm_je_inkrement: Option<f64>,
    pub atmen_prozent: Option<f64>,
    pub empfohlene_iso: Option<u32>,
    pub licht: Option<String>,
    pub grenzen: Vec<String>,
}
impl Kalibrierprofil {
    pub fn pruefen(&self) -> Ergebnis<()> {
        if self.version != 1 || !(1..=10).contains(&self.inkrement) {
            return Err("Unbekannte Profilversion oder ungültiges Inkrement".into());
        }
        for v in [
            self.bilder_je_grobschritt,
            self.abstand_mm,
            self.vergroesserung,
            self.tiefe_bildzeilen_je_inkrement,
            self.tiefe_mm_je_inkrement,
        ]
        .into_iter()
        .flatten()
        {
            if !v.is_finite() || v <= 0.0 {
                return Err("Profilgröße muss positiv und endlich sein".into());
            }
        }
        if self
            .atmen_prozent
            .is_some_and(|v| !v.is_finite() || v < 0.0)
            || self.empfohlene_iso == Some(0)
        {
            return Err("Ungültige Atmen-/ISO-Angabe".into());
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct Flaeche {
    pub pixel: usize,
    pub mittel: Option<f64>,
    pub std: Option<f64>,
    pub hochpass_sigma: Option<f64>,
}
/// Normiertes Rechteck, ausschließlich vollständig gedeckte Pixel.
pub fn flaeche(b: &Messbild, rect: [f64; 4]) -> Ergebnis<Flaeche> {
    if rect
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        || rect[0] >= rect[2]
        || rect[1] >= rect[3]
    {
        return Err("Ungültige Messfläche".into());
    }
    let (w, h) = b.dimensions();
    if w < 3 || h < 3 {
        return Err("Messbild mindestens 3×3 Pixel".into());
    }
    let g = luminanz(b);
    let mut sum = 0.;
    let mut sq = 0.;
    let mut hp = 0.;
    let mut n = 0;
    let mut nh = 0;
    for y in ((rect[1] * h as f64) as u32).max(1)..((rect[3] * h as f64) as u32).min(h - 1) {
        for x in ((rect[0] * w as f64) as u32).max(1)..((rect[2] * w as f64) as u32).min(w - 1) {
            if b.get_pixel(x, y)[3] != 65535 {
                continue;
            }
            let i = (y * w + x) as usize;
            let v = f64::from(g[i]);
            sum += v;
            sq += v * v;
            n += 1;
            if [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                .iter()
                .all(|&(x, y)| b.get_pixel(x, y)[3] == 65535)
            {
                let l = g[i - 1] + g[i + 1] + g[i - w as usize] + g[i + w as usize] - 4. * g[i];
                hp += f64::from(l).powi(2);
                nh += 1;
            }
        }
    }
    let mean = (n > 0).then(|| sum / n as f64);
    Ok(Flaeche {
        pixel: n,
        mittel: mean,
        std: mean.map(|m| (sq / n as f64 - m * m).max(0.).sqrt()),
        hochpass_sigma: (nh > 0).then(|| (hp / nh as f64 / 20.).sqrt()),
    })
}

/// Energie in schmalen Streifen um eine vorgegebene Achse, keine Linealerkennung.
/// Jeder Streifen enthält 16 Bildzeilen. Fehlende Deckung erzeugt None.
pub fn achsenenergie(b: &Messbild, achse: [f64; 4], halbbreite: u32) -> Ergebnis<Vec<Option<f64>>> {
    if achse
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.).contains(v))
        || achse[1] >= achse[3]
        || halbbreite == 0
    {
        return Err(
            "Achse muss von oben nach unten laufen; positive Bandbreite erforderlich".into(),
        );
    }
    let (w, h) = b.dimensions();
    if w < 3 || h < 3 {
        return Err("Messbild mindestens 3×3 Pixel".into());
    }
    let g = luminanz(b);
    let mut out = Vec::new();
    let start = (achse[1] * h as f64) as u32;
    let ende = (achse[3] * h as f64) as u32;
    for y0 in (start.max(1)..ende.min(h - 1)).step_by(16) {
        let mut sum = 0.;
        let mut n = 0;
        let mut voll = true;
        for y in y0..(y0 + 16).min(ende).min(h - 1) {
            let t = (y as f64 / h as f64 - achse[1]) / (achse[3] - achse[1]);
            let x = ((achse[0] + t * (achse[2] - achse[0])) * w as f64) as u32;
            for x in x.saturating_sub(halbbreite).max(1)..(x + halbbreite).min(w - 1) {
                if [(x, y), (x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                    .iter()
                    .any(|&(x, y)| b.get_pixel(x, y)[3] != 65535)
                {
                    voll = false;
                    continue;
                }
                let i = (y * w + x) as usize;
                sum += f64::from(
                    g[i - 1] + g[i + 1] + g[i - w as usize] + g[i + w as usize] - 4. * g[i],
                )
                .powi(2);
                n += 1;
            }
        }
        out.push((voll && n > 0).then(|| sum / n as f64));
    }
    Ok(out)
}

pub fn relative_std(werte: &[f64]) -> Option<f64> {
    if werte.len() < 2 || werte.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let m = werte.iter().sum::<f64>() / werte.len() as f64;
    (m > 0.).then(|| {
        (werte.iter().map(|v| (v - m).powi(2)).sum::<f64>() / werte.len() as f64).sqrt() / m * 100.
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flaeche_trennt_gradient_und_hochpass_und_ignoriert_alpha() {
        let mut b = Messbild::from_fn(128, 128, |x, _| image::Rgba([10000 + x as u16 * 200; 4]));
        for p in b.pixels_mut() {
            p[3] = 65535;
        }
        let a = flaeche(&b, [0.1, 0.1, 0.9, 0.9]).unwrap();
        assert!(a.std.unwrap() > 0.05);
        assert!(a.hochpass_sigma.unwrap() < 1e-6);
        for p in b.pixels_mut() {
            p[3] = 0;
        }
        assert_eq!(flaeche(&b, [0., 0., 1., 1.]).unwrap().mittel, None);
    }
    #[test]
    fn achse_findet_luecke_und_unvollstaendige_streifen() {
        let b = Messbild::from_fn(96, 128, |x, y| {
            let v = if !(48..80).contains(&y) && (x + y) % 2 == 0 {
                60000
            } else {
                10000
            };
            image::Rgba([v, v, v, 65535])
        });
        let e = achsenenergie(&b, [0.5, 0., 0.5, 1.], 8).unwrap();
        assert!(e[0].unwrap() > 1.);
        assert_eq!(e[3], Some(0.));
        assert!(achsenenergie(&b, [0.; 4], 8).is_err());
        assert!((relative_std(&[1., 3.]).unwrap() - 50.).abs() < 1e-8);
    }
    #[test]
    fn profil_version_und_unbekannte_werte_bleiben_erhalten() {
        let p:Kalibrierprofil=serde_json::from_value(serde_json::json!({"version":1,"kamera":"synthetisch","objektiv":"synthetisch","bilder_je_grobschritt":null,"quelle":"Test","inkrement":10,"abstand_mm":null,"vergroesserung":null,"tiefe_bildzeilen_je_inkrement":null,"tiefe_mm_je_inkrement":null,"atmen_prozent":null,"empfohlene_iso":null,"licht":null,"grenzen":["keine Schärfeebene"]})).unwrap();
        p.pruefen().unwrap();
        assert_eq!(
            serde_json::from_slice::<Kalibrierprofil>(&serde_json::to_vec(&p).unwrap()).unwrap(),
            p
        );
        let mut falsch = p;
        falsch.version = 2;
        assert!(falsch.pruefen().is_err());
    }
}

/// Registrierungs-Fit: Verhältnis der Brennweitenparameter im gemeinsamen Raster.
/// Kein Beweis für optisches Atmen; benötigt unveränderten Aufbau und gute Punkte.
pub fn pto_massstaebe(text: &str) -> Ergebnis<Vec<f64>> {
    let mut winkel = Vec::new();
    for zeile in text.lines().filter(|s| s.starts_with("i ")) {
        let token = zeile
            .split_whitespace()
            .find_map(|s| s.strip_prefix('v'))
            .ok_or("PTO ohne Bildwinkel")?;
        let v = if let Some(link) = token.strip_prefix('=') {
            let i: usize = link.parse().map_err(|_| "Ungültiger PTO-Link")?;
            *winkel.get(i).ok_or("Vorwärts-/ungültiger PTO-Link")?
        } else {
            token.parse::<f64>().map_err(|_| "Ungültiger Bildwinkel")?
        };
        if !v.is_finite() || !(0.0..180.0).contains(&v) || v == 0. {
            return Err("Ungültiger Bildwinkel".into());
        }
        winkel.push(v);
    }
    let first = *winkel.first().ok_or("PTO ohne Bilder")?;
    Ok(winkel
        .into_iter()
        .map(|v| (first.to_radians() / 2.).tan() / (v.to_radians() / 2.).tan())
        .collect())
}

#[cfg(test)]
mod pto_tests {
    use super::*;
    #[test]
    fn massstab_aus_bildwinkel_und_verknuepfung() {
        let v = (0.5_f64 / 1.05).atan().to_degrees() * 2.;
        let txt = format!(
            "i w1000 h800 v{}\ni w1000 h800 v{v}\ni w1000 h800 v=0\n",
            0.5_f64.atan().to_degrees() * 2.
        );
        let m = pto_massstaebe(&txt).unwrap();
        assert!((m[1] - 1.05).abs() < 1e-12);
        assert_eq!(m[2], 1.);
        assert!(pto_massstaebe("i v=7").is_err());
        assert!(pto_massstaebe("i v180").is_err());
    }
}

/// Konservativer Finder für ein annähernd achsenparalleles 6×4-Chart.
/// Helle, durch dunkle Stege getrennte Komponenten. Perspektive/Rotation oder
/// verschmolzene Felder werden nicht durch ein geratenes Raster ersetzt.
pub fn checker(b: &Messbild) -> serde_json::Value {
    use serde_json::json;
    let small = image::DynamicImage::ImageRgba16(b.clone())
        .thumbnail(720, 720)
        .to_rgba16();
    let (w, h) = small.dimensions();
    let g = luminanz(&small);
    let mut sort = g.clone();
    sort.sort_by(f32::total_cmp);
    let schwelle = (sort[sort.len() / 10] + 0.04).max(0.06);
    let mut gesehen = vec![false; g.len()];
    let mut rects = Vec::new();
    for i in 0..g.len() {
        if gesehen[i] || g[i] <= schwelle {
            continue;
        }
        gesehen[i] = true;
        let mut queue = vec![i];
        let mut k = 0;
        let mut r = [w, h, 0, 0];
        while k < queue.len() {
            let p = queue[k];
            k += 1;
            let x = p as u32 % w;
            let y = p as u32 / w;
            r[0] = r[0].min(x);
            r[1] = r[1].min(y);
            r[2] = r[2].max(x + 1);
            r[3] = r[3].max(y + 1);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let q = (ny as u32 * w + nx as u32) as usize;
                if !gesehen[q] && g[q] > schwelle {
                    gesehen[q] = true;
                    queue.push(q);
                }
            }
        }
        let area = (r[2] - r[0]) * (r[3] - r[1]);
        if queue.len() > g.len() / 500
            && queue.len() as f64 / area as f64 > 0.75
            && r[2] - r[0] > 8
            && r[3] - r[1] > 8
        {
            rects.push(r);
        }
    }
    let anzahl = rects.len();
    let offen = |grund: &str| json!({"status":"offen","grund":grund,"schwelle":schwelle,"kandidaten":anzahl,"felder_rgb":null,"graureihe_magentastich":null});
    if rects.len() != 24 {
        return offen("Keine 24 getrennten rechteckigen Felder; keine geratenen Patch-Koordinaten");
    }
    rects.sort_by_key(|r| r[1] + r[3]);
    for row in rects.chunks_mut(6) {
        row.sort_by_key(|r| r[0] + r[2]);
    }
    let bw = rects.iter().map(|r| r[2] - r[0]).sum::<u32>() as f64 / 24.;
    let bh = rects.iter().map(|r| r[3] - r[1]).sum::<u32>() as f64 / 24.;
    for row in 0..4 {
        for col in 0..6 {
            let r = rects[row * 6 + col];
            let c = rects[col];
            let a = rects[row * 6];
            if ((r[0] + r[2]) as f64 - (c[0] + c[2]) as f64).abs() > bw * 0.4
                || ((r[1] + r[3]) as f64 - (a[1] + a[3]) as f64).abs() > bh * 0.4
                || ((r[2] - r[0]) as f64 - bw).abs() > bw * 0.3
                || ((r[3] - r[1]) as f64 - bh).abs() > bh * 0.3
            {
                return offen("24 Komponenten ergeben kein regelmäßiges 6×4-Raster");
            }
        }
    }
    let (ow, oh) = b.dimensions();
    let mut felder = Vec::new();
    for (i, r) in rects.iter().enumerate() {
        let x0 = (r[0] as f64 + 0.3 * (r[2] - r[0]) as f64) * ow as f64 / w as f64;
        let x1 = (r[0] as f64 + 0.7 * (r[2] - r[0]) as f64) * ow as f64 / w as f64;
        let y0 = (r[1] as f64 + 0.3 * (r[3] - r[1]) as f64) * oh as f64 / h as f64;
        let y1 = (r[1] as f64 + 0.7 * (r[3] - r[1]) as f64) * oh as f64 / h as f64;
        let mut sum = [0.; 3];
        let mut n = 0;
        for y in y0 as u32..y1 as u32 {
            for x in x0 as u32..x1 as u32 {
                let p = b.get_pixel(x, y);
                if p[3] != 65535 {
                    continue;
                }
                for c in 0..3 {
                    sum[c] += p[c] as f64 / 65535.;
                }
                n += 1;
            }
        }
        if n == 0 {
            return offen("Ungedeckte Patch-Messung");
        }
        for v in &mut sum {
            *v /= n as f64;
        }
        felder.push(json!({"index":i,"rgb":sum,"pixel":n,"rechteck":[x0,y0,x1,y1]}));
    }
    // Die letzte Reihe nur als geometrische Reihe ausgeben; Chartorientierung
    // und echte Graupatches sind ohne Muster-/Modellfreigabe nicht identifiziert.
    json!({"status":"rasterkandidat","schwelle":schwelle,"kandidaten":24,"felder_rgb":felder,"graureihe_magentastich":null,"grund":"Geometrisches Raster; Orientierung und Identität der Graufelder noch bestätigen, kein Profil"})
}
#[cfg(test)]
mod checker_tests {
    use super::*;
    #[test]
    fn getrennte_felder_und_unscharfe_flecken_nicht_verwechseln() {
        let b = Messbild::from_fn(600, 400, |x, y| {
            let hell = x % 100 > 15 && x % 100 < 85 && y % 100 > 15 && y % 100 < 85;
            let v = if hell { 30000 } else { 500 };
            image::Rgba([v, v, v, 65535])
        });
        assert_eq!(checker(&b)["kandidaten"], 24);
        assert_eq!(checker(&b)["status"], "rasterkandidat");
        let blur = image::imageops::blur(&b, 40.);
        assert_eq!(checker(&blur)["status"], "offen");
    }
}

#[derive(Debug, Serialize)]
pub struct MassstabFit {
    pub massstab: f64,
    pub verschiebung_vorschaupixel: [f64; 2],
    pub korrelation: f64,
    pub suchrand: bool,
}
/// Pearson-Anpassung großer Bildformen: Maßstab um Bildmitte und XY-Versatz.
/// Belichtung wird durch Mittelwert/Varianz entfernt. Keine Entfaltung/MTF.
/// Der Suchraum ist absichtlich begrenzt; Randtreffer sind kein Messwert.
pub fn massstab_fit(a: &Messbild, b: &Messbild, roi: [f64; 4]) -> Ergebnis<MassstabFit> {
    if a.dimensions() != b.dimensions()
        || roi
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.).contains(v))
        || roi[0] >= roi[2]
        || roi[1] >= roi[3]
    {
        return Err("Maßstabsfit benötigt gleiche Größen und gültige ROI".into());
    }
    let a = image::DynamicImage::ImageRgba16(a.clone())
        .thumbnail(120, 120)
        .to_rgba16();
    let b = image::DynamicImage::ImageRgba16(b.clone())
        .thumbnail(120, 120)
        .to_rgba16();
    let (w, h) = a.dimensions();
    let (w, h) = (w as usize, h as usize);
    let g = luminanz(&a);
    let z = luminanz(&b);
    let score = |s: f64, dx: f64, dy: f64| -> f64 {
        let mut sum = [0.; 5];
        let mut n = 0.;
        for y in ((roi[1] * h as f64) as usize..(roi[3] * h as f64) as usize).step_by(2) {
            for x in ((roi[0] * w as f64) as usize..(roi[2] * w as f64) as usize).step_by(2) {
                let xx = (x as f64 - w as f64 / 2.) * s + w as f64 / 2. + dx;
                let yy = (y as f64 - h as f64 / 2.) * s + h as f64 / 2. + dy;
                if xx < 0. || yy < 0. || xx >= w as f64 - 1. || yy >= h as f64 - 1. {
                    return -1.;
                }
                let xi = xx as usize;
                let yi = yy as usize;
                let fx = xx - xi as f64;
                let fy = yy - yi as f64;
                let aa = g[y * w + x] as f64;
                let bb = (1. - fy)
                    * ((1. - fx) * z[yi * w + xi] as f64 + fx * z[yi * w + xi + 1] as f64)
                    + fy * ((1. - fx) * z[(yi + 1) * w + xi] as f64
                        + fx * z[(yi + 1) * w + xi + 1] as f64);
                sum[0] += aa;
                sum[1] += bb;
                sum[2] += aa * aa;
                sum[3] += bb * bb;
                sum[4] += aa * bb;
                n += 1.;
            }
        }
        if n < 30. {
            return -1.;
        }
        let den = ((sum[2] - sum[0] * sum[0] / n) * (sum[3] - sum[1] * sum[1] / n))
            .max(0.)
            .sqrt();
        if den < 1e-10 {
            -1.
        } else {
            (sum[4] - sum[0] * sum[1] / n) / den
        }
    };
    let mut best = [1., 0., 0.];
    let mut q = -1.;
    for si in 0..=30 {
        let s = 0.8 + si as f64 * 0.02;
        for dx in (-8..=8).step_by(2) {
            for dy in (-8..=8).step_by(2) {
                let c = score(s, dx as f64, dy as f64);
                if c > q {
                    q = c;
                    best = [s, dx as f64, dy as f64];
                }
            }
        }
    }
    for step in [0.01, 0.0025, 0.000625] {
        let base = best;
        for si in -2..=2 {
            for xi in -2..=2 {
                for yi in -2..=2 {
                    let v = [
                        base[0] + si as f64 * step,
                        base[1] + xi as f64 * step * 100.,
                        base[2] + yi as f64 * step * 100.,
                    ];
                    let c = score(v[0], v[1], v[2]);
                    if c > q {
                        q = c;
                        best = v;
                    }
                }
            }
        }
    }
    if q < 0. {
        return Err("Keine strukturierte gemeinsame Fläche im Suchraum".into());
    }
    Ok(MassstabFit {
        massstab: best[0],
        verschiebung_vorschaupixel: [best[1], best[2]],
        korrelation: q,
        suchrand: best[0] <= 0.8 || best[0] >= 1.4 || best[1].abs() >= 8. || best[2].abs() >= 8.,
    })
}
#[cfg(test)]
mod massstab_tests {
    use super::*;
    #[test]
    fn vergroesserung_und_helligkeit_unabhaengig_an_groben_formen() {
        let a = Messbild::from_fn(160, 160, |x, y| {
            let v = if ((30..65).contains(&x) && (35..70).contains(&y))
                || ((80..120).contains(&x) && (95..120).contains(&y))
            {
                10000
            } else {
                42000
            };
            image::Rgba([v, v, v, 65535])
        });
        let a = image::imageops::blur(&a, 3.);
        let b = Messbild::from_fn(160, 160, |x, y| {
            let xx = ((x as f64 - 80.) / 1.10 + 80.).clamp(0., 159.) as u32;
            let yy = ((y as f64 - 80.) / 1.10 + 80.).clamp(0., 159.) as u32;
            let mut p = *a.get_pixel(xx, yy);
            for c in 0..3 {
                p[c] = (p[c] as f64 * 0.7 + 4000.) as u16;
            }
            p
        });
        let f = massstab_fit(&a, &b, [0.15, 0.15, 0.85, 0.85]).unwrap();
        assert!((f.massstab - 1.10).abs() < 0.012, "{f:?}");
        assert!(f.korrelation > 0.995);
        assert!(!f.suchrand);
    }
}

#[cfg(test)]
mod kompatibilitaet_tests {
    use super::*;
    #[derive(Deserialize)]
    struct KernfelderV1 {
        kamera: String,
        objektiv: String,
        bilder_je_grobschritt: Option<f64>,
        quelle: String,
        inkrement: u8,
    }
    #[test]
    fn kernfelder_v1_lesbar_ohne_metrische_werte_zu_erfinden() {
        let v = serde_json::json!({"version":1,"kamera":"synthetisch","objektiv":"synthetisch","bilder_je_grobschritt":2.5,"quelle":"synthetische zwei Proben","inkrement":10,"abstand_mm":null,"vergroesserung":null,"tiefe_bildzeilen_je_inkrement":null,"tiefe_mm_je_inkrement":null,"atmen_prozent":null,"empfohlene_iso":null,"licht":null,"grenzen":[]});
        let neu: Kalibrierprofil = serde_json::from_value(v.clone()).unwrap();
        neu.pruefen().unwrap();
        let alt: KernfelderV1 = serde_json::from_value(v).unwrap();
        assert_eq!(alt.kamera, neu.kamera);
        assert_eq!(alt.objektiv, neu.objektiv);
        assert_eq!(alt.bilder_je_grobschritt, Some(2.5));
        assert_eq!(alt.quelle, neu.quelle);
        assert_eq!(alt.inkrement, neu.inkrement);
        assert_eq!(neu.tiefe_mm_je_inkrement, None);
    }
}
