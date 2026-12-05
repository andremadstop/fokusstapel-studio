//! Gemeinsame Kachelung der Verfahren Gewichtet und Tiefenkarte.
//!
//! Jede Kachel liest ihre Quellfenster mit einem Rand, der die gesamte Filterkette
//! abdeckt (Laplace 1 px + Messfenster + Glättung). Dadurch hängt jedes Ergebnispixel
//! nur vom Fensterinhalt ab, und die Kachelgröße verändert das Bild nicht (bis auf
//! Float-Rundung der gleitenden Summen). Das Speicherbudget begrenzt die Fenstergröße
//! je Thread wie bei Pyramide (`fusion_pyramide::plan`).
//!
//! Dazu der [`Mischer`] für die Mischung im Laplace-Pyramidenraum (Verfahren Gewichtet): Seine
//! Fenster beginnen auf dem Raster [`MISCH_RASTER`] und haben den Rand [`MISCH_RAND`],
//! dann sieht jede Kachel dieselbe Pyramide wie das ganze Bild.
use crate::{
    fusion_pyramide::boxmittel,
    pipeline::{Fortschritt, Optionen, Stufe},
    pyramide::Ebene,
    Bild, StaplerFehler,
};
use rayon::prelude::*;

/// Kernbereich einer Kachel im Ergebnisraster.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Kachel {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}
/// Gelesener Bereich einschließlich Rand, am Bildrand beschnitten.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fenster {
    pub x0: usize,
    pub y0: usize,
    pub w: usize,
    pub h: usize,
}
impl Kachel {
    pub fn fenster(&self, rand: usize, breite: usize, hoehe: usize) -> Fenster {
        let x0 = self.x.saturating_sub(rand);
        let y0 = self.y.saturating_sub(rand);
        Fenster {
            x0,
            y0,
            w: (self.x + self.w + rand).min(breite) - x0,
            h: (self.y + self.h + rand).min(hoehe) - y0,
        }
    }
    /// Index eines Kernpixels (`xx`, `yy` relativ zur Kachel) im Fenster.
    pub fn im_fenster(&self, f: &Fenster, xx: usize, yy: usize) -> usize {
        (self.y - f.y0 + yy) * f.w + self.x - f.x0 + xx
    }
}

/// Quellen prüfen: mindestens eine, alle gleich groß.
pub(crate) fn quellen_pruefen(quellen: &[Ebene]) -> Result<(usize, usize), StaplerFehler> {
    let erste = quellen
        .first()
        .ok_or_else(|| crate::profil::fehler("Leere Fusion"))?;
    let (w, h) = (erste.breite, erste.hoehe);
    if w == 0 || h == 0 || quellen.iter().any(|q| q.breite != w || q.hoehe != h) {
        return Err(crate::profil::fehler(
            "Quellen haben unterschiedliche oder leere Maße",
        ));
    }
    Ok((w, h))
}

/// Threads und Kernkantenlänge aus dem Budget.
///
/// `fest_je_pixel`: Bytes je Ergebnispixel, die für das ganze Bild gehalten werden.
/// `je_fensterpixel`: Bytes je Fensterpixel und Thread während einer Kachel.
pub(crate) fn plan(
    breite: usize,
    hoehe: usize,
    fest_je_pixel: usize,
    je_fensterpixel: usize,
    rand: usize,
    o: &Optionen,
) -> Result<(usize, usize), StaplerFehler> {
    let fest = breite
        .checked_mul(hoehe)
        .and_then(|v| v.checked_mul(fest_je_pixel))
        .and_then(|v| v.checked_add(1024 * 1024))
        .ok_or_else(|| StaplerFehler::Speicher("Bildmaße zu groß".into()))?;
    let budget = o.speicher_mb as usize * 1024 * 1024;
    let workers = o.threads.clamp(1, 32);
    // Kleinste Kachel samt Rand je Thread; zusammen mit den festen Puffern der Bedarf, den
    // die Fehlermeldung nennt.
    let min_kachel = (2 * rand + 8)
        .checked_mul(2 * rand + 8)
        .and_then(|v| v.checked_mul(workers))
        .and_then(|v| v.checked_mul(je_fensterpixel.max(1)))
        .and_then(|v| v.checked_add(fest))
        .unwrap_or(usize::MAX);
    let zu_wenig = || {
        crate::pipeline::speicher::zu_wenig(
            &format!("Die Verschmelzung von {breite} × {hoehe} px"),
            min_kachel,
            o,
        )
    };
    if budget < fest {
        return Err(zu_wenig());
    }
    let fensterpixel = (budget - fest) / workers / je_fensterpixel.max(1);
    let fensterkante = (fensterpixel as f64).sqrt() as usize;
    if fensterkante < 2 * rand + 8 {
        return Err(zu_wenig());
    }
    let kante = (fensterkante - 2 * rand).min(o.kachel_kante).max(8);
    Ok((workers, kante))
}

