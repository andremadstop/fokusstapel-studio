//! Anbindung der Ausrichtung; nur passende Profile aktivieren.
use super::*;
use crate::geometrie::{Residuum, GRENZE_VERLETZT};
pub(super) fn ausrichten(
    r: &Reihe,
    o: &Optionen,
    bilder: &[Bild],
    native: [usize; 2],
    factor: f64,
    exif: &Exif,
    f: &dyn Fortschritt,
) -> Result<(Registrierung, Rahmen, bool), StaplerFehler> {
    if !o.ausrichten {
        // Ausrichten aus: keine Registrierung, kein Profil, Rahmen = Quellmaße.
        return Ok((
            Registrierung {
                transformationen: vec![Aehnlichkeit::default(); bilder.len()],
                wanderung: vec![],
                kritisch: false,
                maximum_massstab_prozent: 0.0,
                maximum_verschiebung_px: 0.0,
                trend_verschiebung_px_je_bild: [0.0; 2],
                verworfen: Vec::new(),
            },
            quellrahmen(native),
            false,
        ));
    }
    let passend = r.profil.as_ref().filter(|p| {
        p.version == 2
            && p.startschritt == r.startschritt
            && p.inkrement == r.inkrement
            && r.startschritt.is_some()
            && r.inkrement.is_some()
            && p.bildmasse == Some(native)
            && p.massstab_je_schritt.len() >= r.bilder.len()
            && p.zusatz
                .get("kamera")
                .and_then(|v| v.as_str())
                .is_none_or(|s| {
                    exif.model.is_empty()
                        || s == exif.model
                        || s == format!("{} {}", exif.make, exif.model)
                })
            && p.zusatz
                .get("objektiv")
                .and_then(|v| v.as_str())
                .is_none_or(|s| exif.lens_model.as_deref().is_none_or(|actual| actual == s))
    });
    let Some(erstes) = bilder.first() else {
        return Err(StaplerFehler::Eingabe(
            "Keine Aufnahmen zum Ausrichten".into(),
        ));
    };
    let vorschau = [erstes.breite, erstes.hoehe];
    let versatz = geometrie::vorschau_versatz(native, vorschau, factor);
    let mut scaled = passend.cloned();
    if let Some(p) = &mut scaled {
        p.bildmasse = Some(vorschau);
        p.auf_vorschau(factor, versatz);
    }
    let frei = Grenzen {
        massstab_prozent: 30.0,
        verschiebung_breite_prozent: 20.0,
        rotation_grad: 5.0,
        korrelation_min: 0.7,
    };
    let mut reg = if bilder.len() == 1 {
        Registrierung {
            transformationen: vec![Aehnlichkeit::default()],
            wanderung: vec![],
            kritisch: false,
            maximum_massstab_prozent: 0.0,
            maximum_verschiebung_px: 0.0,
            trend_verschiebung_px_je_bild: [0.0; 2],
            verworfen: Vec::new(),
        }
    } else {
        geometrie::registrieren_mit(
            bilder,
            scaled.as_ref(),
            if scaled.is_some() {
                o.residuum_grenzen
            } else {
                frei
            },
            f,
        )?
    };
    // Ohne passendes Profil ersetzt kein kalibrierter Wert eine verworfene Messung;
    // die Vorgabe wäre die Identität. Siehe `ohne_profil_festlegen`.
    if passend.is_none() && bilder.len() > 1 {
        ohne_profil_festlegen(&mut reg, bilder, frei, f)?;
    }
    for t in &mut reg.transformationen {
        *t = t.auf_voll(factor, versatz);
    }
    for w in &mut reg.wanderung {
        w.verschiebung_px = w.verschiebung_px.map(|v| v * factor);
    }
    reg.maximum_verschiebung_px *= factor;
    reg.trend_verschiebung_px_je_bild = reg.trend_verschiebung_px_je_bild.map(|v| v * factor);
    let frame = if let Some(p) = passend {
        geometrie::projekt_rahmen(p, o.residuum_grenzen)?
    } else if bilder.len() == 1 {
        quellrahmen(native)
    } else {
        let genutzt: Vec<Aehnlichkeit> = reg
            .transformationen
            .iter()
            .enumerate()
            .filter(|(i, _)| !reg.verworfen.contains(i))
            .map(|(_, t)| *t)
            .collect();
        geometrie::rahmen(native, &genutzt)?
    };
    Ok((reg, frame, passend.is_some()))
}
/// Rahmen in Quellmaßen, Ursprung in der Bildmitte, Maßstab 1.
fn quellrahmen(native: [usize; 2]) -> Rahmen {
    Rahmen {
        breite: native[0],
        hoehe: native[1],
        ursprung: [
            -((native[0] - 1) as f64) / 2.0,
            -((native[1] - 1) as f64) / 2.0,
        ],
        massstab: 1.0,
    }
}

