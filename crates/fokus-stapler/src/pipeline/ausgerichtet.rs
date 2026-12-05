//! Ein Quellbild eines fertigen Laufs in Ergebnisgeometrie, für die Retusche.
//!
//! Nach einem erfolgreichen Lauf räumt die Pipeline `.arbeit/` vollständig ab; die
//! ausgerichteten Quellen liegen also nicht mehr vor. Dieses Modul rechnet sie aus dem
//! Engine-Sidecar `stapel.json` nach: dieselbe Eingabekennlinie ([`super::eingabe::lesen`]),
//! dieselbe Transformation und derselbe Rahmen, dasselbe Verzerren in 64-Zeilen-Streifen
//! ([`geometrie::warp_mit_pool`]) und dieselbe Regel, wann überhaupt verzerrt wird. Damit
//! liegen die Pixel so vor, wie die Fusion sie gesehen hat. Die Tonwerte (Belichtung,
//! Knie, sRGB) wendet [`ablegen`] über [`crate::ausgabe::schreiben`] an, also genau wie
//! beim Ergebnisbild.
use super::{eingabe, Optionen};
use crate::{
    geometrie::{self, Aehnlichkeit, Rahmen},
    profil::fehler,
    Bild, Exif, StaplerFehler,
};
use std::{fs, path::Path};

/// Was aus dem Sidecar für das Nachrechnen gebraucht wird.
struct Lauf {
    quellen: Vec<std::path::PathBuf>,
    hashes: Vec<String>,
    optionen: Optionen,
    rahmen: Rahmen,
    transformationen: Vec<Aehnlichkeit>,
    /// Nullbasierte Indizes der Aufnahmen, die nicht gestapelt wurden (fehlt in älteren
    /// Sidecars: dann keine).
    verworfen: Vec<usize>,
    profil_verwendet: bool,
    /// Der Lauf hat die Quellen in der Lage ihrer EXIF-Orientierung gelesen (fehlt in
    /// Sidecars älterer Versionen: dann ungedreht).
    exif_drehung: bool,
}

fn feld<'a>(
    wert: &'a serde_json::Value,
    pfad: &[&str],
) -> Result<&'a serde_json::Value, StaplerFehler> {
    let mut w = wert;
    for teil in pfad {
        w = w.get(*teil).ok_or_else(|| {
            fehler(&format!(
                "stapel.json ohne Feld „{}“; Ergebnis mit dieser Version neu rendern",
                pfad.join(".")
            ))
        })?;
    }
    Ok(w)
}

fn lauf_lesen(sidecar: &Path) -> Result<Lauf, StaplerFehler> {
    let wert: serde_json::Value = serde_json::from_slice(&fs::read(sidecar)?)?;
    let quellen: Vec<std::path::PathBuf> =
        serde_json::from_value(feld(&wert, &["quellen"])?.clone())?;
    let hashes: Vec<String> = serde_json::from_value(feld(&wert, &["quellen_sha256"])?.clone())?;
    let optionen: Optionen = serde_json::from_value(feld(&wert, &["optionen"])?.clone())?;
    let rahmen: Rahmen = serde_json::from_value(feld(&wert, &["geometrie", "rahmen"])?.clone())?;
    let transformationen: Vec<Aehnlichkeit> = serde_json::from_value(
        feld(&wert, &["geometrie", "registrierung", "transformationen"])?.clone(),
    )?;
    let verworfen: Vec<usize> = feld(&wert, &["geometrie", "registrierung"])?
        .get("verworfen")
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default();
    let profil_verwendet = wert
        .get("profil_verwendet")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let exif_drehung = wert
        .get("exif_drehung")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    if quellen.len() != hashes.len() || quellen.len() != transformationen.len() {
        return Err(fehler(
            "stapel.json unstimmig: Zahl der Quellen, Prüfsummen und Transformationen weicht ab",
        ));
    }
    Ok(Lauf {
        quellen,
        hashes,
        optionen,
        rahmen,
        transformationen,
        verworfen,
        profil_verwendet,
        exif_drehung,
    })
}

