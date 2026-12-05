//! Cache nur mit geprüftem Quellen-/Entwicklungsschlüssel. Kein Überschreiben
//! beliebiger Arbeitsordner; alle zu bereinigenden Namen sind fest abgeleitet.
use super::*;
#[derive(Serialize, Deserialize)]
struct Eintrag {
    breite: usize,
    hoehe: usize,
    exif: Exif,
    befund: serde_json::Value,
    sha256: String,
}
fn entfernen(p: &Path) -> Result<(), StaplerFehler> {
    match fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
/// Schlüssel Version 2: Quellen werden in der Lage ihrer EXIF-Orientierung entwickelt;
/// ein Cache der Version 1 (ungedreht) passt nicht mehr.
pub(super) fn vorbereiten(
    arbeit: &Path,
    r: &Reihe,
    o: &Optionen,
    hashes: &[String],
) -> Result<(), StaplerFehler> {
    let key = serde_json::json!({"version":2,"exif_drehung":true,"quellen":r.bilder,"sha256":hashes,"linear":o.eingabe_linear,"rec709":o.eingabe_rec709,"rec709_transfer":if o.eingabe_rec709 { Some("stetig-v1") } else { None },"entwicklung":env!("CARGO_PKG_VERSION")});
    if arbeit.exists() {
        if arbeit.symlink_metadata()?.file_type().is_symlink() {
            return Err(fehler("Arbeitsordner darf kein symbolischer Link sein"));
        }
        let alt: serde_json::Value = serde_json::from_slice(&fs::read(arbeit.join("cache.json"))?)?;
        if alt != key {
            return Err(fehler("Arbeitscache gehört zu anderen Quellen/Entwicklungsparametern; neuen Zielordner wählen"));
        }
        for i in 0..r.bilder.len() {
            entfernen(&arbeit.join(format!("t-sml-{i:04}.f32")))?;
        }
        // Ausgabestaging kann nur zu diesem bereits identifizierten Auftrag gehören.
        for n in [
            "stapel.tiff",
            "stapel.json",
            "stapel-tiefe.tiff",
            "stapel-tiefe.json",
            "stapel-kombination.tiff",
            "stapel-kombination.json",
            "maske-kombination.png",
            "maske-unsicher.png",
            "tiefe16.tiff",
            "tiefe.json",
        ] {
            entfernen(&arbeit.join(n))?;
            crate::atomar::bereinigen(&arbeit.join(n))?;
        }
    } else {
        fs::create_dir(arbeit)?;
        crate::reihe::json_schreiben(&arbeit.join("cache.json"), &key)?;
    }
    Ok(())
}
pub(super) fn quelle(
    p: &Path,
    cache: &Path,
    o: &Optionen,
    anzahl: usize,
) -> Result<(Bild, Exif, serde_json::Value), StaplerFehler> {
    let meta = cache.with_extension("json");
    if meta.exists() {
        let e: Eintrag = serde_json::from_slice(&fs::read(&meta)?)?;
        if e.breite
            .checked_mul(e.hoehe)
            .and_then(|v| v.checked_mul(12))
            .map(|n| n as u64)
            != Some(cache.metadata()?.len())
            || eingabe::hash(cache)? != e.sha256
        {
            return Err(fehler(
                "Beschädigter Entwicklungscache; neuen Zielordner wählen",
            ));
        }
        let b = Ebene {
            pfad: cache.into(),
            breite: e.breite,
            hoehe: e.hoehe,
        }
        .lesen()?;
        b.pruefen()?;
        return Ok((b, e.exif, e.befund));
    }
    entfernen(cache)?;
    let (b, e, r) = eingabe::lesen(p, o)?;
    let need = (b.breite as u64)
        .checked_mul(b.hoehe as u64)
        .and_then(|p| p.checked_mul(28))
        .and_then(|p| p.checked_mul(anzahl as u64))
        .ok_or_else(|| StaplerFehler::Speicher("Platzbedarf zu groß".into()))?
        + 512 * 1024 * 1024;
    let stat = rustix::fs::statvfs(
        cache
            .parent()
            .ok_or_else(|| fehler("Cache ohne Elternordner"))?,
    )
    .map_err(std::io::Error::from)?;
    if stat.f_bavail.saturating_mul(stat.f_frsize) < need {
        return Err(StaplerFehler::Speicher(format!(
            "Zu wenig Plattenplatz: mindestens {} MiB [Schätzung]",
            need.div_ceil(1024 * 1024)
        )));
    }
    Ebene::schreiben(cache, &b)?;
    crate::atomar::bereinigen(&meta)?;
    crate::reihe::json_schreiben(
        &meta,
        &Eintrag {
            breite: b.breite,
            hoehe: b.hoehe,
            exif: e.clone(),
            befund: r.clone(),
            sha256: eingabe::hash(cache)?,
        },
    )?;
    Ok((b, e, r))
}
pub(super) fn pyramide_bereinigen(
    a: &Path,
    i: usize,
    mut w: usize,
    mut h: usize,
) -> Result<(), StaplerFehler> {
    let mut l = 0;
    loop {
        entfernen(&a.join(format!("p-{i:04}-{l:02}.f32")))?;
        if w.max(h) <= 8 {
            break;
        }
        w = w.div_ceil(2);
        h = h.div_ceil(2);
        l += 1;
    }
    Ok(())
}
pub(super) fn aufraeumen(
    a: &Path,
    originale: &[Ebene],
    quellen: &[Vec<Ebene>],
) -> Result<(), StaplerFehler> {
    for e in originale {
        entfernen(&e.pfad)?;
        entfernen(&e.pfad.with_extension("json"))?;
    }
    for p in quellen {
        for e in p {
            entfernen(&e.pfad)?;
        }
    }
    // Reste eines abgebrochenen Laufs mit anderem Verfahren (Pyramidenverfahren bzw.
    // Gewichtet und Tiefenkarte-Vollbilder). Alle Namen sind fest aus dem Quellindex abgeleitet;
    // 64 Ebenen decken jede mögliche Bildgröße ab.
    for i in 0..originale.len() {
        entfernen(&a.join(format!("a-{i:04}.f32")))?;
        for l in 0..64 {
            entfernen(&a.join(format!("p-{i:04}-{l:02}.f32")))?;
        }
    }
    for n in [
        "cache.json",
        "stapel.tiff",
        "stapel.json",
        "stapel-tiefe.tiff",
        "stapel-tiefe.json",
        "stapel-kombination.tiff",
        "stapel-kombination.json",
        "maske-kombination.png",
        "maske-unsicher.png",
        "tiefe16.tiff",
        "tiefe.json",
    ] {
        entfernen(&a.join(n))?;
    }
    fs::remove_dir(a)?;
    Ok(())
}
