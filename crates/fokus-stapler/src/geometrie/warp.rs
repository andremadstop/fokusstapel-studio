use super::Aehnlichkeit;
use crate::{profil::fehler, Bild, StaplerFehler};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Rahmen {
    pub breite: usize,
    pub hoehe: usize,
    /// Position des ersten Ausgabepixels in zentrierten Referenzkoordinaten.
    pub ursprung: [f64; 2],
    /// Ausgabepixel pro Referenzpixel: der größte Quellmaßstab, also die volle
    /// Auflösung der am stärksten vergrößerten Aufnahme. Gröber abgetastete Quellen
    /// werden beim Verzerren hochskaliert.
    pub massstab: f64,
}
/// Filterreserve am Quellrand in Quellpixeln: Stützradius von Lanczos-3, beim
/// Verkleinern um das Abtastverhältnis verbreitert, beim Vergrößern 3 Pixel.
fn filterreserve(t: Aehnlichkeit, s: f64) -> f64 {
    3.0 * (t.massstab() / s).max(1.0)
}
/// Einmal über ALLE Schritte/Positionen einer Serie bestimmen, danach wiederverwenden.
/// Gemeinsamer Beschnitt mit Filterreserve: nur dort, wo alle Quellen Inhalt haben.
/// Ohne Rotation exakte Schnittmenge der nutzbaren Rechtecke, mit Rotation
/// konservatives achsenparalleles Innenrechteck. Der Maßstab folgt der feinsten
/// Abtastung (größter Quellmaßstab): Das Ergebnis hat die volle Auflösung des am stärksten
/// vergrößerten Bildes; die übrigen Quellen werden hochskaliert.
pub fn rahmen(masse: [usize; 2], transforms: &[Aehnlichkeit]) -> Result<Rahmen, StaplerFehler> {
    let mut s = 0.0_f64;
    for t in transforms {
        t.pruefen()?;
        s = s.max(t.massstab());
    }
    rahmen_mit_massstab(masse, transforms, s)
}
/// Wie [`rahmen`], Ausgabemaßstab `s` vorgegeben (Projektrahmen: Maßstab aus den
/// kalibrierten Schritten, Beschnitt zusätzlich aus deren Reserve).
fn rahmen_mit_massstab(
    masse: [usize; 2],
    transforms: &[Aehnlichkeit],
    s: f64,
) -> Result<Rahmen, StaplerFehler> {
    if transforms.is_empty() || masse.iter().any(|v| *v < 16) {
        return Err(fehler("Kein gemeinsamer Rahmen bestimmbar"));
    }
    if !s.is_finite() || s <= 0.0 {
        return Err(fehler("Ungültiger Rahmenmaßstab"));
    }
    for t in transforms {
        t.pruefen()?;
    }
    let (cx, cy) = ((masse[0] - 1) as f64 / 2.0, (masse[1] - 1) as f64 / 2.0);
    let (mut x0, mut y0, mut x1, mut y1) = (-cx, -cy, cx, cy);
    for t in transforms {
        let margin = filterreserve(*t, s);
        let (hx, hy) = (cx - margin, cy - margin);
        if hx <= 0.0 || hy <= 0.0 {
            return Err(fehler("Filterreserve größer als Bildfeld"));
        }
        let inv = t.invers();
        let corners = [[-hx, -hy], [hx, -hy], [-hx, hy], [hx, hy]].map(|p| inv.punkt(p));
        x0 = x0.max(corners.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min));
        y0 = y0.max(corners.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min));
        x1 = x1.min(
            corners
                .iter()
                .map(|p| p[0])
                .fold(f64::NEG_INFINITY, f64::max),
        );
        y1 = y1.min(
            corners
                .iter()
                .map(|p| p[1])
                .fold(f64::NEG_INFINITY, f64::max),
        );
    }
    let center = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let (hx, hy) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let mut f = 1.0_f64;
    for t in transforms {
        let c = t.punkt(center);
        let margin = filterreserve(*t, s);
        f = f.min((cx - margin - c[0].abs()) / (t.a.abs() * hx + t.b.abs() * hy));
        f = f.min((cy - margin - c[1].abs()) / (t.b.abs() * hx + t.a.abs() * hy));
    }
    if hx <= 0.0 || hy <= 0.0 || f <= 0.0 {
        return Err(fehler("Kein gemeinsames Bildfeld"));
    }
    let w = (2.0 * hx * f * s).floor() as usize + 1;
    let h = (2.0 * hy * f * s).floor() as usize + 1;
    if w < 2 || h < 2 {
        return Err(fehler("Gemeinsames Bildfeld zu klein"));
    }
    Ok(Rahmen {
        breite: w,
        hoehe: h,
        ursprung: [
            center[0] - (w - 1) as f64 / (2.0 * s),
            center[1] - (h - 1) as f64 / (2.0 * s),
        ],
        massstab: s,
    })
}

