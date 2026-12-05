//! Registrierung fertiger Stapel und Quellbilder aufeinander (Prüfstand).
//!
//! Modell: Ähnlichkeitsabbildung (Maßstab, Drehung, Verschiebung) von einem
//! kanonischen Rahmen in die Pixelkoordinaten eines Bildes, Pixelmitten bei
//! ganzzahligen Koordinaten. Schätzung: Startwert aus den Momenten des hellen
//! Motivs vor dunklem Grund, danach Gauss-Newton (Lucas-Kanade, vorwärts-additiv)
//! mit Verstärkung und Versatz als photometrische Parameter auf einer Pyramide
//! 256 px bis zur vollen Auflösung. Kein optischer Fluss, keine lokale Verzerrung.
use crate::{Ergebnis, Messbild};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// `x' = a·x − b·y + tx`, `y' = b·x + a·y + ty`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aehnlichkeit {
    pub a: f64,
    pub b: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Aehnlichkeit {
    pub const IDENTITAET: Self = Self {
        a: 1.0,
        b: 0.0,
        tx: 0.0,
        ty: 0.0,
    };
    pub fn anwenden(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x - self.b * y + self.tx,
            self.b * x + self.a * y + self.ty,
        )
    }
    pub fn massstab(&self) -> f64 {
        self.a.hypot(self.b)
    }
    pub fn drehung_grad(&self) -> f64 {
        self.b.atan2(self.a).to_degrees()
    }
    pub fn inverse(&self) -> Self {
        let d = self.a * self.a + self.b * self.b;
        let (a, b) = (self.a / d, -self.b / d);
        Self {
            a,
            b,
            tx: -(a * self.tx - b * self.ty),
            ty: -(b * self.tx + a * self.ty),
        }
    }
    /// Erst `innen`, dann `self`.
    pub fn nach(&self, innen: &Self) -> Self {
        Self {
            a: self.a * innen.a - self.b * innen.b,
            b: self.b * innen.a + self.a * innen.b,
            tx: self.a * innen.tx - self.b * innen.ty + self.tx,
            ty: self.b * innen.tx + self.a * innen.ty + self.ty,
        }
    }
}

/// Luminanz in 0..1 als f32-Raster.
#[derive(Clone, Debug)]
pub struct Grau {
    pub breite: usize,
    pub hoehe: usize,
    pub werte: Vec<f32>,
}