/// Grund im [`Residuum`] einer Aufnahme, deren Lage über der Grenze der ganzen Reihe
/// liegt (Fokusatmung über 30 %), deren Messung aber verlässlich war und angewendet wird.
pub(super) const UEBER_GRENZE: &str =
    "Grenze der Reihe überschritten, Messung verlässlich und angewendet";

/// Gemessene Transformation Referenz → Aufnahme aus ihrem Residuum. Ohne Profil ist die
/// Vorgabe die Identität, das Residuum also die gemessene Abbildung selbst.
fn aus_residuum(w: &Residuum) -> Aehnlichkeit {
    let s = 1.0 + w.massstab_prozent / 100.0;
    let (sin, cos) = w.rotation_grad.to_radians().sin_cos();
    Aehnlichkeit {
        a: s * cos,
        b: s * sin,
        tx: w.verschiebung_px[0],
        ty: w.verschiebung_px[1],
    }
}

/// Liegt ein Schritt (Abbildung zwischen zwei Aufnahmen) innerhalb der Grenzen?
fn plausibel(t: Aehnlichkeit, g: Grenzen, breite: f64) -> bool {
    let massstab = (t.massstab() - 1.0) * 100.0;
    let winkel = t.b.atan2(t.a).to_degrees();
    massstab.abs() <= g.massstab_prozent
        && winkel.abs() <= g.rotation_grad
        && t.tx.hypot(t.ty) <= g.verschiebung_breite_prozent / 100.0 * breite
}