/// Fortschritt eines Durchgangs, wenn ein Verfahren mehrere Durchgänge mit derselben
/// Stufe rechnet: meldet `versatz + erledigt` von `gesamt`, damit der Balken nicht
/// zwischen den Durchgängen auf null zurückspringt. Abbruch und Hinweise gehen durch.
pub(crate) struct Teilfortschritt<'a> {
    pub f: &'a dyn Fortschritt,
    pub versatz: u64,
    pub gesamt: u64,
}
impl Fortschritt for Teilfortschritt<'_> {
    fn stufe(&self, stufe: Stufe, erledigt: u64, _: u64) {
        self.f.stufe(stufe, self.versatz + erledigt, self.gesamt);
    }
    fn abgebrochen(&self) -> bool {
        self.f.abgebrochen()
    }
    fn hinweis(&self, text: &str) {
        self.f.hinweis(text);
    }
}

/// Kacheln in fester Reihenfolge (zeilenweise).
pub(crate) fn kacheln(breite: usize, hoehe: usize, kante: usize) -> Vec<Kachel> {
    (0..hoehe)
        .step_by(kante)
        .flat_map(|y| {
            (0..breite).step_by(kante).map(move |x| Kachel {
                x,
                y,
                w: kante.min(breite - x),
                h: kante.min(hoehe - y),
            })
        })
        .collect()
}

/// Rechnet die Kacheln in Gruppen zu `workers` parallel und setzt sie der Reihe nach ein.
pub(crate) fn ausfuehren<T: Send>(
    liste: &[Kachel],
    workers: usize,
    pool: &rayon::ThreadPool,
    f: &dyn Fortschritt,
    stufe: Stufe,
    rechnen: impl Fn(&Kachel) -> Result<T, StaplerFehler> + Sync,
    mut einsetzen: impl FnMut(&Kachel, T),
) -> Result<(), StaplerFehler> {
    let gesamt = liste.len() as u64;
    let mut fertig = 0;
    for gruppe in liste.chunks(workers) {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let ergebnisse: Vec<_> = pool.install(|| gruppe.par_iter().map(&rechnen).collect());
        for (k, e) in gruppe.iter().zip(ergebnisse) {
            einsetzen(k, e?);
            fertig += 1;
            f.stufe(stufe, fertig, gesamt);
        }
    }
    Ok(())
}

fn lum(p: [f32; 3]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}

/// Schärfemaß je Pixel: Mittelwert des quadrierten Laplace-Werts der Luminanz im
/// (2r+1)²-Fenster. Die Wurzel daraus ist der lokale Kontrast der Feinstruktur.
/// Weichzeichnen senkt dieses Maß stark, flache Helligkeitsverläufe tragen nichts bei.
pub(crate) fn schaerfe(b: &Bild, r: usize, f: &dyn Fortschritt) -> Result<Vec<f32>, StaplerFehler> {
    let (w, h) = (b.breite, b.hoehe);
    let l: Vec<f32> = b.rgb.iter().copied().map(lum).collect();
    let mut lap = vec![0.0_f32; w * h];
    lap.par_chunks_mut(w).enumerate().for_each(|(y, zeile)| {
        let oben = y.saturating_sub(1) * w;
        let unten = (y + 1).min(h - 1) * w;
        for (x, v) in zeile.iter_mut().enumerate() {
            let i = y * w + x;
            let d = 4.0 * l[i]
                - l[y * w + x.saturating_sub(1)]
                - l[y * w + (x + 1).min(w - 1)]
                - l[oben + x]
                - l[unten + x];
            *v = d * d;
        }
    });
    boxmittel(&lap, w, h, r, f)
}

/// Stufen der Laplace-Pyramide beim Mischen im Pyramidenraum ([`Mischer`]); die
/// gröbste Stufe hat Zellen von 2³ = 8 px. Gemessen an drei echten Reihen (Verfahren Gewichtet,
/// `fusion_gewichtet`): 3 Stufen ergeben den kleinsten Lichthof-Index, mehr Stufen tauschen
/// tiefe Frequenzen über zu große Strecken (dunkle Flecken mit Farbsaum).
pub(crate) const MISCH_STUFEN: usize = 3;
/// Raster, auf dem Fensterursprünge liegen müssen, damit jede Kachel dieselbe Pyramide
/// sieht wie das ganze Bild (die Expansion leitet ihre Phase vom Ursprung ab).
pub(crate) const MISCH_RASTER: usize = 1 << MISCH_STUFEN;
/// Rand der Pyramide in Pixeln: Verkleinern (5er-Binomial, Stütze 2·(2^L − 1)) und
/// Zusammensetzen (je Stufe ±1 grobe Zelle, Summe < 2^(L+1)) zusammen unter 4 · 2^L.
pub(crate) const MISCH_RAND: usize = 4 * MISCH_RASTER;

