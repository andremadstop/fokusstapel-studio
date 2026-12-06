//! ECC als Maximierung der zentrierten, normierten Kreuzkorrelation.
//! Projektierte Jacobi-Matrix entfernt Helligkeitsversatz und Verstärkung.
use super::{Aehnlichkeit, Grau};
use crate::{
    numerik::{loesen, normal},
    pipeline::{Fortschritt, Stufe},
    profil::{fehler, Profil},
    Bild, StaplerFehler,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Grenzen {
    pub massstab_prozent: f64,
    pub verschiebung_breite_prozent: f64,
    pub rotation_grad: f64,
    pub korrelation_min: f64,
}
impl Default for Grenzen {
    fn default() -> Self {
        Self {
            massstab_prozent: 0.3,
            verschiebung_breite_prozent: 0.2,
            rotation_grad: 0.1,
            korrelation_min: 0.8,
        }
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Residuum {
    pub massstab_prozent: f64,
    pub verschiebung_px: [f64; 2],
    pub rotation_grad: f64,
    pub korrelation: f64,
    pub angewendet: bool,
    pub grund: Option<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct Registrierung {
    pub transformationen: Vec<Aehnlichkeit>,
    pub wanderung: Vec<Residuum>,
    pub kritisch: bool,
    pub maximum_massstab_prozent: f64,
    pub maximum_verschiebung_px: f64,
    pub trend_verschiebung_px_je_bild: [f64; 2],
    /// Nullbasierte Indizes der Aufnahmen, die nicht gestapelt werden: Die Messung war
    /// verlässlich (Korrelation über der Mindestgrenze, Kette ungebrochen), lag aber
    /// außerhalb der Grenzen, und kein geprüfter Profilwert ersetzt sie
    /// (`transformationen` enthält für sie nur die nachweislich falsche Vorgabe).
    #[serde(default)]
    pub verworfen: Vec<usize>,
}

/// Grund im [`Residuum`], wenn die Messung gelang, aber eine Grenze verletzte (im
/// Unterschied zu einem Fehler der Messung selbst).
pub const GRENZE_VERLETZT: &str = "Residuum-Grenze oder Mindestkorrelation verletzt";

pub fn ecc(
    referenz: &Bild,
    quelle: &Bild,
    start: Aehnlichkeit,
) -> Result<(Aehnlichkeit, f64), StaplerFehler> {
    start.pruefen()?;
    let (mut r, mut q) = (Grau::bild(referenz)?, Grau::bild(quelle)?);
    if r.w != q.w || r.h != q.h || r.w.min(r.h) < 16 {
        return Err(fehler("ECC benötigt gleiche Bildmaße, mindestens 16 Pixel"));
    }
    let mut faktor = 1.0;
    while r.w.max(r.h) > 2048 {
        r = r.halb();
        q = q.halb();
        faktor *= 2.0;
    }
    let mut stufen = vec![(r, q)];
    while stufen
        .last()
        .is_some_and(|(r, _)| r.w.max(r.h) > 256 && r.w.min(r.h) >= 32)
    {
        let (r, q) = &stufen[stufen.len() - 1];
        stufen.push((r.halb(), q.halb()));
    }
    let mut t = start;
    let mut corr = 0.0;
    for (level, (r, q)) in stufen.iter().enumerate().rev() {
        let f = faktor * 2.0_f64.powi(level as i32);
        t.tx /= f;
        t.ty /= f;
        (t, corr) = optimieren(r, q, t)?;
        t.tx *= f;
        t.ty *= f;
    }
    Ok((t, corr))
}

type Probe = (f64, f64, [f64; 4]);
fn proben(r: &Grau, q: &Grau, t: Aehnlichkeit) -> Vec<Probe> {
    let mut out = Vec::new();
    let schritt = (r.w.max(r.h) / 512).max(1);
    for y in (3..r.h - 3).step_by(schritt) {
        for x in (3..r.w - 3).step_by(schritt) {
            let (u, v) = (
                x as f64 - (r.w - 1) as f64 / 2.0,
                y as f64 - (r.h - 1) as f64 / 2.0,
            );
            let p = t.punkt([u, v]);
            let (xx, yy) = (p[0] + (q.w - 1) as f64 / 2.0, p[1] + (q.h - 1) as f64 / 2.0);
            if let (Some(z), Some(xp), Some(xm), Some(yp), Some(ym)) = (
                q.wert(xx, yy),
                q.wert(xx + 1.0, yy),
                q.wert(xx - 1.0, yy),
                q.wert(xx, yy + 1.0),
                q.wert(xx, yy - 1.0),
            ) {
                let (gx, gy) = ((xp - xm) / 2.0, (yp - ym) / 2.0);
                out.push((
                    r.p[y * r.w + x],
                    z,
                    [gx * u + gy * v, -gx * v + gy * u, gx, gy],
                ));
            }
        }
    }
    out
}
fn optimieren(
    r: &Grau,
    q: &Grau,
    mut t: Aehnlichkeit,
) -> Result<(Aehnlichkeit, f64), StaplerFehler> {
    let mut letzte = -1.0;
    for _ in 0..60 {
        let p = proben(r, q, t);
        if p.len() < 64
            || p.len() * 3 < ((r.w - 6) * (r.h - 6)) / ((r.w.max(r.h) / 512).max(1).pow(2))
        {
            return Err(fehler("ECC: zu wenig Überlappung"));
        }
        let n = p.len() as f64;
        let mr = p.iter().map(|p| p.0).sum::<f64>() / n;
        let mq = p.iter().map(|p| p.1).sum::<f64>() / n;
        let sr = p.iter().map(|p| (p.0 - mr).powi(2)).sum::<f64>().sqrt();
        let sq = p.iter().map(|p| (p.1 - mq).powi(2)).sum::<f64>().sqrt();
        if sr < 1e-6 || sq < 1e-6 {
            return Err(fehler("ECC: Bild ohne messbaren Kontrast"));
        }
        let corr = p
            .iter()
            .map(|p| (p.0 - mr) * (p.1 - mq) / (sr * sq))
            .sum::<f64>();
        let mut mittel = [0.0; 4];
        let mut projektion = [0.0; 4];
        for z in &p {
            for k in 0..4 {
                mittel[k] += z.2[k] / n;
                projektion[k] += z.2[k] * (z.1 - mq) / sq;
            }
        }
        let mut a = [[0.0; 4]; 4];
        let mut b = [0.0; 4];
        for z in &p {
            let j = std::array::from_fn(|k| {
                (z.2[k] - mittel[k] - (z.1 - mq) / sq * projektion[k]) / sq
            });
            normal(&mut a, &mut b, j, (z.0 - mr) / sr - (z.1 - mq) / sq);
        }
        let d = loesen(a, b).ok_or_else(|| fehler("ECC: singuläre Bildstruktur"))?;
        if (corr - letzte).abs() < 1e-10 {
            return Ok((t, corr));
        }
        letzte = corr;
        let mut akzeptiert = false;
        for f in [1.0, 0.5, 0.25, 0.125, 0.0625] {
            let cand = Aehnlichkeit {
                a: t.a + f * d[0],
                b: t.b + f * d[1],
                tx: t.tx + f * d[2],
                ty: t.ty + f * d[3],
            };
            if cand.pruefen().is_err() {
                continue;
            }
            let pp = proben(r, q, cand);
            // Gleiche Stützstellen im Inneren; am Rand zusätzlich Mindestüberlappung.
            if pp.len() < p.len() * 9 / 10 {
                continue;
            }
            let nn = pp.len() as f64;
            let ar = pp.iter().map(|z| z.0).sum::<f64>() / nn;
            let aq = pp.iter().map(|z| z.1).sum::<f64>() / nn;
            let den = (pp.iter().map(|z| (z.0 - ar).powi(2)).sum::<f64>()
                * pp.iter().map(|z| (z.1 - aq).powi(2)).sum::<f64>())
            .sqrt();
            let c = pp.iter().map(|z| (z.0 - ar) * (z.1 - aq)).sum::<f64>() / den;
            if c > corr {
                t = cand;
                akzeptiert = true;
                break;
            }
        }
        if !akzeptiert {
            return Ok((t, corr));
        }
    }
    Ok((t, letzte))
}

/// Startwert und Ergebnis (Transformation, Korrelation) oder Fehlertext einer Paarmessung.
type Paarmessung = (Aehnlichkeit, Result<(Aehnlichkeit, f64), String>);

pub fn registrieren(
    bilder: &[Bild],
    profil: Option<&Profil>,
    grenzen: Grenzen,
) -> Result<Registrierung, StaplerFehler> {
    registrieren_mit(
        bilder,
        profil,
        grenzen,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

/// Wie [`registrieren`], meldet aber nach jedem Bildpaar den Fortschritt
/// (`Stufe::Ausrichten`) und bricht ab, sobald `f` es verlangt.
pub fn registrieren_mit(
    bilder: &[Bild],
    profil: Option<&Profil>,
    grenzen: Grenzen,
    f: &dyn Fortschritt,
) -> Result<Registrierung, StaplerFehler> {
    if bilder.len() < 2 {
        return Err(fehler("Mindestens zwei Bilder erforderlich"));
    }
    if [
        grenzen.massstab_prozent,
        grenzen.verschiebung_breite_prozent,
        grenzen.rotation_grad,
    ]
    .iter()
    .any(|v| !v.is_finite() || *v < 0.0)
        || !(-1.0..=1.0).contains(&grenzen.korrelation_min)
    {
        return Err(fehler("Ungültige Residuum-Grenzen"));
    }
    let mut priors = vec![Aehnlichkeit::default(); bilder.len()];
    if let Some(p) = profil {
        if p.bildmasse != Some([bilder[0].breite, bilder[0].hoehe]) {
            return Err(fehler("Profil-Bildmaße stimmen nicht überein"));
        }
        for (i, t) in priors.iter_mut().enumerate() {
            *t = p.transformation(i)?;
        }
        let inv = priors[0].invers();
        for t in &mut priors {
            *t = t.nach(inv);
        }
    }
    let mut out = Registrierung {
        transformationen: vec![Aehnlichkeit::default()],
        wanderung: Vec::new(),
        kritisch: false,
        maximum_massstab_prozent: 0.0,
        maximum_verschiebung_px: 0.0,
        trend_verschiebung_px_je_bild: [0.0; 2],
        verworfen: Vec::new(),
    };
    // Die Paarmessungen hängen nur von den Startwerten ab, nicht voneinander: parallel
    // im aktuellen rayon-Pool messen (die Pipeline begrenzt ihn nach Speicherbudget,
    // andere Aufrufer nutzen den globalen Pool), danach in fester Reihenfolge
    // verketten. Das Ergebnis ist dasselbe wie nacheinander gemessen. Der Zähler unter
    // der Sperre hält die Fortschrittsmeldungen aufsteigend (eine Meldung je Paar).
    // Nach einem Abbruch laufende Messungen werden verworfen und nicht mehr gemeldet.
    let gesamt = (bilder.len() - 1) as u64;
    let erledigt = std::sync::Mutex::new(0_u64);
    let messungen: Vec<Option<Paarmessung>> = (1..bilder.len())
        .into_par_iter()
        .map(|i| {
            if f.abgebrochen() {
                return None;
            }
            let start = priors[i].nach(priors[i - 1].invers());
            let messung = ecc(&bilder[i - 1], &bilder[i], start).map_err(|e| e.to_string());
            if f.abgebrochen() {
                return None;
            }
            let mut n = erledigt
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Unter der Sperre noch einmal prüfen: Ein Abbruch kann in der Meldung
            // eines anderen Paars gesetzt worden sein, während dieses auf die Sperre
            // wartete; sonst käme danach noch eine Meldung (bis „fertig“).
            if f.abgebrochen() {
                return None;
            }
            *n += 1;
            f.stufe(Stufe::Ausrichten, *n, gesamt);
            Some((start, messung))
        })
        .collect();
    if f.abgebrochen() {
        return Err(StaplerFehler::Abgebrochen);
    }
    let mut gemessen = Aehnlichkeit::default();
    let mut kette_gueltig = true;
    for messung in messungen {
        let Some((start, result)) = messung else {
            return Err(StaplerFehler::Abgebrochen);
        };
        let i = out.transformationen.len();
        let (t, c, grund) = match result {
            Ok((t, c)) => (t, c, None),
            Err(e) => (start, 0.0, Some(e)),
        };
        kette_gueltig &= grund.is_none();
        let global = t.nach(gemessen);
        gemessen = global;
        let delta = global.nach(priors[i].invers());
        let scale = (delta.massstab() - 1.0) * 100.0;
        let angle = delta.b.atan2(delta.a).to_degrees();
        let shift = delta.tx.hypot(delta.ty);
        let ok = kette_gueltig
            && grund.is_none()
            && scale.abs() <= grenzen.massstab_prozent
            && angle.abs() <= grenzen.rotation_grad
            && shift <= grenzen.verschiebung_breite_prozent / 100.0 * bilder[0].breite as f64
            && c >= grenzen.korrelation_min;
        out.kritisch |= !ok;
        out.maximum_massstab_prozent = out.maximum_massstab_prozent.max(scale.abs());
        out.maximum_verschiebung_px = out.maximum_verschiebung_px.max(shift);
        out.wanderung.push(Residuum {
            massstab_prozent: scale,
            verschiebung_px: [delta.tx, delta.ty],
            rotation_grad: angle,
            korrelation: c,
            angewendet: ok,
            grund: if ok {
                None
            } else {
                Some(grund.unwrap_or_else(|| GRENZE_VERLETZT.into()))
            },
        });
        // Diagnosekette getrennt von den tatsächlich angewendeten Transformationen.
        out.transformationen
            .push(if ok { global } else { priors[i] });
    }
    let n = out.wanderung.len() as f64;
    if let Some(last) = out.wanderung.last() {
        out.trend_verschiebung_px_je_bild = last.verschiebung_px.map(|v| v / n);
    }
    Ok(out)
}