/// Lanczos-3-Kern, Referenz für [`Achsgewichte`] (Tests).
#[cfg(test)]
fn lanczos(x: f64) -> f64 {
    let x = x.abs();
    if x < 1e-12 {
        1.0
    } else if x >= 3.0 {
        0.0
    } else {
        let p = std::f64::consts::PI * x;
        3.0 * p.sin() * (p / 3.0).sin() / (p * p)
    }
}

/// Lanczos-3-Gewichte einer Achse ohne Sinus je Stützstelle.
///
/// Die Stützstellen einer Achse liegen im festen Abstand `1/f`. Mit dem
/// Additionstheorem folgt sin(π(u₀ − k/f)) aus sin/cos von πu₀ und den einmal je
/// Bild berechneten sin/cos von kπ/f; ebenso für das Drittel. So kostet eine Achse
/// zwei `sin_cos` statt zwei Sinus je Stützstelle (Profil: der Sinus war ein Viertel
/// bis ein Drittel der gesamten Rechenzeit).
struct Achsgewichte {
    f: f64,
    /// sin/cos von kπ/f und kπ/(3f) für k = 0, 1, 2, …
    drehung: Vec<[f64; 4]>,
}
impl Achsgewichte {
    /// `max_abstand`: größter mögliche Abstand zweier Stützstellen einer Achse
    /// (Bildbreite bzw. -höhe). Er begrenzt die Tabelle auch bei riesigem `f`.
    fn neu(f: f64, max_abstand: usize) -> Self {
        // Abstand zur nächsten Stützstelle höchstens floor(3f) + 1, eine Reserve dazu.
        let n = ((3.0 * f).floor().min(max_abstand as f64) as usize).saturating_add(3);
        let d = std::f64::consts::PI / f;
        let drehung = (0..n)
            .map(|k| {
                let (s1, c1) = (k as f64 * d).sin_cos();
                let (s3, c3) = (k as f64 * d / 3.0).sin_cos();
                [s1, c1, s3, c3]
            })
            .collect();
        Self { f, drehung }
    }
    /// Gewichte für die Stützstellen `a..=b` um die Position `pos`, angehängt an `aus`.
    ///
    /// Bezugspunkt ist die Stützstelle nächst `pos`: Dort ist der Kern nahe 1 und der
    /// Nenner klein, ihr Sinus wird direkt gerechnet. Alle anderen liegen mindestens
    /// eine halbe Stelle entfernt, dort bleibt der Rundungsfehler der Differenz klein.
    fn berechnen(&self, pos: f64, a: usize, b: usize, aus: &mut Vec<f64>) {
        let pi = std::f64::consts::PI;
        let m = (pos.round().max(a as f64) as usize).min(b);
        let p0 = pi * (pos - m as f64) / self.f;
        let (s1, c1) = p0.sin_cos();
        let (s3, c3) = (p0 / 3.0).sin_cos();
        let start = aus.len();
        aus.extend((a..=b).map(|i| {
            let u = (pos - i as f64) / self.f;
            let x = u.abs();
            if x < 1e-12 {
                return 1.0;
            }
            if x >= 3.0 {
                return 0.0;
            }
            // Winkel p0 − kπ/f mit k = i − m; sin(−a) = −sin(a), cos gerade.
            let (k, vorzeichen) = if i >= m { (i - m, 1.0) } else { (m - i, -1.0) };
            let Some(&[sk, ck, s3k, c3k]) = self.drehung.get(k) else {
                // Außerhalb der Tabelle (nicht erreichbar): direkt rechnen.
                let p = pi * x;
                return 3.0 * p.sin() * (p / 3.0).sin() / (p * p);
            };
            let p = pi * u;
            3.0 * (s1 * ck - vorzeichen * c1 * sk) * (s3 * c3k - vorzeichen * c3 * s3k) / (p * p)
        }));
        debug_assert_eq!(aus.len() - start, b - a + 1);
    }
}
/// Rückwärtsabtastung mit Lanczos-3, beim Verkleinern verbreiterter Tiefpass, beim
/// Vergrößern (Rahmenmaßstab größer als Quellmaßstab) unverbreitert.
/// Gültigkeit wird geprüft: kein Schwarzauffüllen, kein stilles Randklemmen.
pub fn warp(bild: &Bild, t: Aehnlichkeit, r: Rahmen) -> Result<Bild, StaplerFehler> {
    bild.pruefen()?;
    let gewichte = gewichte_fuer(bild, t, r)?;
    warp_intern(bild, t, r, &gewichte)
}
/// Prüft Transformation und Rahmen und baut die Gewichtstabelle (einmal je Bild).
fn gewichte_fuer(bild: &Bild, t: Aehnlichkeit, r: Rahmen) -> Result<Achsgewichte, StaplerFehler> {
    let f = abtastverhaeltnis(t, r)?;
    Ok(Achsgewichte::neu(f, bild.breite.max(bild.hoehe)))
}
fn abtastverhaeltnis(t: Aehnlichkeit, r: Rahmen) -> Result<f64, StaplerFehler> {
    t.pruefen()?;
    if r.breite == 0
        || r.hoehe == 0
        || r.breite.checked_mul(r.hoehe).is_none()
        || !r.massstab.is_finite()
        || r.massstab <= 0.0
        || r.ursprung.iter().any(|v| !v.is_finite())
    {
        return Err(fehler("Ungültiger Rahmen"));
    }
    let f = (t.massstab() / r.massstab).max(1.0);
    if !f.is_finite() {
        return Err(fehler("Abtastverhältnis zu groß"));
    }
    Ok(f)
}
fn warp_intern(
    bild: &Bild,
    t: Aehnlichkeit,
    r: Rahmen,
    gewichte: &Achsgewichte,
) -> Result<Bild, StaplerFehler> {
    let f = abtastverhaeltnis(t, r)?;
    debug_assert_eq!(f.to_bits(), gewichte.f.to_bits(), "Tabelle für anderes f");
    let radius = 3.0 * f;
    let mut out = Vec::with_capacity(r.breite * r.hoehe);
    let mut wx = Vec::new();
    let mut wy = Vec::new();
    for y in 0..r.hoehe {
        for x in 0..r.breite {
            let p = t.punkt([
                r.ursprung[0] + x as f64 / r.massstab,
                r.ursprung[1] + y as f64 / r.massstab,
            ]);
            let (xx, yy) = (
                p[0] + (bild.breite - 1) as f64 / 2.0,
                p[1] + (bild.hoehe - 1) as f64 / 2.0,
            );
            if xx < 0.0 || yy < 0.0 || xx > (bild.breite - 1) as f64 || yy > (bild.hoehe - 1) as f64
            {
                return Err(fehler("Rahmen liegt außerhalb des gemeinsamen Bildfelds"));
            }
            let mut sum = [0.0; 3];
            let mut weight = 0.0;
            let x0 = (xx - radius).ceil().max(0.0) as usize;
            let x1 = (xx + radius).floor().min((bild.breite - 1) as f64) as usize;
            let y0 = (yy - radius).ceil().max(0.0) as usize;
            let y1 = (yy + radius).floor().min((bild.hoehe - 1) as f64) as usize;
            wx.clear();
            wy.clear();
            gewichte.berechnen(xx, x0, x1, &mut wx);
            gewichte.berechnen(yy, y0, y1, &mut wy);
            for j in y0..=y1 {
                for i in x0..=x1 {
                    let w = wx[i - x0] * wy[j - y0];
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += w * bild.rgb[j * bild.breite + i][c] as f64;
                    }
                    weight += w;
                }
            }
            if weight.abs() < 1e-12 {
                return Err(fehler("Leerer Lanczos-Stützbereich"));
            }
            out.push(sum.map(|v| (v / weight) as f32));
        }
    }
    Ok(Bild {
        breite: r.breite,
        hoehe: r.hoehe,
        rgb: out,
    })
}

