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

/// Lanczos-3-Kern, direkt gerechnet: Grundlage der Kerntabelle und Referenz der Tests.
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

/// Tabellenwerte je Pixelabstand. Linear interpoliert ist der Fehler höchstens
/// h²/8 · max|L''| mit max|L''| = L''(0) = π²/3 · (1 + 1/9) ≈ 3,66, also ≈ 6,8·10⁻⁹
/// (h = 1/8192), unter der f32-Auflösung des Ergebnisses. Gemessen: 6,8·10⁻⁹.
const STUFEN: usize = 8192;

/// Lanczos-3, einmal fein abgetastet (0 bis 3 plus eine Nullstelle als Rand).
fn kerntabelle() -> &'static [f64] {
    static TABELLE: std::sync::OnceLock<Vec<f64>> = std::sync::OnceLock::new();
    TABELLE.get_or_init(|| {
        (0..=3 * STUFEN + 1)
            .map(|k| lanczos(k as f64 / STUFEN as f64))
            .collect()
    })
}

/// Lanczos-3-Gewichte einer Achse aus der Kerntabelle.
///
/// Das Profil zeigte den direkt gerechneten Kern (zwei Sinus je Stützstelle) als
/// ein Viertel bis ein Drittel der gesamten Rechenzeit. Die Tabelle ersetzt Sinus
/// und Division durch einen Speicherzugriff und eine Interpolation.
struct Achsgewichte {
    /// Abtastverhältnis; > 1 verbreitert den Kern beim Verkleinern.
    f: f64,
    /// Tabellenstufen je Quellpixel: STUFEN / f.
    skala: f64,
    tabelle: &'static [f64],
}
impl Achsgewichte {
    fn neu(f: f64) -> Self {
        Self {
            f,
            skala: STUFEN as f64 / f,
            tabelle: kerntabelle(),
        }
    }
    /// Gewichte für die Stützstellen `a, a + 1, …` um die Position `pos`, je eins in jedes
    /// Feld von `aus`. Fester Puffer statt `Vec::push`: Die Längenpflege je Gewicht
    /// bildete eine Abhängigkeitskette über alle Gewichte.
    fn berechnen(&self, pos: f64, a: usize, aus: &mut [f64]) {
        let ende = (3 * STUFEN) as f64;
        // Tabelle und Skala lokal, damit die Schleife sie nicht je Schritt neu lädt. Die
        // Stützstelle läuft als f64-Zähler mit; ganze Zahlen sind exakt, der Wert gleicht
        // `i as f64`, spart aber die teure Wandlung usize → f64.
        let (tabelle, skala) = (self.tabelle, self.skala);
        let mut stelle = a as f64;
        for w in aus.iter_mut() {
            let t = (pos - stelle).abs() * skala;
            stelle += 1.0;
            *w = if t >= ende {
                0.0
            } else {
                // t < 3·STUFEN, also k + 1 ≤ 3·STUFEN innerhalb der Tabelle.
                let k = t as usize;
                let r = t - k as f64;
                let (w0, w1) = (tabelle[k], tabelle[k + 1]);
                w0 + r * (w1 - w0)
            };
        }
    }
}
/// Rückwärtsabtastung mit Lanczos-3, beim Verkleinern verbreiterter Tiefpass, beim
/// Vergrößern (Rahmenmaßstab größer als Quellmaßstab) unverbreitert.
/// Gültigkeit wird geprüft: kein Schwarzauffüllen, kein stilles Randklemmen.
pub fn warp(bild: &Bild, t: Aehnlichkeit, r: Rahmen) -> Result<Bild, StaplerFehler> {
    bild.pruefen()?;
    let gewichte = Achsgewichte::neu(abtastverhaeltnis(t, r)?);
    warp_intern(bild, t, r, &gewichte)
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
/// `v.ceil().max(0.0) as usize` ohne libm-Aufruf (das x86-64-Grundprofil hat keinen
/// Rundungsbefehl, `ceil` ist dort ein Funktionsaufruf je Pixel). Nur für Bildkoordinaten
/// gedacht: exakt für v < 2⁵³.
fn untere_grenze(v: f64) -> usize {
    debug_assert!(v < 9_007_199_254_740_992.0, "keine Bildkoordinate: {v}");
    if v <= 0.0 {
        return 0;
    }
    let k = v as i64;
    (if (k as f64) < v { k + 1 } else { k }) as usize
}
/// `v.floor().min(letzte as f64) as usize` für v ≥ 0: Abschneiden ist dort `floor`.
fn obere_grenze(v: f64, letzte: usize) -> usize {
    debug_assert!(v >= 0.0);
    (v as usize).min(letzte)
}
fn warp_intern(
    bild: &Bild,
    t: Aehnlichkeit,
    r: Rahmen,
    gewichte: &Achsgewichte,
) -> Result<Bild, StaplerFehler> {
    let f = abtastverhaeltnis(t, r)?;
    debug_assert_eq!(f.to_bits(), gewichte.f.to_bits(), "Gewichte für anderes f");
    let radius = 3.0 * f;
    let mut out = Vec::with_capacity(r.breite * r.hoehe);
    // Stützbereich je Achse: x1 − x0 ≤ ⌊2·radius⌋ und < Bildkante, also höchstens
    // min(⌊2·radius⌋, Kante) + 1 Stellen; ein Feld Reserve. Die Kappung an der Kante hält
    // den Puffer bei sehr großem f (winziger Maßstab) so klein wie früher den `Vec`.
    let kante = bild.breite.max(bild.hoehe) as f64;
    let stellen = (2.0 * radius).floor().min(kante) as usize + 2;
    let mut puffer_x = vec![0.0_f64; stellen];
    let mut puffer_y = vec![0.0_f64; stellen];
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
            // NaN (etwa aus inf − inf bei absurden Transformationen) besteht keinen der
            // Vergleiche, darum ausdrücklich.
            if !xx.is_finite()
                || !yy.is_finite()
                || xx < 0.0
                || yy < 0.0
                || xx > (bild.breite - 1) as f64
                || yy > (bild.hoehe - 1) as f64
            {
                return Err(fehler("Rahmen liegt außerhalb des gemeinsamen Bildfelds"));
            }
            let x0 = untere_grenze(xx - radius);
            let x1 = obere_grenze(xx + radius, bild.breite - 1);
            let y0 = untere_grenze(yy - radius);
            let y1 = obere_grenze(yy + radius, bild.hoehe - 1);
            debug_assert!(x1 - x0 < stellen && y1 - y0 < stellen);
            let wx = &mut puffer_x[..=x1 - x0];
            let wy = &mut puffer_y[..=y1 - y0];
            gewichte.berechnen(xx, x0, wx);
            gewichte.berechnen(yy, y0, wy);
            let (wx, wy) = (&*wx, &*wy);
            // Zeilenweise: erst entlang x mit wx gewichten, dann die Zeilensumme mit wy.
            // Gleiche Summe wie Σ wx·wy·Pixel, nur ohne Produkt und Indexprüfung je Stelle.
            let mut sum = [0.0_f64; 3];
            for (j, &gy) in (y0..=y1).zip(wy) {
                let zeile = &bild.rgb[j * bild.breite + x0..=j * bild.breite + x1];
                let mut z = [0.0_f64; 3];
                for (p, &gx) in zeile.iter().zip(wx) {
                    z[0] += gx * f64::from(p[0]);
                    z[1] += gx * f64::from(p[1]);
                    z[2] += gx * f64::from(p[2]);
                }
                sum[0] += gy * z[0];
                sum[1] += gy * z[1];
                sum[2] += gy * z[2];
            }
            let weight = wx.iter().sum::<f64>() * wy.iter().sum::<f64>();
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
    let gewichte = Achsgewichte::neu(abtastverhaeltnis(t, r)?);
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
    use super::{lanczos, obere_grenze, untere_grenze, Achsgewichte};

    /// Die Grenzhelfer liefern dieselben Indizes wie `ceil`/`floor` mit Kappung, auch
    /// bei ganzen, negativen und knapp neben ganzen Werten.
    #[test]
    fn grenzen_gleich_ceil_floor() {
        let mut werte = vec![
            0.0,
            -0.0,
            1.0,
            2.5,
            -2.5,
            5_987.0,
            5_999.999_999,
            1e-300,
            -1e-300,
        ];
        for k in 0..20_000 {
            let v = k as f64 * 0.300_017 - 3.1;
            werte.extend([
                v,
                v.next_up(),
                v.next_down(),
                v.round(),
                v.round().next_up(),
            ]);
        }
        for v in werte {
            assert_eq!(untere_grenze(v), v.ceil().max(0.0) as usize, "untere {v:e}");
            if v >= 0.0 {
                for letzte in [0, 3, 5999] {
                    assert_eq!(
                        obere_grenze(v, letzte),
                        v.floor().min(letzte as f64) as usize,
                        "obere {v:e} {letzte}"
                    );
                }
            }
        }
    }

    /// Größte absolute Abweichung über alle Stützstellen `a..=b` um `pos`.
    fn abweichung(g: &Achsgewichte, pos: f64, a: usize, b: usize) -> f64 {
        let mut aus = vec![0.0; b - a + 1];
        g.berechnen(pos, a, &mut aus);
        (a..=b)
            .zip(&aus)
            .map(|(i, w)| (w - lanczos((pos - i as f64) / g.f)).abs())
            .fold(0.0, f64::max)
    }

    /// Die Tabellengewichte stimmen mit dem direkt gerechneten Kern auf 10⁻⁸ überein
    /// (Schranke h²/8 · max|L''| ≈ 6,8·10⁻⁹; halbe Stufenzahl ergäbe 2,7·10⁻⁸): beim Vergrößern (f = 1), beim
    /// verbreiterten Kern (f > 1, auch krumm und groß) und am Bildrand, wo
    /// `warp_intern` den Stützbereich abschneidet.
    #[test]
    fn achsgewichte_gleich_lanczos() {
        let mut schlimmste = 0.0_f64;
        for f in [1.0, 1.000_001, 1.37, 2.0, 3.5, 7.9, 50.0, 200.0] {
            let breite = 2000;
            let g = Achsgewichte::neu(f);
            let radius = 3.0 * f;
            let letzte = (breite - 1) as f64;
            for schritt in 0..2000 {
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
        assert!(schlimmste < 1e-8, "größte Abweichung {schlimmste:e}");
    }

    /// Negativkontrolle: Eine um eine Stützstelle verschobene Zuordnung fällt auf,
    /// und der erste Wert ist lanczos(2.3).
    #[test]
    fn achsgewichte_verschoben_faellt_auf() {
        let g = Achsgewichte::neu(1.0);
        let mut aus = vec![0.0; 6];
        g.berechnen(10.3, 8, &mut aus);
        assert!((aus[0] - lanczos(2.3)).abs() < 1e-8);
        let verschoben = (8..=13)
            .zip(&aus)
            .map(|(i, w)| (w - lanczos(10.3 - (i + 1) as f64)).abs())
            .fold(0.0, f64::max);
        assert!(verschoben > 1e-2, "Verschiebung unbemerkt: {verschoben:e}");
    }
}