impl Grau {
    pub fn aus_messbild(bild: &Messbild) -> Self {
        Self {
            breite: bild.width() as usize,
            hoehe: bild.height() as usize,
            werte: crate::luminanz(bild),
        }
    }
    pub fn wert(&self, x: usize, y: usize) -> f32 {
        self.werte[y * self.breite + x]
    }
    /// Bilinear; `None` außerhalb (mit `rand` Pixel Sicherheitsabstand).
    pub fn bilinear(&self, x: f64, y: f64, rand: f64) -> Option<f32> {
        if !(x >= rand
            && y >= rand
            && x <= self.breite as f64 - 1.0 - rand
            && y <= self.hoehe as f64 - 1.0 - rand)
        {
            return None;
        }
        let x0 = (x.floor() as usize).min(self.breite - 2);
        let y0 = (y.floor() as usize).min(self.hoehe - 2);
        let fx = (x - x0 as f64) as f32;
        let fy = (y - y0 as f64) as f32;
        let i = y0 * self.breite + x0;
        let w = &self.werte;
        let oben = w[i] + (w[i + 1] - w[i]) * fx;
        let unten = w[i + self.breite] + (w[i + self.breite + 1] - w[i + self.breite]) * fx;
        Some(oben + (unten - oben) * fy)
    }
    /// Mittelwert über `k × k`-Blöcke; Rest am Rand wird verworfen.
    pub fn verkleinern(&self, k: usize) -> Self {
        let k = k.max(1);
        let (bw, bh) = (self.breite / k, self.hoehe / k);
        let werte = (0..bh)
            .into_par_iter()
            .flat_map_iter(|by| {
                (0..bw).map(move |bx| {
                    let mut s = 0.0f32;
                    for y in by * k..by * k + k {
                        let zeile = &self.werte[y * self.breite + bx * k..][..k];
                        s += zeile.iter().sum::<f32>();
                    }
                    s / (k * k) as f32
                })
            })
            .collect();
        Self {
            breite: bw,
            hoehe: bh,
            werte,
        }
    }
    /// Separable Binomial-/Gaußglättung mit σ ≈ `sigma`.
    pub fn glaetten(&self, sigma: f32) -> Self {
        let r = (sigma * 3.0).ceil().max(1.0) as isize;
        let kern: Vec<f32> = (-r..=r)
            .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
            .collect();
        let summe: f32 = kern.iter().sum();
        let kern: Vec<f32> = kern.iter().map(|v| v / summe).collect();
        let (w, h) = (self.breite as isize, self.hoehe as isize);
        let falten = |quelle: &[f32], horizontal: bool| -> Vec<f32> {
            (0..h)
                .into_par_iter()
                .flat_map_iter(|y| {
                    let kern = &kern;
                    (0..w).map(move |x| {
                        let mut s = 0.0;
                        for (j, k) in kern.iter().enumerate() {
                            let d = j as isize - r;
                            let (xx, yy) = if horizontal {
                                ((x + d).clamp(0, w - 1), y)
                            } else {
                                (x, (y + d).clamp(0, h - 1))
                            };
                            s += k * quelle[(yy * w + xx) as usize];
                        }
                        s
                    })
                })
                .collect()
        };
        let zwischen = falten(&self.werte, true);
        Self {
            breite: self.breite,
            hoehe: self.hoehe,
            werte: falten(&zwischen, false),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Registrierung {
    /// Kanonischer Rahmen → Bildpixel.
    pub abbildung: Aehnlichkeit,
    pub massstab: f64,
    pub drehung_grad: f64,
    pub verstaerkung: f64,
    pub versatz: f64,
    /// Normierte Kreuzkorrelation auf der feinsten Ebene (geglättet).
    pub ncc: f64,
    /// Effektive Kantenlänge der feinsten Ebene in Pixeln.
    pub feinste_ebene_px: usize,
    pub iterationen: usize,
    /// Feinste Stufe vor der Iterationsgrenze konvergiert (Schritt < 0,02 px).
    pub konvergiert: bool,
}

fn momente(g: &Grau) -> Option<(f64, f64, f64)> {
    let mut sortiert = g.werte.clone();
    sortiert.sort_unstable_by(f32::total_cmp);
    let grund = sortiert[sortiert.len() / 2];
    let hoch = sortiert[(sortiert.len() as f64 * 0.995) as usize];
    let schwelle = grund + 0.25 * (hoch - grund);
    let (mut n, mut sx, mut sy) = (0.0f64, 0.0, 0.0);
    for y in 0..g.hoehe {
        for x in 0..g.breite {
            if g.wert(x, y) > schwelle {
                n += 1.0;
                sx += x as f64;
                sy += y as f64;
            }
        }
    }
    if n < 10.0 {
        return None;
    }
    let (cx, cy) = (sx / n, sy / n);
    let mut v = 0.0;
    for y in 0..g.hoehe {
        for x in 0..g.breite {
            if g.wert(x, y) > schwelle {
                v += (x as f64 - cx).powi(2) + (y as f64 - cy).powi(2);
            }
        }
    }
    Some((cx, cy, (v / n).sqrt()))
}

/// Löst ein symmetrisches 6×6-System per Gauß-Elimination mit Pivotsuche.
fn loesen(mut m: [[f64; 7]; 6]) -> Option<[f64; 6]> {
    for s in 0..6 {
        let p = (s..6).max_by(|&i, &j| m[i][s].abs().total_cmp(&m[j][s].abs()))?;
        if m[p][s].abs() < 1e-18 {
            return None;
        }
        m.swap(s, p);
        for z in s + 1..6 {
            let f = m[z][s] / m[s][s];
            let pivot = m[s];
            for (ziel, quelle) in m[z].iter_mut().zip(pivot).skip(s) {
                *ziel -= f * quelle;
            }
        }
    }
    let mut x = [0.0; 6];
    for s in (0..6).rev() {
        let mut v = m[s][6];
        for k in s + 1..6 {
            v -= m[s][k] * x[k];
        }
        x[s] = v / m[s][s];
    }
    Some(x)
}

struct Ebene<'a> {
    referenz: &'a Grau,
    bild: &'a Grau,
    /// Vollauflösung je Ebenenpixel (Referenz bzw. Bild).
    k_ref: f64,
    k_bild: f64,
}

impl Ebene<'_> {
    fn voll_ref(&self, u: usize) -> f64 {
        (u as f64 + 0.5) * self.k_ref - 0.5
    }
    fn ebene_bild(&self, x: f64) -> f64 {
        (x + 0.5) / self.k_bild - 0.5
    }
    /// Ein Gauss-Newton-Schritt; liefert Normalgleichungen und Fehlersumme.
    fn schritt(&self, t: &Aehnlichkeit, g: f64, o: f64) -> Option<([f64; 6], f64, usize)> {
        let r = self.referenz;
        let teil = (1..r.hoehe - 1)
            .into_par_iter()
            .map(|v| {
                let mut m = [[0.0f64; 7]; 6];
                let mut fehler = 0.0;
                let mut n = 0usize;
                for u in 1..r.breite - 1 {
                    let (x, y) = (self.voll_ref(u), self.voll_ref(v));
                    let (xb, yb) = t.anwenden(x, y);
                    let (ub, vb) = (self.ebene_bild(xb), self.ebene_bild(yb));
                    let (Some(i), Some(il), Some(ir), Some(io), Some(iu)) = (
                        self.bild.bilinear(ub, vb, 1.0),
                        self.bild.bilinear(ub - 1.0, vb, 0.0),
                        self.bild.bilinear(ub + 1.0, vb, 0.0),
                        self.bild.bilinear(ub, vb - 1.0, 0.0),
                        self.bild.bilinear(ub, vb + 1.0, 0.0),
                    ) else {
                        continue;
                    };
                    let rv = f64::from(r.wert(u, v));
                    let res = f64::from(i) - (g * rv + o);
                    let gx = f64::from(ir - il) * 0.5 / self.k_bild;
                    let gy = f64::from(iu - io) * 0.5 / self.k_bild;
                    let j = [gx * x + gy * y, -gx * y + gy * x, gx, gy, -rv, -1.0];
                    for a in 0..6 {
                        for b in 0..6 {
                            m[a][b] += j[a] * j[b];
                        }
                        m[a][6] -= j[a] * res;
                    }
                    fehler += res * res;
                    n += 1;
                }
                (m, fehler, n)
            })
            .reduce(
                || ([[0.0; 7]; 6], 0.0, 0),
                |mut a, b| {
                    for z in 0..6 {
                        for s in 0..7 {
                            a.0[z][s] += b.0[z][s];
                        }
                    }
                    (a.0, a.1 + b.1, a.2 + b.2)
                },
            );
        if teil.2 < 100 {
            return None;
        }
        // Skalierung der Parameter für eine stabile Pivotwahl.
        let skala = [1.0e3, 1.0e3, 1.0, 1.0, 1.0, 1.0];
        let mut m = teil.0;
        for z in 0..6 {
            for s in 0..6 {
                m[z][s] /= skala[z] * skala[s];
            }
            m[z][6] /= skala[z];
            m[z][z] *= 1.0 + 1e-9;
        }
        let d = loesen(m)?;
        Some((
            std::array::from_fn(|i| d[i] / skala[i]),
            teil.1 / teil.2 as f64,
            teil.2,
        ))
    }
    fn ncc(&self, t: &Aehnlichkeit) -> f64 {
        let r = self.referenz;
        let mut paare = Vec::new();
        let schritt = (r.breite.max(r.hoehe) / 2048).max(1);
        for v in (0..r.hoehe).step_by(schritt) {
            for u in (0..r.breite).step_by(schritt) {
                let (xb, yb) = t.anwenden(self.voll_ref(u), self.voll_ref(v));
                if let Some(i) = self
                    .bild
                    .bilinear(self.ebene_bild(xb), self.ebene_bild(yb), 0.0)
                {
                    paare.push((f64::from(r.wert(u, v)), f64::from(i)));
                }
            }
        }
        ncc_paare(&paare)
    }
}

pub fn ncc_paare(paare: &[(f64, f64)]) -> f64 {
    let n = paare.len().max(1) as f64;
    let (ma, mb) = paare
        .iter()
        .fold((0.0, 0.0), |s, p| (s.0 + p.0 / n, s.1 + p.1 / n));
    let (mut c, mut va, mut vb) = (0.0, 0.0, 0.0);
    for (a, b) in paare {
        c += (a - ma) * (b - mb);
        va += (a - ma).powi(2);
        vb += (b - mb).powi(2);
    }
    c / (va * vb).sqrt().max(1e-30)
}

/// Schätzt die Abbildung Referenzrahmen → Bildrahmen. `start` überschreibt den
/// Momentenstartwert (z. B. aus einer Nachbarregistrierung).
pub fn registrieren(
    referenz: &Grau,
    bild: &Grau,
    start: Option<Aehnlichkeit>,
) -> Ergebnis<Registrierung> {
    let lang = referenz.breite.max(referenz.hoehe);
    let stufen = [256usize, 512, 1024, 2048, 4096, usize::MAX];
    let mut t = start;
    let mut g = 1.0;
    let mut o = 0.0;
    let mut iterationen = 0;
    let mut letzte = None;
    let mut konvergiert = false;
    for (stufe, &ziel) in stufen.iter().enumerate() {
        let k = if ziel == usize::MAX {
            1
        } else {
            lang.div_ceil(ziel).max(1)
        };
        let sigma = if stufe == 0 { 2.0 } else { 1.0 };
        let r = referenz.verkleinern(k).glaetten(sigma);
        let b = bild.verkleinern(k).glaetten(sigma);
        if t.is_none() {
            let (cr, cb) = (
                momente(&r).ok_or("Referenz ohne hellen Motivbereich")?,
                momente(&b).ok_or("Bild ohne hellen Motivbereich")?,
            );
            let s = cb.2 / cr.2;
            let (kr, kb) = (k as f64, k as f64);
            // Schwerpunkt in Vollauflösung abbilden.
            let (xr, yr) = ((cr.0 + 0.5) * kr - 0.5, (cr.1 + 0.5) * kr - 0.5);
            let (xb, yb) = ((cb.0 + 0.5) * kb - 0.5, (cb.1 + 0.5) * kb - 0.5);
            t = Some(Aehnlichkeit {
                a: s,
                b: 0.0,
                tx: xb - s * xr,
                ty: yb - s * yr,
            });
        }
        let mut akt = t.ok_or("kein Startwert")?;
        let ebene = Ebene {
            referenz: &r,
            bild: &b,
            k_ref: k as f64,
            k_bild: k as f64,
        };
        konvergiert = false;
        for _ in 0..if k <= 2 { 15 } else { 60 } {
            let Some((d, _, _)) = ebene.schritt(&akt, g, o) else {
                return Err("Registrierung: zu wenig Überdeckung".into());
            };
            iterationen += 1;
            akt.a += d[0];
            akt.b += d[1];
            akt.tx += d[2];
            akt.ty += d[3];
            g += d[4];
            o += d[5];
            let bewegung = (d[0].abs() + d[1].abs()) * lang as f64 + d[2].abs() + d[3].abs();
            if bewegung < 0.02 * k as f64 {
                konvergiert = true;
                break;
            }
        }
        t = Some(akt);
        if stufe == stufen.len() - 1 {
            letzte = Some((ebene.ncc(&akt), r.breite.max(r.hoehe)));
        }
    }
    let t = t.ok_or("keine Abbildung")?;
    let (ncc, px) = letzte.ok_or("keine Ebene")?;
    if !(t.massstab().is_finite() && (0.5..2.0).contains(&t.massstab())) {
        return Err(format!(
            "Registrierung divergiert (Maßstab {})",
            t.massstab()
        ));
    }
    Ok(Registrierung {
        abbildung: t,
        massstab: t.massstab(),
        drehung_grad: t.drehung_grad(),
        verstaerkung: g,
        versatz: o,
        ncc,
        feinste_ebene_px: px,
        iterationen,
        konvergiert,
    })
}

/// Restversatz in Vollauflösung: verschiebungsfreie Feinschätzung eines bereits
/// abgebildeten Ausschnitts `bild` gegen `referenz` (gleiche Größe). Liefert die
/// Verschiebung der Ausschnittmitte in Pixeln (dx, dy) oder `None`, wenn die
/// Schätzung nicht konvergiert oder zu wenig Struktur hat.
pub fn restversatz(referenz: &Grau, bild: &Grau) -> Option<(f64, f64)> {
    let r = referenz.glaetten(1.0);
    let b = bild.glaetten(1.0);
    let ebene = Ebene {
        referenz: &r,
        bild: &b,
        k_ref: 1.0,
        k_bild: 1.0,
    };
    let mut t = Aehnlichkeit::IDENTITAET;
    let (mut g, mut o) = (1.0, 0.0);
    let lang = r.breite.max(r.hoehe) as f64;
    for _ in 0..40 {
        let (d, _, _) = ebene.schritt(&t, g, o)?;
        t.a += d[0];
        t.b += d[1];
        t.tx += d[2];
        t.ty += d[3];
        g += d[4];
        o += d[5];
        if (d[0].abs() + d[1].abs()) * lang + d[2].abs() + d[3].abs() < 0.01 {
            let (cx, cy) = ((r.breite as f64 - 1.0) / 2.0, (r.hoehe as f64 - 1.0) / 2.0);
            let (x, y) = t.anwenden(cx, cy);
            return Some((x - cx, y - cy));
        }
    }
    None
}

fn kubisch(t: f32) -> [f32; 4] {
    // Catmull-Rom (a = −0,5).
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t3 + t2 - 0.5 * t,
        1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
        0.5 * t3 - 0.5 * t2,
    ]
}