/// Fester Serienrahmen aus sämtlichen kalibrierten Schritten inklusive der
/// erlaubten ECC-Residuen. Derselbe Profil-/Grenzensatz ergibt dieselben Pixelmaße.
pub fn projekt_rahmen(
    profil: &crate::profil::Profil,
    grenzen: super::Grenzen,
) -> Result<Rahmen, StaplerFehler> {
    profil.pruefen()?;
    let masse = profil
        .bildmasse
        .ok_or_else(|| fehler("Linealprofil enthält keinen Serienrahmen"))?;
    if grenzen.massstab_prozent < 0.0
        || grenzen.massstab_prozent >= 100.0
        || !grenzen.massstab_prozent.is_finite()
        || grenzen.verschiebung_breite_prozent < 0.0
        || !grenzen.verschiebung_breite_prozent.is_finite()
        || grenzen.rotation_grad < 0.0
        || !grenzen.rotation_grad.is_finite()
    {
        return Err(fehler("Ungültige Rahmenreserve"));
    }
    let base = profil.transformation(0)?.invers();
    let mut transforms = Vec::new();
    // Ausgabemaßstab aus den kalibrierten Schritten selbst; die Reserve (±Grenzen)
    // vergrößert nur den Beschnitt, nicht die Abtastung.
    let mut massstab = 0.0_f64;
    for i in 0..profil.massstab_je_schritt.len() {
        let t = profil.transformation(i)?.nach(base);
        massstab = massstab.max(t.massstab());
        for ds in [-1.0, 1.0] {
            for dr in [-1.0, 0.0, 1.0] {
                for dx in [-1.0, 1.0] {
                    for dy in [-1.0, 1.0] {
                        let s = 1.0 + ds * grenzen.massstab_prozent / 100.0;
                        let angle = dr * grenzen.rotation_grad.to_radians();
                        let shift = grenzen.verschiebung_breite_prozent / 100.0 * masse[0] as f64;
                        transforms.push(
                            Aehnlichkeit {
                                a: s * angle.cos(),
                                b: s * angle.sin(),
                                tx: dx * shift,
                                ty: dy * shift,
                            }
                            .nach(t),
                        );
                    }
                }
            }
        }
    }
    rahmen_mit_massstab(masse, &transforms, massstab)
}

