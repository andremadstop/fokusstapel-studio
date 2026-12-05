//! Opt-in-Messungen für den lokalen Datei-Prüfstand; keine Gerätezugriffe.
use crate::{Bild, StaplerFehler};
use std::{fs, path::PathBuf, time::Instant};

pub(crate) fn zeit(name: &str, start: Instant) {
    if std::env::var_os("FOKUS_STAPLER_ZEITEN").is_some() {
        eprintln!("Messzeit {name}: {:.6}", start.elapsed().as_secs_f64());
    }
}

/// FOKUS_FUSION_DIAGNOSE=Verzeichnis und FOKUS_FUSION_FENSTER=x,y,w,h.
/// Nur der angeforderte Ausschnitt wird als lineares RGB-f32 gespeichert.
/// Fehler im ausdrücklich angeforderten Export werden nicht verschluckt.
pub(crate) fn bild(name: &str, b: &Bild) -> Result<(), StaplerFehler> {
    let Some(dest) = std::env::var_os("FOKUS_FUSION_DIAGNOSE") else {
        return Ok(());
    };
    let window = std::env::var("FOKUS_FUSION_FENSTER")
        .map_err(|_| crate::profil::fehler("Diagnosefenster fehlt"))?;
    let values = window
        .split(',')
        .map(str::parse::<usize>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| crate::profil::fehler("Diagnosefenster ungültig"))?;
    let [x, y, w, h] = values.as_slice() else {
        return Err(crate::profil::fehler("Diagnosefenster erwartet x,y,w,h"));
    };
    if *w == 0
        || *h == 0
        || x.checked_add(*w).is_none_or(|v| v > b.breite)
        || y.checked_add(*h).is_none_or(|v| v > b.hoehe)
    {
        return Err(crate::profil::fehler("Diagnosefenster außerhalb des Bilds"));
    }
    let dest = PathBuf::from(dest);
    fs::create_dir_all(&dest)?;
    let crop = Bild {
        breite: *w,
        hoehe: *h,
        rgb: (*y..y + h)
            .flat_map(|yy| {
                b.rgb[yy * b.breite + x..yy * b.breite + x + w]
                    .iter()
                    .copied()
            })
            .collect(),
    };
    crate::pyramide::Ebene::schreiben(&dest.join(format!("{name}.f32")), &crop)?;
    fs::write(dest.join("fenster.json"), serde_json::to_vec(&values)?)?;
    Ok(())
}

pub(crate) fn karte(name: &str, values: &[f32], w: usize, h: usize) -> Result<(), StaplerFehler> {
    if std::env::var_os("FOKUS_FUSION_DIAGNOSE").is_none() {
        return Ok(());
    }
    bild(
        name,
        &Bild {
            breite: w,
            hoehe: h,
            rgb: values.iter().map(|v| [*v; 3]).collect(),
        },
    )
}