/// Auf das nächste Vielfache des Mischrasters aufrunden.
pub(crate) fn auf_raster(v: usize) -> usize {
    v.div_ceil(MISCH_RASTER) * MISCH_RASTER
}

/// Mischt Quellen im Laplace-Pyramidenraum (Burt/Adelson, Gewichte wie bei Mertens als
/// Gauß-Pyramide). Jede Stufe ist eine normierte Faltung: Σ G(wₖ)·Lₖ / Σ G(wₖ).
/// Feine Stufen folgen den Gewichten pixelgenau, grobe Stufen den geglätteten
/// Gewichten der Umgebung. Der flache Grund neben einer kräftigen Kante bekommt seine
/// tiefen Frequenzen (darin steckt der Lichthof) deshalb aus dem Bild, in dem die Kante
/// scharf ist. Eine Quelle nach der anderen, Summen in f64.
pub(crate) struct Mischer {
    masse: Vec<(usize, usize)>,
    zaehler: Vec<Vec<[f64; 3]>>,
    nenner: Vec<Vec<f64>>,
}

impl Mischer {
    pub fn neu(breite: usize, hoehe: usize) -> Self {
        let mut masse = vec![(breite, hoehe)];
        for _ in 0..MISCH_STUFEN {
            let (w, h) = masse[masse.len() - 1];
            masse.push((w.div_ceil(2), h.div_ceil(2)));
        }
        Self {
            zaehler: masse.iter().map(|(w, h)| vec![[0.0; 3]; w * h]).collect(),
            nenner: masse.iter().map(|(w, h)| vec![0.0; w * h]).collect(),
            masse,
        }
    }

    /// Eine Quelle mit ihrem Gewicht je Pixel (nicht negativ, Maße wie `neu`).
    pub fn hinzufuegen(&mut self, quelle: Bild, gewicht: Vec<f64>) {
        let mut g = quelle;
        let mut gw = gewicht;
        for stufe in 0..=MISCH_STUFEN {
            let grob = (stufe < MISCH_STUFEN).then(|| crate::pyramide::halb(&g));
            let zaehler = &mut self.zaehler[stufe];
            let nenner = &mut self.nenner[stufe];
            let w = g.breite;
            zaehler
                .par_chunks_mut(w)
                .zip(nenner.par_chunks_mut(w))
                .enumerate()
                .for_each(|(y, (zz, zn))| {
                    for x in 0..w {
                        let i = y * w + x;
                        let mut v = g.rgb[i];
                        if let Some(c) = &grob {
                            let up = crate::pyramide::expand(c, x, y);
                            for k in 0..3 {
                                v[k] -= up[k];
                            }
                        }
                        let a = gw[i];
                        zn[x] += a;
                        for k in 0..3 {
                            zz[x][k] += a * v[k] as f64;
                        }
                    }
                });
            if let Some(c) = grob {
                gw = halb_skalar(&gw, g.breite, g.hoehe);
                g = c;
            }
        }
    }

    /// Normierte Stufen zusammensetzen.
    pub fn ergebnis(self) -> Bild {
        let stufe = |s: usize| -> Bild {
            let (w, h) = self.masse[s];
            Bild {
                breite: w,
                hoehe: h,
                rgb: self.zaehler[s]
                    .iter()
                    .zip(&self.nenner[s])
                    .map(|(z, n)| {
                        if *n > 0.0 && n.is_finite() {
                            z.map(|v| (v / n) as f32)
                        } else {
                            [0.0; 3]
                        }
                    })
                    .collect(),
            }
        };
        let mut bild = stufe(MISCH_STUFEN);
        for s in (0..MISCH_STUFEN).rev() {
            let mut fein = stufe(s);
            let w = fein.breite;
            fein.rgb
                .par_chunks_mut(w)
                .enumerate()
                .for_each(|(y, zeile)| {
                    for (x, p) in zeile.iter_mut().enumerate() {
                        let up = crate::pyramide::expand(&bild, x, y);
                        for k in 0..3 {
                            p[k] += up[k];
                        }
                    }
                });
            bild = fein;
        }
        bild
    }
}