/// Feste 64-Zeilen-Streifen; Threadzahl ändert weder Abtastphase noch Reihenfolge.
/// Fehler wie `warp`; der vom Aufrufer verwaltete Pool begrenzt die Parallelität.
pub fn warp_mit_pool(
    bild: &Bild,
    t: Aehnlichkeit,
    r: Rahmen,
    pool: &rayon::ThreadPool,
) -> Result<Bild, StaplerFehler> {
    use rayon::prelude::*;
    bild.pruefen()?;
    let gewichte = gewichte_fuer(bild, t, r)?;
    let starts: Vec<_> = (0..r.hoehe).step_by(64).collect();
    let rows: Vec<_> = pool.install(|| {
        starts
            .par_iter()
            .map(|y| {
                let rr = Rahmen {
                    hoehe: 64.min(r.hoehe - y),
                    ursprung: [r.ursprung[0], r.ursprung[1] + *y as f64 / r.massstab],
                    ..r
                };
                warp_intern(bild, t, rr, &gewichte)
            })
            .collect()
    });
    let mut rgb = Vec::with_capacity(r.breite * r.hoehe);
    for row in rows {
        rgb.extend(row?.rgb);
    }
    Ok(Bild {
        breite: r.breite,
        hoehe: r.hoehe,
        rgb,
    })
}

