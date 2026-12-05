use crate::{
    geometrie::Aehnlichkeit,
    numerik::{loesen, normal},
    profil::fehler,
    StaplerFehler,
};
pub(super) struct Paar {
    pub u: [f64; 2],
    pub v: [f64; 2],
    pub pruefen: bool,
}
pub(super) fn abbilden(p: [f64; 10], u: [f64; 2]) -> [f64; 2] {
    let den = 1.0 + p[6] * u[0] + p[7] * u[1];
    let x = (p[0] * u[0] + p[1] * u[1] + p[2]) / den;
    let y = (p[3] * u[0] + p[4] * u[1] + p[5]) / den;
    let r = x * x + y * y;
    let f = 1.0 + p[8] * r + p[9] * r * r;
    [x * f, y * f]
}
pub(super) fn anpassen(pairs: &[Paar], mut p: [f64; 10]) -> Result<[f64; 10], StaplerFehler> {
    let cost = |p| {
        pairs
            .iter()
            .filter(|z| !z.pruefen)
            .map(|z| {
                let v = abbilden(p, z.u);
                (v[0] - z.v[0]).powi(2) + (v[1] - z.v[1]).powi(2)
            })
            .sum::<f64>()
    };
    let mut lambda = 1e-7;
    for _ in 0..80 {
        let mut a = [[0.0; 10]; 10];
        let mut b = [0.0; 10];
        for z in pairs.iter().filter(|z| !z.pruefen) {
            let v = abbilden(p, z.u);
            let mut j = [[0.0; 10]; 2];
            for k in 0..10 {
                let mut pp = p;
                pp[k] += 1e-6;
                let vv = abbilden(pp, z.u);
                for d in 0..2 {
                    j[d][k] = (vv[d] - v[d]) / 1e-6;
                }
            }
            for d in 0..2 {
                normal(&mut a, &mut b, j[d], z.v[d] - v[d]);
            }
        }
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += lambda;
        }
        let delta = loesen(a, b).ok_or_else(|| fehler("Punktraster-Fit singulär"))?;
        let cand = std::array::from_fn(|k| p[k] + delta[k]);
        let old = cost(p);
        let new = cost(cand);
        if new.is_finite() && new < old {
            p = cand;
            lambda = (lambda * 0.2).max(1e-14);
            if old - new < 1e-16 {
                break;
            }
        } else {
            lambda *= 10.0;
            if lambda > 1e4 {
                break;
            }
        }
    }
    if p.iter().any(|v| !v.is_finite()) || cost(p) > 1.0 {
        return Err(fehler("Punktraster-Fit divergiert"));
    }
    Ok(p)
}
pub(super) fn residuum(pairs: &[Paar], p: [f64; 10], norm: f64) -> (f64, f64) {
    let test: Vec<_> = pairs.iter().filter(|z| z.pruefen).collect();
    let n = test.len() as f64;
    let squared = test
        .iter()
        .map(|z| {
            let v = abbilden(p, z.u);
            (v[0] - z.v[0]).powi(2) + (v[1] - z.v[1]).powi(2)
        })
        .sum::<f64>();
    // Unabhängiger Ähnlichkeitsfit nur auf den zurückgehaltenen Punkten:
    // translationfreie relative Maßstabsabweichung Modell → Beobachtung.
    let predictions: Vec<_> = test.iter().map(|z| abbilden(p, z.u)).collect();
    let mp: [f64; 2] = std::array::from_fn(|d| predictions.iter().map(|v| v[d]).sum::<f64>() / n);
    let mv: [f64; 2] = std::array::from_fn(|d| test.iter().map(|z| z.v[d]).sum::<f64>() / n);
    let (mut dot, mut cross, mut radius) = (0.0, 0.0, 0.0);
    for (z, v) in test.iter().zip(predictions) {
        let (x, y) = (v[0] - mp[0], v[1] - mp[1]);
        let (u, v) = (z.v[0] - mv[0], z.v[1] - mv[1]);
        dot += x * u + y * v;
        cross += x * v - y * u;
        radius += x * x + y * y;
    }
    (
        (squared / n).sqrt() * norm,
        100.0 * (dot.hypot(cross) / radius.max(1e-20) - 1.0).abs(),
    )
}
pub(super) fn aehnlichkeit(p: [f64; 10], norm: f64) -> Aehnlichkeit {
    // Lokale Homographie ohne radiale Verzerrung. Verzerrung wird nur berichtet.
    Aehnlichkeit {
        a: (p[0] - p[2] * p[6] + p[4] - p[5] * p[7]) / 2.0,
        b: (p[3] - p[5] * p[6] - p[1] + p[2] * p[7]) / 2.0,
        tx: p[2] * norm,
        ty: p[5] * norm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn massstabsgrenze_ist_unabhaengig_vom_pixelresiduum() {
        let p = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let pairs: Vec<_> = (-3..=3)
            .map(|i| Paar {
                u: [i as f64 * 0.1, 0.2],
                v: [i as f64 * 0.101 + 0.01, 0.202],
                pruefen: true,
            })
            .collect();
        let (px, scale) = residuum(&pairs, p, 10.0);
        assert!(px < 3.0);
        assert!((scale - 1.0).abs() < 1e-10);
    }
}
