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
/// Rückwärtsabtastung mit Lanczos-3, beim Verkleinern verbreiterter Tiefpass, beim
/// Vergrößern (Rahmenmaßstab größer als Quellmaßstab) unverbreitert.
/// Gültigkeit wird geprüft: kein Schwarzauffüllen, kein stilles Randklemmen.
pub fn warp(bild: &Bild, t: Aehnlichkeit, r: Rahmen) -> Result<Bild, StaplerFehler> {
    bild.pruefen()?;
    warp_intern(bild, t, r)
}
fn warp_intern(bild: &Bild, t: Aehnlichkeit, r: Rahmen) -> Result<Bild, StaplerFehler> {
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
            wx.extend((x0..=x1).map(|i| lanczos((xx - i as f64) / f)));
            wy.extend((y0..=y1).map(|j| lanczos((yy - j as f64) / f)));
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
                warp_intern(bild, t, rr)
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