#[cfg(test)]
mod tests {
    use super::{lanczos, Achsgewichte};

    /// Größte relative Abweichung (bezogen auf max(|soll|, 1e-3)) über alle
    /// Stützstellen `a..=b` um `pos`.
    fn abweichung(g: &Achsgewichte, pos: f64, a: usize, b: usize) -> f64 {
        let mut aus = Vec::new();
        g.berechnen(pos, a, b, &mut aus);
        assert_eq!(aus.len(), b - a + 1);
        (a..=b)
            .zip(&aus)
            .map(|(i, w)| {
                let soll = lanczos((pos - i as f64) / g.f);
                (w - soll).abs() / soll.abs().max(1e-3)
            })
            .fold(0.0, f64::max)
    }

    /// Die Additionstheorem-Gewichte stimmen mit dem direkt gerechneten Kern überein:
    /// beim Vergrößern (f = 1), beim verbreiterten Kern (f > 1, auch krumm und groß)
    /// und am Bildrand, wo `warp_intern` den Stützbereich abschneidet.
    #[test]
    fn achsgewichte_gleich_lanczos() {
        let mut schlimmste = 0.0_f64;
        for f in [1.0, 1.000_001, 1.37, 2.0, 3.5, 7.9, 50.0, 200.0] {
            let breite = 2000;
            let g = Achsgewichte::neu(f, breite);
            let radius = 3.0 * f;
            let letzte = (breite - 1) as f64;
            for schritt in 0..2000 {
                // Mitte, linker und rechter Rand.
                for pos in [
                    700.0 + schritt as f64 * 0.012_345_6,
                    schritt as f64 * 0.000_617,
                    letzte - schritt as f64 * 0.000_617,
                ] {
                    let a = (pos - radius).ceil().max(0.0) as usize;
                    let b = (pos + radius).floor().min(letzte) as usize;
                    schlimmste = schlimmste.max(abweichung(&g, pos, a, b));
                }
            }
        }
        // f64-Rundung wächst grob mit f (u ≈ 1/f neben dem Bezugspunkt).
        assert!(
            schlimmste < 1e-11,
            "größte relative Abweichung {schlimmste:e}"
        );
    }

    /// Riesiges f (winziger Rahmenmaßstab): Die Tabelle bleibt durch die Bildgröße
    /// begrenzt statt Gigabytes anzufordern.
    #[test]
    fn achsgewichte_tabelle_durch_bild_begrenzt() {
        let g = Achsgewichte::neu(1e9, 100);
        assert!(g.drehung.len() <= 103);
        let g = Achsgewichte::neu(f64::MAX, 100);
        assert!(g.drehung.len() <= 103);
    }

    /// Negativkontrolle: Die Vergleichsfunktion schlägt bei einer um eine Stützstelle
    /// verschobenen Zuordnung an, und der erste Wert ist genau lanczos(2.3).
    #[test]
    fn achsgewichte_verschoben_faellt_auf() {
        let g = Achsgewichte::neu(1.0, 100);
        let mut aus = Vec::new();
        g.berechnen(10.3, 8, 13, &mut aus);
        assert!((aus[0] - lanczos(2.3)).abs() < 1e-14);
        let verschoben = (8..=13)
            .zip(&aus)
            .map(|(i, w)| (w - lanczos(10.3 - (i + 1) as f64)).abs())
            .fold(0.0, f64::max);
        assert!(verschoben > 1e-2, "Verschiebung unbemerkt: {verschoben:e}");
        assert!(abweichung(&g, 10.3, 8, 13) < 1e-14);
    }
}
