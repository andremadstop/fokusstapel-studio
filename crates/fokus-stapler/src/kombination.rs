//! Kombination (Diagnose): Wo die Tiefendiagnose sichere Belege hat, nimmt sie das
//! Tiefenbild, sonst bleibt die Pyramide.
//! Alle Radien beziehen sich auf das gemeinsame Ausgaberaster.
use crate::{
    fusion_pyramide::boxmittel, pyramide, tiefe::Tiefenkarte, Bild, Fortschritt, Optionen,
    StaplerFehler,
};
use std::collections::VecDeque;
pub const Z_MIN: f32 = 0.1;
pub struct Ergebnis {
    pub bild: Bild,
    /// Anteil des Tiefenbilds am feinsten Band: 0 = Pyramide, 1 = Tiefenbild.
    pub maske: Vec<f32>,
    pub unsicher: Vec<u8>,
}
/// Separables gleitendes Extremum, O(Pixel), Randfenster abgeschnitten.
fn extrem(src: &[f32], w: usize, h: usize, r: usize, maximum: bool) -> Vec<f32> {
    let pass = |input: &[f32], vertical: bool| {
        let mut out = vec![0.0; w * h];
        let (lines, len) = if vertical { (w, h) } else { (h, w) };
        for line in 0..lines {
            let at = |x: usize| if vertical { x * w + line } else { line * w + x };
            let mut q: VecDeque<usize> = VecDeque::new();
            let mut end = 0;
            for x in 0..len {
                while end < (x + r + 1).min(len) {
                    let value = input[at(end)];
                    while q.back().is_some_and(|j| {
                        if maximum {
                            input[at(*j)] <= value
                        } else {
                            input[at(*j)] >= value
                        }
                    }) {
                        q.pop_back();
                    }
                    q.push_back(end);
                    end += 1;
                }
                while q.front().is_some_and(|j| *j < x.saturating_sub(r)) {
                    q.pop_front();
                }
                if let Some(j) = q.front() {
                    out[at(x)] = input[at(*j)];
                }
            }
        }
        out
    };
    pass(&pass(src, false), true)
}
fn mindestflaeche(mask: &mut [f32], w: usize, h: usize) {
    let mut seen = vec![false; mask.len()];
    let mut component = Vec::new();
    for start in 0..mask.len() {
        if seen[start] || mask[start] == 0.0 {
            continue;
        }
        component.clear();
        component.push(start);
        seen[start] = true;
        let mut next = 0;
        while next < component.len() {
            let i = component[next];
            next += 1;
            let (x, y) = (i % w, i / w);
            for j in [
                x.checked_sub(1).map(|x| y * w + x),
                (x + 1 < w).then_some(i + 1),
                y.checked_sub(1).map(|y| y * w + x),
                (y + 1 < h).then_some(i + w),
            ]
            .into_iter()
            .flatten()
            {
                if !seen[j] && mask[j] > 0.0 {
                    seen[j] = true;
                    component.push(j);
                }
            }
        }
        if component.len() < 64 {
            for &i in &component {
                mask[i] = 0.0;
            }
        }
    }
}
pub fn fusion(
    p: &Bild,
    t: &Bild,
    d: &Tiefenkarte,
    textur: &[f32],
    o: &Optionen,
    f: &dyn Fortschritt,
) -> Result<Ergebnis, StaplerFehler> {
    p.pruefen()?;
    t.pruefen()?;
    o.pruefen()?;
    let (w, h) = (p.breite, p.hoehe);
    if (t.breite, t.hoehe) != (w, h)
        || (d.breite, d.hoehe) != (w, h)
        || d.index.len() != w * h
        || d.zuverlaessigkeit.len() != w * h
        || textur.len() != w * h
        || d.quellen == 0
        || d.zuverlaessigkeit
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        || textur.iter().any(|v| !v.is_finite() || *v < 0.0)
        || d.index
            .iter()
            .any(|v| !v.is_nan() && (!v.is_finite() || *v < 0.0 || *v > (d.quellen - 1) as f32))
    {
        return Err(crate::profil::fehler("Ungleiche Karten der Kombination"));
    }
    // Konservativ 160 Byte je Pixel.
    let bedarf = w
        .checked_mul(h)
        .and_then(|v| v.checked_mul(160))
        .unwrap_or(usize::MAX);
    if bedarf > o.speicher_mb as usize * 1024 * 1024 {
        return Err(crate::pipeline::speicher::zu_wenig(
            &format!("Die Kombination (Kombination) bei {w} × {h} px"),
            bedarf,
            o,
        ));
    }
    if f.abgebrochen() {
        return Err(StaplerFehler::Abgebrochen);
    }
    // Die SML der Tiefendiagnose ist bereits kontrast-/rauschbereinigt: >0 ist dessen
    // dokumentierter Texturbeleg, keine neue Helligkeitsklassifikation.
    let lo = extrem(
        &d.index
            .iter()
            .map(|v| if v.is_finite() { *v } else { f32::INFINITY })
            .collect::<Vec<_>>(),
        w,
        h,
        o.parameter.tiefe_radius,
        false,
    );
    let hi = extrem(
        &d.index
            .iter()
            .map(|v| if v.is_finite() { *v } else { f32::NEG_INFINITY })
            .collect::<Vec<_>>(),
        w,
        h,
        o.parameter.tiefe_radius,
        true,
    );
    let mut mask: Vec<f32> = (0..w * h)
        .map(|i| {
            if d.index[i].is_finite()
                && d.zuverlaessigkeit[i] >= Z_MIN
                && textur[i] > 0.0
                && hi[i] - lo[i] <= o.parameter.k_tiefe as f32
            {
                1.0
            } else {
                0.0
            }
        })
        .collect();
    drop((lo, hi));
    mask = extrem(&extrem(&mask, w, h, 1, false), w, h, 1, true);
    mindestflaeche(&mut mask, w, h);
    // Vier Laplace-Bänder bis 1/8; weiche Maskenbasis mit 8-px-Radius.
    // Verarbeitung als Differenz Tiefenbild − Pyramide erhält den reinen Rückfall auf die
    // Pyramide exakt.
    let soft = boxmittel(&mask, w, h, 8, f)?;
    let mut weights = Bild {
        breite: w,
        hoehe: h,
        rgb: soft.iter().map(|v| [*v; 3]).collect(),
    };
    let mut delta = Bild {
        breite: w,
        hoehe: h,
        rgb: t
            .rgb
            .iter()
            .zip(&p.rgb)
            .map(|(a, b)| std::array::from_fn(|c| a[c] - b[c]))
            .collect(),
    };
    let mut bands = Vec::new();
    for level in 0..=3 {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let next = (level < 3 && delta.breite.max(delta.hoehe) > 1).then(|| pyramide::halb(&delta));
        for y in 0..delta.hoehe {
            for x in 0..delta.breite {
                let i = y * delta.breite + x;
                let up = next
                    .as_ref()
                    .map_or([0.0; 3], |b| pyramide::expand(b, x, y));
                for (c, v) in delta.rgb[i].iter_mut().enumerate() {
                    *v = (*v - up[c]) * weights.rgb[i][0];
                }
            }
        }
        bands.push(delta);
        if let Some(b) = next {
            delta = b;
            weights = pyramide::halb(&weights);
        } else {
            break;
        }
    }
    let mut sum = bands
        .pop()
        .ok_or_else(|| crate::profil::fehler("Leere Pyramide der Kombination"))?;
    while let Some(mut band) = bands.pop() {
        for y in 0..band.hoehe {
            for x in 0..band.breite {
                let i = y * band.breite + x;
                let up = pyramide::expand(&sum, x, y);
                for (c, v) in band.rgb[i].iter_mut().enumerate() {
                    *v += up[c];
                }
            }
        }
        sum = band;
    }
    // Laplace-Expansion reicht über das Band hinaus. Eine stetige Hülle
    // begrenzt sie auf die geforderten 8 px; reine Pyramiden- und Tiefenkerne bleiben exakt.
    for (i, v) in sum.rgb.iter_mut().enumerate() {
        let s = soft[i];
        for (c, value) in v.iter_mut().enumerate() {
            let direct = s * (t.rgb[i][c] - p.rgb[i][c]);
            *value = p.rgb[i][c] + direct + 4.0 * s * (1.0 - s) * (*value - direct);
        }
        if s == 0.0 {
            *v = p.rgb[i];
        } else if s == 1.0 {
            *v = t.rgb[i];
        }
    }
    Ok(Ergebnis {
        bild: sum,
        maske: soft,
        unsicher: d
            .zuverlaessigkeit
            .iter()
            .map(|v| if *v < Z_MIN { 255 } else { 0 })
            .collect(),
    })
}
/// Retuschemasken im ursprünglichen Raster, atomar wie die TIFF-Produkte.
pub(crate) fn masken(k: &Ergebnis, ziel: &std::path::Path) -> Result<(), StaplerFehler> {
    for (name, values) in [
        (
            "maske-kombination.png",
            k.maske
                .iter()
                .map(|v| (v * 255.0).round() as u8)
                .collect::<Vec<_>>(),
        ),
        ("maske-unsicher.png", k.unsicher.clone()),
    ] {
        let path = ziel.join(name);
        let tmp = crate::atomar::TempDatei::neu(&path)?;
        image::write_buffer_with_format(
            &mut tmp.datei(),
            &values,
            k.bild.breite as u32,
            k.bild.hoehe as u32,
            image::ExtendedColorType::L8,
            image::ImageFormat::Png,
        )
        .map_err(|e| crate::profil::fehler(&format!("PNG-Ausgabe: {e}")))?;
        tmp.datei().sync_all()?;
        tmp.veroeffentlichen(&path)?;
    }
    Ok(())
}
/// Schneller eigener Befund im gemeinsamen Raster bis 2048 px Kantenlänge.
/// Keine neue Ausrichtung; ausdrücklich andere Auflösung als der Endprüfstand.
pub(crate) fn referenz(
    quellen: &[Vec<pyramide::Ebene>],
    f: &dyn Fortschritt,
    ausgabe: &crate::Ausgabe,
) -> Result<fokus_qualitaet::pruefmetrik::Referenz, StaplerFehler> {
    let params = fokus_qualitaet::Parameter {
        pruefmetrik_srgb: true,
        ..Default::default()
    };
    let mut reference = None;
    for p in quellen {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let b = messbild(crate::fusion_tiefe::quelle(p, f)?, ausgabe);
        if reference.is_none() {
            reference = Some(
                fokus_qualitaet::pruefmetrik::Referenz::neu(b.width(), b.height(), &params)
                    .map_err(|s| crate::profil::fehler(&s))?,
            );
        }
        if let Some(r) = &mut reference {
            r.hinzufuegen(&b).map_err(|s| crate::profil::fehler(&s))?;
        }
    }
    let mut reference =
        reference.ok_or_else(|| crate::profil::fehler("Leere Qualitätsreferenz"))?;
    reference.abschliessen();
    Ok(reference)
}
fn messbild(mut b: Bild, ausgabe: &crate::Ausgabe) -> fokus_qualitaet::Messbild {
    // Erst exakt die quantisierten Ausgabewerte erzeugen, dann die bekannte
    // Transferfunktion zurücknehmen. Damit gehören EV und Knie zum Befund.
    use rayon::prelude::*;
    b.rgb.par_iter_mut().for_each(|p| {
        *p = crate::ausgabe::tonwert(*p, ausgabe).map(|v| {
            let v = v as f32 / 65535.0;
            match ausgabe.tonwert {
                crate::Tonwert::WieEingabe => crate::farbe::rec709_dekodieren(v),
                crate::Tonwert::Linear16 => v,
                crate::Tonwert::Srgb16 => {
                    if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    }
                }
            }
        });
    });
    while b.breite.max(b.hoehe) > 2048 {
        b = pyramide::halb(&b);
    }
    image::ImageBuffer::from_fn(b.breite as u32, b.hoehe as u32, |x, y| {
        let rgb = b.rgb[y as usize * b.breite + x as usize];
        image::Rgba([encode(rgb[0]), encode(rgb[1]), encode(rgb[2]), 65535])
    })
}
fn encode(v: f32) -> u16 {
    let v = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}
