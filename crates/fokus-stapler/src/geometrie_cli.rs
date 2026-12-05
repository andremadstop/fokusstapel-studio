//! Gerätefreie Befehle für Profil und Ausrichtung, explizite Zielpfade, maschinenlesbarer Befund.
use fokus_stapler::{
    geometrie::{registrieren, vorschau_versatz, Grenzen},
    profil::Profil,
    punktraster, reihe, StaplerFehler,
};
use std::{ffi::OsString, path::PathBuf};
fn fehler() -> StaplerFehler {
    StaplerFehler::Eingabe("profil-punktraster <Ordner|Liste.txt> --aus profil.json --start N --inkrement I [--kamera Text --objektiv Text]; ausrichten <Reihe> --aus befund.json [--profil profil.json]".into())
}
pub fn run(args: &[OsString]) -> Result<(), StaplerFehler> {
    let command = args[0].to_str().ok_or_else(fehler)?;
    let source = PathBuf::from(args.get(1).ok_or_else(fehler)?);
    let mut target = None;
    let mut start = None;
    let mut inkrement = None;
    let mut profil = None;
    let mut kamera = None;
    let mut objektiv = None;
    let mut i = 2;
    while i < args.len() {
        let key = args[i].to_str().ok_or_else(fehler)?;
        i += 1;
        let value = args.get(i).ok_or_else(fehler)?;
        match key {
            "--aus" => target = Some(PathBuf::from(value)),
            "--start" => {
                start = Some(
                    value
                        .to_str()
                        .ok_or_else(fehler)?
                        .parse::<u32>()
                        .map_err(|_| fehler())?,
                )
            }
            "--inkrement" => {
                inkrement = Some(
                    value
                        .to_str()
                        .ok_or_else(fehler)?
                        .parse::<u8>()
                        .map_err(|_| fehler())?,
                )
            }
            "--profil" => profil = Some(PathBuf::from(value)),
            "--kamera" => kamera = Some(value.to_string_lossy().into_owned()),
            "--objektiv" => objektiv = Some(value.to_string_lossy().into_owned()),
            _ => return Err(fehler()),
        }
        i += 1;
    }
    let target = target.ok_or_else(fehler)?;
    if target.symlink_metadata().is_ok() {
        return Err(StaplerFehler::Eingabe("Ausgabepfad bereits belegt".into()));
    }
    let files = reihe::dateien(&source)?;
    if command == "profil-punktraster" {
        if profil.is_some() {
            return Err(fehler());
        }
        let mut result = punktraster::auswerten_iter(
            files.iter().map(|p| reihe::lesen(p)),
            start.ok_or_else(fehler)?,
            inkrement.ok_or_else(fehler)?,
        )?;
        if let Some(v) = kamera {
            result.profil.zusatz.insert("kamera".into(), v.into());
        }
        if let Some(v) = objektiv {
            result.profil.zusatz.insert("objektiv".into(), v.into());
        }
        result
            .profil
            .zusatz
            .insert("quellen".into(), serde_json::to_value(&files)?);
        result
            .profil
            .zusatz
            .insert("befund".into(), serde_json::to_value(&result.befund)?);
        reihe::json_schreiben(&target, &result.profil)?;
        println!("{}", serde_json::to_string_pretty(&result.befund)?);
        if result.befund.kritisch {
            std::process::exit(2);
        }
    } else {
        ausrichten(&files, &target, profil, start, inkrement)?;
    }
    Ok(())
}
fn halb(b: &fokus_stapler::Bild) -> fokus_stapler::Bild {
    let (w, h) = (b.breite / 2, b.hoehe / 2);
    let rgb = (0..w * h)
        .map(|i| {
            let j = 2 * (i / w) * b.breite + 2 * (i % w);
            std::array::from_fn(|c| {
                (b.rgb[j][c]
                    + b.rgb[j + 1][c]
                    + b.rgb[j + b.breite][c]
                    + b.rgb[j + b.breite + 1][c])
                    * 0.25
            })
        })
        .collect();
    fokus_stapler::Bild {
        breite: w,
        hoehe: h,
        rgb,
    }
}

fn ausrichten(
    files: &[PathBuf],
    target: &std::path::Path,
    profil: Option<PathBuf>,
    start: Option<u32>,
    inkrement: Option<u8>,
) -> Result<(), StaplerFehler> {
    let profiles = profil.map(|p| Profil::lesen(&p)).transpose()?;
    if profiles.as_ref().is_some_and(|p| p.len() != 1) {
        return Err(StaplerFehler::Eingabe(
            "Genau ein Geometrieprofil auswählen".into(),
        ));
    }
    let p = profiles.as_ref().and_then(|p| p.first());
    if let Some(p) = p {
        if start != p.startschritt || inkrement != p.inkrement {
            return Err(StaplerFehler::Eingabe(
                "Start/Inkrement ausdrücklich passend zum Profil angeben".into(),
            ));
        }
    }
    let mut factor = 1.0;
    let mut native = None;
    let bilder = files
        .iter()
        .map(|path| {
            let mut b = reihe::lesen(path)?;
            let dims = [b.breite, b.hoehe];
            if native.is_some_and(|v| v != dims) {
                return Err(StaplerFehler::Eingabe("Unterschiedliche Quellmaße".into()));
            }
            native = Some(dims);
            factor = 1.0;
            while b.breite.max(b.hoehe) > 2048 {
                b = halb(&b);
                factor *= 2.0;
            }
            Ok(b)
        })
        .collect::<Result<Vec<_>, StaplerFehler>>()?;
    let erstes = bilder.first().ok_or_else(fehler)?;
    let vorschau = [erstes.breite, erstes.hoehe];
    let versatz = vorschau_versatz(native.ok_or_else(fehler)?, vorschau, factor);
    let mut scaled = p.cloned();
    if let Some(pp) = &mut scaled {
        if pp.bildmasse != native {
            return Err(StaplerFehler::Eingabe(
                "Profil-Bildmaße stimmen nicht überein".into(),
            ));
        }
        pp.bildmasse = Some(vorschau);
        pp.auf_vorschau(factor, versatz);
    }
    let mut result = registrieren(&bilder, scaled.as_ref(), Grenzen::default())?;
    for t in &mut result.transformationen {
        *t = t.auf_voll(factor, versatz);
    }
    for r in &mut result.wanderung {
        for v in &mut r.verschiebung_px {
            *v *= factor;
        }
    }
    result.maximum_verschiebung_px *= factor;
    result.trend_verschiebung_px_je_bild = result.trend_verschiebung_px_je_bild.map(|v| v * factor);
    let frame = match p {
        Some(p) => fokus_stapler::geometrie::projekt_rahmen(p, Grenzen::default())?,
        None => {
            fokus_stapler::geometrie::rahmen(native.ok_or_else(fehler)?, &result.transformationen)?
        }
    };
    result.kritisch |=
        result.maximum_massstab_prozent > 0.5 || result.maximum_verschiebung_px > 3.0;
    let mut json = serde_json::to_value(&result)?;
    json["kanonischer_rahmen"] = serde_json::to_value(frame)?;
    json["rahmen_geltung"] = serde_json::json!(if p.is_some() {
        "alle_profilschritte_mit_ecc_reserve"
    } else {
        "nur_diese_reihe"
    });
    json["profil_kill_kriterium"] = serde_json::json!(
        result.maximum_massstab_prozent > 0.5 || result.maximum_verschiebung_px > 3.0
    );
    reihe::json_schreiben(target, &json)?;
    println!("{}", serde_json::to_string_pretty(&json)?);
    if result.kritisch {
        std::process::exit(2);
    }
    Ok(())
}