/// Quellbild `index` (Reihenfolge wie `quellen` im Sidecar) linear in Ergebnisgeometrie,
/// dazu die Ausgabeoptionen des Laufs.
///
/// # Errors
/// Sidecar fehlt oder ist unvollständig, Index außerhalb oder Aufnahme nicht gestapelt
/// (`geometrie.registrierung.verworfen`), Quellbild seit dem Rendern
/// verändert (Prüfsumme), Quelle per EXIF gedreht bei einem Sidecar ohne
/// `exif_drehung` (ältere Version), Quelle nicht lesbar oder Rahmen passt nicht.
pub fn quellbild(sidecar: &Path, index: usize) -> Result<(Bild, crate::Ausgabe), StaplerFehler> {
    let l = lauf_lesen(sidecar)?;
    let (Some(pfad), Some(hash), Some(t)) = (
        l.quellen.get(index),
        l.hashes.get(index),
        l.transformationen.get(index),
    ) else {
        return Err(fehler(&format!(
            "Quellbild {} gehört nicht zu diesem Ergebnis ({} Quellen)",
            index + 1,
            l.quellen.len()
        )));
    };
    if l.verworfen.contains(&index) {
        // Für eine verworfene Aufnahme steht im Sidecar nur die Vorgabe, die die Messung
        // als falsch gezeigt hat; aus ihr zu malen setzte falsch liegende Pixel ein.
        return Err(fehler(&format!(
            "Quellbild {} wurde nicht gestapelt (nicht ausrichtbar); Retusche aus dieser Quelle gesperrt",
            index + 1
        )));
    }
    if !pfad.is_file() {
        return Err(fehler(&format!("Quellbild fehlt: {}", pfad.display())));
    }
    if eingabe::hash(pfad)? != *hash {
        return Err(fehler(&format!(
            "Quellbild {} wurde seit dem Rendern verändert; Retusche aus dieser Quelle gesperrt",
            pfad.display()
        )));
    }
    // Ältere Läufe haben die Quellen ungedreht gestapelt. Bei gedrehter oder gespiegelter
    // Quelle passten die heute gelesenen (gedrehten) Pixel nicht mehr; bei 180° oder
    // Spiegelung bliebe das ohne Fehler, deshalb vorher sperren.
    if !l.exif_drehung && crate::reihe::orientierung(pfad)? != 1 {
        return Err(fehler(&format!(
            "Quellbild {} ist per EXIF gedreht, das Ergebnis stammt von einer älteren Version, die die Drehung nicht anwandte; Ergebnis neu rendern, dann ist Retusche aus dieser Quelle möglich",
            index + 1
        )));
    }
    let (b, _exif, _befund) = eingabe::lesen(pfad, &l.optionen)?;
    b.pruefen()?;
    // Dieselbe Regel wie `Warpauftrag::verzerren` in `stapeln`.
    let verzerren = !((l.quellen.len() == 1 && !l.profil_verwendet) || !l.optionen.ausrichten);
    let bild = if verzerren {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(l.optionen.threads.clamp(1, 32))
            .build()
            .map_err(|e| fehler(&format!("Threadpool: {e}")))?;
        geometrie::warp_mit_pool(&b, *t, l.rahmen, &pool)?
    } else {
        b
    };
    if [bild.breite, bild.hoehe] != [l.rahmen.breite, l.rahmen.hoehe] {
        return Err(fehler(&format!(
            "Quellbild {} hat {} × {} Pixel, das Ergebnis {} × {}",
            index + 1,
            bild.breite,
            bild.hoehe,
            l.rahmen.breite,
            l.rahmen.hoehe
        )));
    }
    Ok((bild, l.optionen.ausgabe))
}

