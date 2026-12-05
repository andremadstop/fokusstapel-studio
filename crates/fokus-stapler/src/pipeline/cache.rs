//! Cache nur mit geprüftem Quellen-/Entwicklungsschlüssel. Kein Überschreiben
//! beliebiger Arbeitsordner; alle zu bereinigenden Namen sind fest abgeleitet.
use super::*;
#[derive(Serialize, Deserialize)]
struct Eintrag {
    breite: usize,
    hoehe: usize,
    exif: Exif,
    befund: serde_json::Value,
    pruefsumme: String,
}
/// Blockgröße der Cache-Prüfsumme: 2^20 Pixel = 12 MiB. Steht als Verfahren im
/// Cache-Schlüssel (`vorbereiten`); bei Änderung dort mitändern.
const BLOCK_PIXEL: usize = 1 << 20;
/// Prüfsumme einer Cachedatei: SHA-256 über die SHA-256 ihrer 12-MiB-Blöcke. Die Blöcke
/// werden parallel gehasht; ein durchgehender SHA-256 liefe auf einem Kern
/// (≈ 0,8 s je 24-Mpx-Datei). Gilt nur für den Cache. Quellen bleiben echter SHA-256 der
/// Datei (`eingabe::hash`).
fn pruefsumme_bytes(bytes: &[u8]) -> String {
    let teile: Vec<_> = bytes
        .par_chunks(BLOCK_PIXEL * 12)
        .map(Sha256::digest)
        .collect();
    zusammenfassen(&teile)
}
/// Dieselbe Prüfsumme aus dem Bild im Speicher, ohne die Datei erneut zu lesen.
fn pruefsumme_bild(b: &Bild) -> String {
    let teile: Vec<_> = b
        .rgb
        .par_chunks(BLOCK_PIXEL)
        .map_init(Vec::new, |puffer, block| {
            // In Stücken von 64 Ki Pixeln (768 KiB): kleiner Puffer je Thread, derselbe
            // Digest wie über den ganzen Block.
            let mut h = Sha256::new();
            for stueck in block.chunks(1 << 16) {
                crate::pyramide::als_bytes(stueck, puffer);
                h.update(&puffer[..]);
            }
            h.finalize()
        })
        .collect();
    zusammenfassen(&teile)
}
fn zusammenfassen<T: AsRef<[u8]>>(teile: &[T]) -> String {
    let mut h = Sha256::new();
    for t in teile {
        h.update(t);
    }
    format!("{:x}", h.finalize())
}
fn entfernen(p: &Path) -> Result<(), StaplerFehler> {
    match fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
/// Schlüssel Version 2: Quellen werden in der Lage ihrer EXIF-Orientierung entwickelt;
/// ein Cache der Version 1 (ungedreht) passt nicht mehr. Version 3: blockweise
/// Prüfsumme (`pruefsumme`) statt SHA-256 der ganzen Datei.
pub(super) fn vorbereiten(
    arbeit: &Path,
    r: &Reihe,
    o: &Optionen,
    hashes: &[String],
) -> Result<(), StaplerFehler> {
    let key = serde_json::json!({"version":3,"exif_drehung":true,"pruefsumme":"sha256-bloecke-12MiB","quellen":r.bilder,"sha256":hashes,"linear":o.eingabe_linear,"rec709":o.eingabe_rec709,"rec709_transfer":if o.eingabe_rec709 { Some("stetig-v1") } else { None },"entwicklung":env!("CARGO_PKG_VERSION")});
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
        let beschaedigt = || fehler("Beschädigter Entwicklungscache; neuen Zielordner wählen");
        if e.breite
            .checked_mul(e.hoehe)
            .and_then(|v| v.checked_mul(12))
            .map(|n| n as u64)
            != Some(cache.metadata()?.len())
        {
            return Err(beschaedigt());
        }
        // Einmal lesen: dieselben Bytes werden geprüft und dekodiert.
        let bytes = fs::read(cache)?;
        if pruefsumme_bytes(&bytes) != e.pruefsumme {
            return Err(beschaedigt());
        }
        let b = Bild {
            breite: e.breite,
            hoehe: e.hoehe,
            rgb: crate::pyramide::dekodieren(&bytes)?,
        };
        drop(bytes);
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
            pruefsumme: pruefsumme_bild(&b),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Prüfsumme aus dem Bild im Speicher entspricht der aus den geschriebenen
    /// Dateibytes, auch mit einem angebrochenen letzten Block.
    #[test]
    fn pruefsumme_aus_speicher_gleich_aus_datei() {
        let dir = std::env::temp_dir().join(format!("cache-p-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (breite, hoehe) = (1100, 1000);
        let b = Bild {
            breite,
            hoehe,
            rgb: (0..breite * hoehe)
                .map(|i| [i as f32, (i % 977) as f32 * 0.5, -(i as f32)])
                .collect(),
        };
        let p = dir.join("e.f32");
        Ebene::schreiben(&p, &b).unwrap();
        assert_eq!(
            pruefsumme_bild(&b),
            pruefsumme_bytes(&fs::read(&p).unwrap())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// Rundlauf über den Cache liefert dieselben Pixel. Ein gekipptes Byte (hier im
    /// zweiten Block) meldet „Beschädigter Entwicklungscache“; Gegenprobe: mit dem
    /// ursprünglichen Byte liest derselbe Aufruf wieder. Braucht ≥ 512 MiB frei im
    /// Temp-Ordner (Plattenplatzprüfung von `quelle`).
    #[test]
    fn beschaedigter_cache_wird_erkannt() {
        let dir = std::env::temp_dir().join(format!("cache-b-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (breite, hoehe) = (1100_u32, 1000_u32);
        let tif = dir.join("q.tiff");
        let mut t = tiff::encoder::TiffEncoder::new(fs::File::create(&tif).unwrap()).unwrap();
        let daten: Vec<u16> = (0..breite * hoehe * 3)
            .map(|i| (i % 60_000) as u16)
            .collect();
        t.write_image::<tiff::encoder::colortype::RGB16>(breite, hoehe, &daten)
            .unwrap();
        let cache = dir.join("original-0000.f32");
        let o = Optionen::default();
        let (erst, _, _) = quelle(&tif, &cache, &o, 1).unwrap();
        let (wieder, _, _) = quelle(&tif, &cache, &o, 1).unwrap();
        assert_eq!(erst.rgb, wieder.rgb);

        let mut bytes = fs::read(&cache).unwrap();
        let stelle = BLOCK_PIXEL * 12 + 5;
        assert!(stelle < bytes.len());
        bytes[stelle] ^= 1;
        fs::write(&cache, &bytes).unwrap();
        let text = quelle(&tif, &cache, &o, 1).err().unwrap().to_string();
        assert!(text.contains("Beschädigter Entwicklungscache"), "{text}");

        bytes[stelle] ^= 1;
        fs::write(&cache, &bytes).unwrap();
        assert!(quelle(&tif, &cache, &o, 1).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }
}