pub(crate) fn messen(
    r: &fokus_qualitaet::pruefmetrik::Referenz,
    b: &Bild,
    ausgabe: &crate::Ausgabe,
) -> Result<serde_json::Value, StaplerFehler> {
    if r.quellen.anzahl < 2 {
        return Ok(
            serde_json::json!({"lichthof_index":null,"echo_promille":null,"raster":[r.komposit.width(),r.komposit.height()],"grund":"Einzelbild: mindestens zwei Quellen für Qualitätsvergleich erforderlich"}),
        );
    }
    let p = fokus_qualitaet::Parameter {
        pruefmetrik_srgb: true,
        ..Default::default()
    };
    let z = fokus_qualitaet::pruefmetrik::messen(r, &messbild(b.clone(), ausgabe), &p)
        .map_err(|s| crate::profil::fehler(&s))?;
    Ok(
        serde_json::json!({"lichthof_index":z.lichthof_index,"echo_promille":z.echo_promille,"raster":[r.komposit.width(),r.komposit.height()],"quelle":"ausgerichtete Quellen und eigenes Ergebnis mit ausgegebener EV/Knie/Kurve und TIFF16-Quantisierung; linear binomialhalbiert bis max. 2048 px, dann sRGB16; kein Endprüfstand"}),
    )
}