/// Schreibt Quellbild `index` als 16-Bit-TIFF nach `ziel`, mit denselben Tonwerten wie
/// das Ergebnisbild. Ein vorhandenes Ziel wird nie überschrieben (Fehler der Ausgabe).
///
/// # Errors
/// Wie [`quellbild`], dazu Schreibfehler.
pub fn ablegen(sidecar: &Path, index: usize, ziel: &Path) -> Result<(), StaplerFehler> {
    let (bild, ausgabe) = quellbild(sidecar, index)?;
    crate::ausgabe::schreiben(ziel, &bild, &Exif::default(), &ausgabe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fehlendes_feld_nennt_den_pfad() {
        let dir = std::env::temp_dir().join(format!("ausgerichtet-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("stapel.json");
        fs::write(&p, br#"{"quellen":[],"quellen_sha256":[]}"#).unwrap();
        let text = quellbild(&p, 0).err().unwrap().to_string();
        assert!(text.contains("optionen"), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Eine verworfene Aufnahme ist für die Retusche gesperrt, noch bevor die Datei
    /// gelesen wird (hier gibt es sie gar nicht). Negativkontrolle: ohne die Sperre
    /// meldet derselbe Aufruf „Quellbild fehlt“.
    #[test]
    fn verworfene_aufnahme_ist_fuer_die_retusche_gesperrt() {
        let dir = std::env::temp_dir().join(format!("ausgerichtet-v-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("stapel.json");
        let id = Aehnlichkeit::default();
        let sidecar = |verworfen: serde_json::Value| {
            serde_json::json!({
                "quellen": [dir.join("a.tiff"), dir.join("b.tiff")],
                "quellen_sha256": ["0", "0"],
                "optionen": Optionen::default(),
                "geometrie": {
                    "rahmen": Rahmen { breite: 16, hoehe: 16, ursprung: [-7.5, -7.5], massstab: 1.0 },
                    "registrierung": { "transformationen": [id, id], "verworfen": verworfen },
                },
            })
        };
        fs::write(
            &p,
            serde_json::to_vec(&sidecar(serde_json::json!([1]))).unwrap(),
        )
        .unwrap();
        let text = quellbild(&p, 1).err().unwrap().to_string();
        assert!(text.contains("nicht gestapelt"), "{text}");
        let text = quellbild(&p, 0).err().unwrap().to_string();
        assert!(text.contains("Quellbild fehlt"), "{text}");
        // Ältere Sidecars ohne das Feld bleiben lesbar.
        fs::write(
            &p,
            serde_json::to_vec(&sidecar(serde_json::Value::Null)).unwrap(),
        )
        .unwrap();
        let text = quellbild(&p, 1).err().unwrap().to_string();
        assert!(text.contains("Quellbild fehlt"), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Ein Sidecar ohne `exif_drehung` (ältere Version) sperrt die Retusche aus einer per
    /// EXIF gedrehten Quelle, auch bei 180° (gleiche Maße, sonst ohne Fehler). Gegenprobe:
    /// mit `exif_drehung` und bei aufrechter Quelle greift die Sperre nicht.
    #[test]
    fn alter_lauf_mit_gedrehter_quelle_ist_gesperrt() {
        let dir = std::env::temp_dir().join(format!("ausgerichtet-d-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let tiff = |name: &str, lage: u16| {
            let p = dir.join(name);
            let mut t = tiff::encoder::TiffEncoder::new(fs::File::create(&p).unwrap()).unwrap();
            let mut img = t
                .new_image::<tiff::encoder::colortype::RGB16>(16, 16)
                .unwrap();
            img.encoder()
                .write_tag(tiff::tags::Tag::Orientation, lage)
                .unwrap();
            img.write_data(&vec![30_000_u16; 16 * 16 * 3]).unwrap();
            p
        };
        let id = Aehnlichkeit::default();
        let pruefen = |quelle: &Path, drehung: Option<bool>| {
            let mut wert = serde_json::json!({
                "quellen": [quelle, quelle],
                "quellen_sha256": [eingabe::hash(quelle).unwrap(), eingabe::hash(quelle).unwrap()],
                "optionen": Optionen::default(),
                "geometrie": {
                    "rahmen": Rahmen { breite: 16, hoehe: 16, ursprung: [-7.5, -7.5], massstab: 1.0 },
                    "registrierung": { "transformationen": [id, id] },
                },
            });
            if let Some(d) = drehung {
                wert["exif_drehung"] = serde_json::json!(d);
            }
            let p = dir.join("stapel.json");
            fs::write(&p, serde_json::to_vec(&wert).unwrap()).unwrap();
            quellbild(&p, 0)
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default()
        };
        let gedreht = tiff("l3.tif", 3);
        let text = pruefen(&gedreht, None);
        assert!(text.contains("älteren Version"), "{text}");
        assert!(!pruefen(&gedreht, Some(true)).contains("älteren Version"));
        let aufrecht = tiff("l1.tif", 1);
        assert!(!pruefen(&aufrecht, None).contains("älteren Version"));
        let _ = fs::remove_dir_all(&dir);
    }
}