/// Skalare Fassung von `pyramide::halb` (5er-Binomial, Randwiederholung).
fn halb_skalar(v: &[f64], breite: usize, hoehe: usize) -> Vec<f64> {
    let (w, h) = (breite.div_ceil(2), hoehe.div_ceil(2));
    let k = [1.0_f64, 4.0, 6.0, 4.0, 1.0];
    let mut temp = vec![0.0_f64; w * hoehe];
    temp.par_chunks_mut(w).enumerate().for_each(|(y, zeile)| {
        for (x, z) in zeile.iter_mut().enumerate() {
            let mut s = 0.0;
            for (j, g) in k.iter().enumerate() {
                let xx = (2 * x + j).saturating_sub(2).min(breite - 1);
                s += g * v[y * breite + xx];
            }
            *z = s / 16.0;
        }
    });
    let mut aus = vec![0.0_f64; w * h];
    aus.par_chunks_mut(w).enumerate().for_each(|(y, zeile)| {
        for (x, z) in zeile.iter_mut().enumerate() {
            let mut s = 0.0;
            for (j, g) in k.iter().enumerate() {
                let yy = (2 * y + j).saturating_sub(2).min(hoehe - 1);
                s += g * temp[yy * w + x];
            }
            *z = s / 16.0;
        }
    });
    aus
}

/// Boxmittel der Halbbreite `r` in f64 (wie `fusion_pyramide::boxmittel`: am Rand durch die
/// vorhandene Stütze geteilt). Für Gewichte, deren Dynamik f32 sprengt. Direkt summiert
/// statt gleitend: Gewichte umfassen viele Größenordnungen, eine gleitende Summe (oder
/// Präfixsumme) behielte die Rundung großer Nachbarn und hinge vom Fensterursprung ab.
pub(crate) fn boxmittel64(v: &[f64], w: usize, h: usize, r: usize) -> Vec<f64> {
    let mut tmp = vec![0.0_f64; v.len()];
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, zeile)| {
        let quelle = &v[y * w..(y + 1) * w];
        for (x, z) in zeile.iter_mut().enumerate() {
            let (a, e) = (x.saturating_sub(r), (x + r + 1).min(w));
            *z = quelle[a..e].iter().sum::<f64>() / (e - a) as f64;
        }
    });
    let mut aus = vec![0.0_f64; v.len()];
    aus.par_chunks_mut(w).enumerate().for_each(|(y, zeile)| {
        let (a, e) = (y.saturating_sub(r), (y + r + 1).min(h));
        for (x, z) in zeile.iter_mut().enumerate() {
            let s: f64 = (a..e).map(|yy| tmp[yy * w + x]).sum();
            *z = s / (e - a) as f64;
        }
    });
    aus
}

/// Eigener Pool, wenn die Verfahren außerhalb der Dateipipeline aufgerufen werden.
pub(crate) fn pool(o: &Optionen) -> Result<rayon::ThreadPool, StaplerFehler> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(o.threads)
        .build()
        .map_err(|e| crate::profil::fehler(&format!("Threadpool: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Reicht das Budget nicht, nennt der Fehler Bildmaße, Bedarf und Abhilfe.
    #[test]
    fn zu_kleines_budget_gibt_verstaendliche_meldung() {
        let o = Optionen {
            speicher_mb: 1,
            threads: 2,
            ..Optionen::default()
        };
        let fehler = plan(400, 300, 12, 100, 4, &o).err().map(|f| f.to_string());
        let text = fehler.unwrap_or_default();
        assert!(
            text.starts_with(
                "Speicherbudget prüfen: Die Verschmelzung von 400 × 300 px braucht etwa"
            ),
            "{text}"
        );
        assert!(
            text.contains("eingeplant sind 1 MiB") && text.contains("Was tun:"),
            "{text}"
        );
        // Gegenprobe: mit ausreichendem Budget plant dieselbe Eingabe Kacheln.
        let o = Optionen {
            speicher_mb: 64,
            ..o
        };
        assert!(plan(400, 300, 12, 100, 4, &o).is_ok());
    }
    #[test]
    fn kacheln_decken_das_bild_genau_einmal_ab() {
        let liste = kacheln(37, 20, 8);
        let mut zaehler = vec![0; 37 * 20];
        for k in &liste {
            for y in k.y..k.y + k.h {
                for x in k.x..k.x + k.w {
                    zaehler[y * 37 + x] += 1;
                }
            }
        }
        assert!(zaehler.iter().all(|c| *c == 1));
    }
    #[test]
    fn fenster_wird_am_bildrand_beschnitten() {
        let k = Kachel {
            x: 0,
            y: 8,
            w: 8,
            h: 8,
        };
        let f = k.fenster(5, 12, 20);
        assert_eq!((f.x0, f.y0, f.w, f.h), (0, 3, 12, 17));
        assert_eq!(k.im_fenster(&f, 0, 0), 5 * 12);
    }
}