/// Lage jeder Aufnahme ohne Profil festlegen (in Vorschaupixeln, vor der Umrechnung auf
/// die Originalgröße).
///
/// `registrieren` misst Paare aufeinanderfolgender Aufnahmen und prüft die Grenzen
/// gegen die Referenz, also kumuliert. Was dort nicht „angewendet“ ist, bekam bisher die
/// Vorgabe, ohne Profil die Identität. Bei Fokusatmung über 30 % (Reihe 3)
/// war das um die volle Atmung falsch; die Fusion wählte solche Aufnahmen dort, wo sie
/// am schärfsten waren, und erzeugte schwarze Flecken mit Farbsäumen. Und nach einem
/// einzigen Messfehler fielen alle folgenden Aufnahmen auf die Identität zurück.
///
/// Jetzt zählt der einzelne Schritt:
/// - Paar verlässlich gemessen (Messung gelang, Korrelation ≥ Mindestgrenze) und Schritt
///   innerhalb der Grenzen: Die Messung wird angewendet, auch wenn die Lage gegenüber
///   der Referenz über der Grenze liegt. Hochskaliert wird beim Verzerren.
/// - Paar verlässlich, Schritt aber außerhalb der Grenzen (Sprung zwischen zwei
///   Nachbarbildern): Die Aufnahme passt nicht in die Reihe und wird nicht gestapelt
///   (`verworfen`); die nächste wird gegen die letzte gestapelte gerechnet.
/// - Paar unsicher (Messfehler oder zu geringe Korrelation): erst eine Messung gegen die
///   letzte verlässlich liegende Aufnahme (überbrückt etwa ein einzelnes unbrauchbares
///   Bild), sonst die Lage der vorigen Aufnahme. Nachbarbilder liegen fast deckungsgleich,
///   die Referenz bei starker Fokusatmung nicht.
///
/// `kritisch` bleibt, wie `registrieren` es setzt. Bei einer Reihe ohne Grenzverletzung
/// bleiben alle Transformationen bitgleich.
fn ohne_profil_festlegen(
    reg: &mut Registrierung,
    bilder: &[Bild],
    g: Grenzen,
    f: &dyn Fortschritt,
) -> Result<(), StaplerFehler> {
    let breite = bilder[0].breite as f64;
    let n = reg.transformationen.len().min(reg.wanderung.len() + 1);
    let gemessen: Vec<Aehnlichkeit> = std::iter::once(Aehnlichkeit::default())
        .chain(reg.wanderung.iter().enumerate().map(|(j, w)| {
            if w.angewendet {
                reg.transformationen[j + 1]
            } else {
                aus_residuum(w)
            }
        }))
        .collect();
    let mut neu = vec![Aehnlichkeit::default(); n];
    // `treu`: alle bisher gestapelten Aufnahmen haben ihre gemessene Lage.
    let mut treu = true;
    // Letzte gestapelte Aufnahme und letzte, deren Lage verlässlich gemessen ist.
    let (mut vorher, mut basis) = (0usize, 0usize);
    for i in 1..n {
        let w = &mut reg.wanderung[i - 1];
        let messung = w.grund.as_deref().is_none_or(|x| x == GRENZE_VERLETZT);
        let paar = messung && w.korrelation >= g.korrelation_min;
        let schritt = gemessen[i].nach(gemessen[vorher].invers());
        if paar && plausibel(schritt, g, breite) {
            neu[i] = if treu {
                gemessen[i]
            } else {
                schritt.nach(neu[vorher])
            };
            if !w.angewendet {
                w.angewendet = true;
                w.grund = Some(UEBER_GRENZE.into());
            }
            (vorher, basis) = (i, i);
            continue;
        }
        if paar {
            reg.verworfen.push(i);
            continue;
        }
        abbruch(f)?;
        let bruecke = (basis + 1 < i)
            .then(|| geometrie::ecc(&bilder[basis], &bilder[i], Aehnlichkeit::default()).ok())
            .flatten()
            .filter(|(t, c)| *c >= g.korrelation_min && plausibel(*t, g, breite));
        treu = false;
        if let Some((t, c)) = bruecke {
            neu[i] = t.nach(neu[basis]);
            w.angewendet = true;
            let korrelation = format!("{c:.2}").replace('.', ",");
            w.grund = Some(format!(
                "Messung zur vorigen Aufnahme unsicher, gegen Aufnahme {} gemessen (Korrelation {korrelation})",
                basis + 1
            ));
            (vorher, basis) = (i, i);
        } else {
            neu[i] = neu[vorher];
            vorher = i;
        }
    }
    for (i, t) in neu.into_iter().enumerate().skip(1) {
        if !reg.verworfen.contains(&i) {
            reg.transformationen[i] = t;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(m: f64) -> Aehnlichkeit {
        Aehnlichkeit {
            a: m,
            b: 0.0,
            tx: 0.0,
            ty: 0.0,
        }
    }
    /// Registrierung wie `registrieren` sie ohne Profil liefert, aus Paarschritten und
    /// Korrelationen: Grenzen kumuliert gegen die Referenz, sonst Identität.
    fn registrierung(schritte: &[(f64, f64)], g: Grenzen) -> Registrierung {
        let mut global = s(1.0);
        let mut reg = Registrierung {
            transformationen: vec![s(1.0)],
            wanderung: Vec::new(),
            kritisch: false,
            maximum_massstab_prozent: 0.0,
            maximum_verschiebung_px: 0.0,
            trend_verschiebung_px_je_bild: [0.0; 2],
            verworfen: Vec::new(),
        };
        for &(m, k) in schritte {
            global = s(m).nach(global);
            let prozent = (global.massstab() - 1.0) * 100.0;
            let ok = prozent.abs() <= g.massstab_prozent && k >= g.korrelation_min;
            reg.kritisch |= !ok;
            reg.wanderung.push(Residuum {
                massstab_prozent: prozent,
                verschiebung_px: [0.0, 0.0],
                rotation_grad: 0.0,
                korrelation: k,
                angewendet: ok,
                grund: (!ok).then(|| GRENZE_VERLETZT.to_owned()),
            });
            reg.transformationen.push(if ok { global } else { s(1.0) });
        }
        reg
    }
    fn grenzen() -> Grenzen {
        Grenzen {
            massstab_prozent: 30.0,
            verschiebung_breite_prozent: 20.0,
            rotation_grad: 5.0,
            korrelation_min: 0.7,
        }
    }
    fn bilder(n: usize) -> Vec<Bild> {
        (0..n)
            .map(|_| Bild {
                breite: 64,
                hoehe: 48,
                rgb: vec![[0.5; 3]; 64 * 48],
            })
            .collect()
    }

    /// Fokusatmung über 30 % (Regressionstest in `tests/methode_pyramide.rs`): Alle Aufnahmen behalten ihre verlässliche
    /// Messung, keine fällt weg. Negativkontrolle: Mit einem früheren Stand wurden die Aufnahmen 8
    /// und 9 verworfen.
    #[test]
    fn fokusatmung_ueber_der_grenze_wird_angewendet() {
        let mut reg = registrierung(&[(0.95, 0.99); 8], grenzen());
        let vorher = reg.transformationen.clone();
        assert!(!reg.wanderung[6].angewendet && reg.kritisch);
        ohne_profil_festlegen(&mut reg, &bilder(9), grenzen(), &AtomicBool::new(false)).unwrap();
        assert!(reg.verworfen.is_empty());
        for (i, t) in reg.transformationen.iter().enumerate() {
            assert!((t.a - 0.95_f64.powi(i as i32)).abs() < 1e-12, "{i}: {t:?}");
        }
        // Innerhalb der Grenzen bitgleich wie gemessen.
        for i in 0..7 {
            assert_eq!(reg.transformationen[i].a.to_bits(), vorher[i].a.to_bits());
        }
        assert!(reg.wanderung[7].angewendet);
        assert_eq!(reg.wanderung[7].grund.as_deref(), Some(UEBER_GRENZE));
        assert!(reg.kritisch);
    }

    /// Unsichere Messung mitten in der Reihe und ein Sprung: Die unsichere Aufnahme liegt
    /// wie ihre Vorgängerin, der Sprung wird verworfen, die folgenden Aufnahmen bauen auf
    /// den gültigen Schritten auf. Negativkontrolle: Mit einem früheren Stand bekam Aufnahme 3 die
    /// Identität, und Aufnahme 4 und 6 trugen den unsicheren Schritt (×1,2) mit.
    #[test]
    fn unsichere_messung_und_sprung_in_der_mitte() {
        let schritte = [
            (0.99, 0.99),
            (1.2, 0.3),
            (0.99, 0.99),
            (0.5, 0.95),
            (0.99 / 0.5, 0.95),
        ];
        let mut reg = registrierung(&schritte, grenzen());
        ohne_profil_festlegen(&mut reg, &bilder(6), grenzen(), &AtomicBool::new(false)).unwrap();
        assert_eq!(reg.verworfen, vec![4]);
        let a: Vec<f64> = reg.transformationen.iter().map(|t| t.a).collect();
        let soll = [1.0, 0.99, 0.99, 0.9801, 1.0, 0.970299];
        for (i, (x, y)) in a.iter().zip(soll).enumerate() {
            assert!((x - y).abs() < 1e-9, "{i}: {a:?}");
        }
        assert!(!reg.wanderung[1].angewendet);
        assert!(reg.wanderung[2].angewendet && reg.wanderung[4].angewendet);
    }
}
