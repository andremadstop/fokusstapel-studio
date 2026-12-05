//! Dateipipeline für die Verfahren Gewichtet und Tiefenkarte: ausgerichtete Vollbilder statt Pyramiden,
//! eigener Bildlieferant, bei Tiefenkarte zusätzlich `tiefe16.tiff` und `tiefe.json`.
use super::*;

/// Laufdaten aus `stapeln`, die Gewichtet und Tiefenkarte für Sidecar, Ausgabe und Aufräumen brauchen.
pub(super) struct Lauf<'a> {
    pub ziel: &'a Path,
    pub arbeit: &'a Path,
    pub start: Instant,
    pub hashes: &'a [String],
    pub exif: &'a Exif,
    pub reports: Vec<serde_json::Value>,
    pub profil_verwendet: bool,
    pub identitaet_geprueft: bool,
}

fn entfernen(p: &Path) -> Result<(), StaplerFehler> {
    match fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn stapeln(
    a: &Warpauftrag,
    l: Lauf,
    f: &dyn Fortschritt,
) -> Result<Stapelergebnis, StaplerFehler> {
    let (r, o, pool) = (a.r, a.o, a.pool);
    let phase = Instant::now();
    let quellen = ausgerichtet_ablegen(a, f, |aligned, i| {
        // Fest abgeleiteter Name; Rest eines abgebrochenen Laufs wird ersetzt.
        let pfad = l.arbeit.join(format!("a-{i:04}.f32"));
        entfernen(&pfad)?;
        Ok(vec![Ebene::schreiben(&pfad, &aligned)?])
    })?;
    crate::messung::zeit("Warp_Vollbilder", phase);
    let flach: Vec<Ebene> = quellen.iter().flatten().cloned().collect();
    let phase = Instant::now();
    let (bild, tiefe, name, verfahren_parameter) = match o.verfahren {
        Verfahren::Tiefenkarte => {
            f.stufe(Stufe::FusionTiefenkarte, 0, 1);
            let mut e = crate::fusion_tiefenkarte::fusion_mit_pool(&flach, o, f, pool)?;
            // Ohne verworfene Aufnahmen unverändert; sonst Index der ganzen Reihe.
            tiefe_auf_quellen(&mut e.tiefe, a.aktiv, r.bilder.len());
            (
                e.bild,
                Some(e.tiefe),
                "tiefenkarte",
                crate::fusion_tiefenkarte::parameter(o),
            )
        }
        _ => {
            f.stufe(Stufe::FusionGewichtet, 0, 1);
            let b = crate::fusion_gewichtet::fusion_mit_pool(&flach, o, f, pool)?;
            (b, None, "gewichtet", crate::fusion_gewichtet::parameter(o))
        }
    };
    crate::messung::zeit("Fusion_eigenes_Bild", phase);
    abbruch(f)?;
    let phase = Instant::now();
    let mut befund = pool.install(|| fusionsbefund(&bild, o, l.reports, 0, a.reg.kritisch));
    befund.tiefe = tiefe.as_ref().map(crate::tiefe::Tiefenkarte::befund);
    let geometrie = geometriebefund(a.frame, a.native, a.reg.clone());
    let ausgabe = l.ziel.join("stapel.tiff");
    let sidecar = l.ziel.join("stapel.json");
    f.stufe(Stufe::Schreiben, 0, 1);
    pool.install(|| {
        crate::ausgabe::schreiben_mit_json(
            &l.arbeit.join("stapel.tiff"),
            &bild,
            l.exif,
            &o.ausgabe,
            || {
                serde_json::json!({
                    "version":env!("CARGO_PKG_VERSION"),
                    // Quellen in der Lage ihrer EXIF-Orientierung gelesen (für die Retusche).
                    "exif_drehung":true,
                    "verfahren":{"name":name,"angefordert":o.verfahren,"parameter":verfahren_parameter,"ausrichten":o.ausrichten},
                    "ausgabekurve":ausgabekurve(o),
                    "optionen":o,"quellen":r.bilder,"quellen_sha256":l.hashes,
                    "profil_sha256":r.profil.as_ref().map(|p|serde_json::to_vec(p).map(|s|format!("{:x}",Sha256::digest(s)))).transpose().ok().flatten(),
                    "profil_verwendet":l.profil_verwendet,"profil_identitaet_geprueft":l.identitaet_geprueft,
                    "rahmen_geltung":if l.profil_verwendet {"alle_profilschritte_mit_ecc_reserve"} else {"nur_diese_reihe"},
                    "geometrie":geometrie,"befund":befund,
                    "laufzeit_sekunden":l.start.elapsed().as_secs_f64()
                })
            },
        )
    })?;
    abbruch(f)?;
    if let Some(t) = &tiefe {
        t.schreiben(l.arbeit, r)?;
        abbruch(f)?;
        for n in ["tiefe16.tiff", "tiefe.json"] {
            veroeffentlichen(&l.arbeit.join(n), &l.ziel.join(n), Rueckfall::Umbenennen)?;
        }
    }
    veroeffentlichen(
        &l.arbeit.join("stapel.tiff"),
        &ausgabe,
        Rueckfall::Umbenennen,
    )?;
    veroeffentlichen(
        &l.arbeit.join("stapel.json"),
        &sidecar,
        Rueckfall::Umbenennen,
    )?;
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(l.ziel.join("fertig"))?
        .sync_all()?;
    // Ab hier ist das Ergebnis vollständig. Ein Aufräumfehler entwertet es nicht.
    if let Err(e) = cache::aufraeumen(l.arbeit, a.originale, &quellen) {
        f.hinweis(&format!("Ergebnis fertig; Arbeitsdateien aufräumen: {e}"));
    }
    f.stufe(Stufe::Schreiben, 1, 1);
    crate::messung::zeit("Befund_Schreiben_Aufraeumen", phase);
    crate::messung::zeit("Gesamt", l.start);
    Ok(Stapelergebnis {
        bild: ausgabe,
        sidecar,
        rahmen: a.frame,
        kritisch: befund.kritisch,
        befund,
        geometrie,
        laufzeit: Laufzeit {
            gesamt_sekunden: l.start.elapsed().as_secs_f64(),
        },
        laufzeit_sekunden: l.start.elapsed().as_secs_f64(),
    })
}
