//! Gerätefreie RAW-Entwicklung. RGB bleibt bis zur Ausgabe linear und unbeschnitten.
//!
//! Messwerte in den Kommentaren beziehen sich auf die Reihen 1–3 aus `docs/measurements.md`.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod atomar;
pub mod ausgabe;
pub mod befund;
pub mod farbe;
pub mod fusion_gewichtet;
pub mod fusion_pyramide;
pub mod fusion_tiefe;
pub mod fusion_tiefenkarte;
mod kachelung;
pub mod kombination;
pub mod methoden_parameter;
pub mod pipeline;
pub mod pyramide;
pub mod tiefe;
pub use pipeline::{
    stapeln, Befund, Fortschritt, Geometrie, Laufzeit, Optionen, Parameter, Reihe, Stapelergebnis,
    Stufe, Verfahren,
};
pub mod geometrie;
mod messung;
pub mod metadaten;
mod numerik;
pub mod profil;
pub mod punktraster;
pub mod reihe;
pub mod roh;

use std::{fmt, io};

pub use ausgabe::{schreiben, Ausgabe, Tonwert};
pub use befund::RohBefund;
pub use metadaten::Exif;
pub use roh::{befund, clipping_im_motiv, entwickeln, exif};

#[derive(Debug, Clone)]
pub struct Bild {
    pub breite: usize,
    pub hoehe: usize,
    /// Lineares sRGB mit D65; negative und über 1 liegende Werte bleiben erhalten.
    pub rgb: Vec<[f32; 3]>,
}

impl Bild {
    pub fn pruefen(&self) -> Result<(), StaplerFehler> {
        if self.breite == 0
            || self.hoehe == 0
            || self.breite.checked_mul(self.hoehe) != Some(self.rgb.len())
            || self.rgb.iter().flatten().any(|v| !v.is_finite())
        {
            return Err(StaplerFehler::Eingabe(
                "Ungültige Bildmaße oder nicht endliche Farbwerte".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum StaplerFehler {
    Eingabe(String),
    Roh(rawler::RawlerError),
    Tiff(tiff::TiffError),
    Datei(io::Error),
    Json(serde_json::Error),
    DekoderAbbruch,
    Abgebrochen,
    Speicher(String),
}

impl fmt::Display for StaplerFehler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Abgebrochen => write!(f, "Stapeln abgebrochen; Arbeitsdateien bleiben erhalten"),
            Self::Speicher(s) => write!(f, "Speicherbudget prüfen: {s}"),
            Self::Eingabe(s) => write!(f, "Eingabe prüfen: {s}"),
            Self::Roh(e) => write!(f, "RAW-Datei konnte nicht entwickelt werden: {e}"),
            Self::Tiff(tiff::TiffError::IoError(e)) if datentraeger_voll(e).is_some() => {
                write!(f, "{}", datentraeger_voll(e).unwrap_or_default())
            }
            Self::Tiff(e) => write!(f, "TIFF konnte nicht verarbeitet werden: {e}"),
            Self::Datei(e) if datentraeger_voll(e).is_some() => {
                write!(f, "{}", datentraeger_voll(e).unwrap_or_default())
            }
            Self::Datei(e) => write!(f, "Dateizugriff nicht möglich: {e}"),
            Self::Json(e) => write!(f, "JSON konnte nicht geschrieben werden: {e}"),
            Self::DekoderAbbruch => write!(
                f,
                "RAW-Dekoder hat abgebrochen; Dateiformat und Integrität prüfen"
            ),
        }
    }
}
impl std::error::Error for StaplerFehler {}

/// Verständliche Meldung, wenn ein Schreibfehler vom vollen Datenträger kommt
/// (`ENOSPC`, `EDQUOT`) oder eine Datei die Größengrenze überschreitet (`EFBIG`); sonst
/// `None`. Arbeitsdateien und halbe Ergebnisse räumen die Aufrufer selbst weg.
#[must_use]
pub fn datentraeger_voll(e: &io::Error) -> Option<String> {
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Some(format!(
            "Datenträger voll ({e}). Was tun: Platz schaffen und neu rendern; die Arbeitsdateien eines Laufs brauchen etwa Aufnahmen × Breite × Höhe × 12 Byte."
        )),
        io::ErrorKind::FileTooLarge => Some(format!(
            "Datei zu groß für den Datenträger ({e}). Was tun: einen Datenträger ohne Größengrenze für Dateien wählen (etwa nicht FAT32) und neu rendern."
        )),
        _ => None,
    }
}
impl From<io::Error> for StaplerFehler {
    fn from(e: io::Error) -> Self {
        Self::Datei(e)
    }
}
impl From<rawler::RawlerError> for StaplerFehler {
    fn from(e: rawler::RawlerError) -> Self {
        Self::Roh(e)
    }
}
impl From<tiff::TiffError> for StaplerFehler {
    fn from(e: tiff::TiffError) -> Self {
        Self::Tiff(e)
    }
}
impl From<serde_json::Error> for StaplerFehler {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voller_datentraeger_wird_verstaendlich_gemeldet() {
        for art in [io::ErrorKind::StorageFull, io::ErrorKind::FileTooLarge] {
            for f in [
                StaplerFehler::Datei(io::Error::from(art)),
                StaplerFehler::Tiff(tiff::TiffError::IoError(io::Error::from(art))),
            ] {
                let text = f.to_string();
                assert!(
                    text.contains("Datenträger") && text.contains("Was tun"),
                    "{art:?}: {text}"
                );
            }
        }
        // Andere Dateifehler bleiben wie bisher.
        let text = StaplerFehler::Datei(io::Error::from(io::ErrorKind::NotFound)).to_string();
        assert!(text.starts_with("Dateizugriff nicht möglich"), "{text}");
    }
}