/// Bikubische Abtastung von `quelle` an Zielpixel `(x, y)` über `abbildung`
/// (Zielpixel → Quellpixel). Außerhalb: Alpha 0.
pub fn warpen(quelle: &Messbild, breite: u32, hoehe: u32, abbildung: &Aehnlichkeit) -> Messbild {
    let (qw, qh) = (quelle.width() as isize, quelle.height() as isize);
    let roh = quelle.as_raw();
    let daten: Vec<u16> = (0..hoehe)
        .into_par_iter()
        .flat_map_iter(|y| {
            (0..breite).flat_map(move |x| {
                let (xs, ys) = abbildung.anwenden(f64::from(x), f64::from(y));
                if !(xs >= 1.0 && ys >= 1.0 && xs < qw as f64 - 2.0 && ys < qh as f64 - 2.0) {
                    return [0u16; 4];
                }
                let (x0, y0) = (xs.floor() as isize, ys.floor() as isize);
                let wx = kubisch((xs - x0 as f64) as f32);
                let wy = kubisch((ys - y0 as f64) as f32);
                let mut s = [0.0f32; 3];
                let mut alpha = true;
                for (j, wyj) in wy.iter().enumerate() {
                    for (i, wxi) in wx.iter().enumerate() {
                        let p = (((y0 - 1 + j as isize) * qw + x0 - 1 + i as isize) * 4) as usize;
                        let w = wyj * wxi;
                        for (c, sc) in s.iter_mut().enumerate() {
                            *sc += w * f32::from(roh[p + c]);
                        }
                        alpha &= roh[p + 3] == 65535;
                    }
                }
                [
                    s[0].round().clamp(0.0, 65535.0) as u16,
                    s[1].round().clamp(0.0, 65535.0) as u16,
                    s[2].round().clamp(0.0, 65535.0) as u16,
                    if alpha { 65535 } else { 0 },
                ]
            })
        })
        .collect();
    Messbild::from_raw(breite, hoehe, daten).unwrap_or_else(|| Messbild::new(breite, hoehe))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn testbild(w: u32, h: u32, t: &Aehnlichkeit) -> Messbild {
        // Motiv im kanonischen Rahmen, abgebildet über die Inverse.
        let inv = t.inverse();
        Messbild::from_fn(w, h, |x, y| {
            let (u, v) = inv.anwenden(f64::from(x), f64::from(y));
            let (du, dv) = (u - 300.0, v - 200.0);
            let blatt = (-(du * du / 18000.0 + dv * dv / 6000.0)).exp();
            let muster = 0.5 + 0.5 * (u / 9.0).sin() * (v / 13.0).cos();
            let wert = (blatt * (0.3 + 0.7 * muster) * 60000.0) as u16;
            Rgba([wert, wert, wert / 2, 65535])
        })
    }

    #[test]
    fn verkettung_und_inverse() {
        let t = Aehnlichkeit {
            a: 1.05,
            b: 0.01,
            tx: 12.0,
            ty: -7.0,
        };
        let i = t.nach(&t.inverse());
        assert!((i.a - 1.0).abs() < 1e-12 && i.b.abs() < 1e-12);
        assert!(i.tx.abs() < 1e-9 && i.ty.abs() < 1e-9);
    }

    #[test]
    fn findet_bekannten_massstab_und_versatz() {
        let wahr = Aehnlichkeit {
            a: 0.93,
            b: 0.002,
            tx: 31.5,
            ty: -12.25,
        };
        let r = testbild(640, 420, &Aehnlichkeit::IDENTITAET);
        let b = testbild(600, 400, &wahr);
        let reg = registrieren(&Grau::aus_messbild(&r), &Grau::aus_messbild(&b), None).unwrap();
        let t = reg.abbildung;
        assert!((t.massstab() - wahr.massstab()).abs() < 2e-3, "{t:?}");
        let (x, y) = t.anwenden(300.0, 200.0);
        let (xw, yw) = wahr.anwenden(300.0, 200.0);
        assert!((x - xw).abs() < 0.3 && (y - yw).abs() < 0.3, "{t:?}");
        assert!(reg.ncc > 0.99);
    }

    #[test]
    fn restversatz_findet_halben_pixel() {
        let r = testbild(200, 160, &Aehnlichkeit::IDENTITAET);
        let v = Aehnlichkeit {
            tx: 0.5,
            ty: -0.25,
            ..Aehnlichkeit::IDENTITAET
        };
        let b = warpen(&r, 200, 160, &v);
        let mut gr = Grau::aus_messbild(&r);
        let mut gb = Grau::aus_messbild(&b);
        // Rand ohne Warp-Daten aus beiden Bildern herausschneiden.
        for g in [&mut gr, &mut gb] {
            let w = g.breite;
            g.werte = (10..150)
                .flat_map(|y| g.werte[y * w + 10..y * w + 190].to_vec())
                .collect();
            g.breite = 180;
            g.hoehe = 140;
        }
        let (dx, dy) = restversatz(&gr, &gb).unwrap();
        // b(x) = r(x + v): die Referenzmitte liegt in b um −v verschoben.
        assert!(
            (dx + 0.5).abs() < 0.05 && (dy - 0.25).abs() < 0.05,
            "{dx} {dy}"
        );
    }

    #[test]
    fn negativkontrolle_ohne_motiv_scheitert() {
        let leer = Messbild::from_pixel(300, 200, Rgba([100, 100, 100, 65535]));
        let r = testbild(300, 200, &Aehnlichkeit::IDENTITAET);
        assert!(registrieren(&Grau::aus_messbild(&r), &Grau::aus_messbild(&leer), None).is_err());
    }

    #[test]
    fn warp_identitaet_erhaelt_pixel_und_markiert_rand() {
        let b = testbild(80, 60, &Aehnlichkeit::IDENTITAET);
        let w = warpen(&b, 80, 60, &Aehnlichkeit::IDENTITAET);
        assert_eq!(w.get_pixel(40, 30), b.get_pixel(40, 30));
        assert_eq!(w.get_pixel(0, 0)[3], 0);
        let versetzt = Aehnlichkeit {
            tx: 100.0,
            ..Aehnlichkeit::IDENTITAET
        };
        assert_eq!(warpen(&b, 80, 60, &versetzt).get_pixel(40, 30)[3], 0);
    }
}
