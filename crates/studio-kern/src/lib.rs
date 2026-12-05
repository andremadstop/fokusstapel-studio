//! Kern von fokusstapel-studio: alles außer der Oberfläche.
//!
//! Zuständigkeit je Modul (eine Datei je Bereich):
//! - [`sitzung`]: Quellordner öffnen, Quellbilder, Haken, Einstellungen, Ausgabeliste, speichern/laden.
//! - [`vorschau`]: Miniaturen und Schärfewert je Quellbild.
//! - [`render`]: Rendern im Hintergrund mit Fortschritt und Abbruch.
//! - [`export`]: Speichern als TIFF/PNG/JPEG mit EXIF.
//! - [`retusche`]: Pinsel „aus Quelle kopieren“ mit Rückgängig.
//! - [`batch`]: Warteschlange mehrerer Reihen, automatisches Teilen.
#![forbid(unsafe_code)]

pub mod batch;
pub mod export;
pub mod render;
pub mod retusche;
pub mod sitzung;
pub mod vorschau;

pub use fokus_stapler::methoden_parameter::{Methode, MethodenParameter};

/// Fehler des Kerns, als Klartext für die Oberfläche.
#[derive(Debug)]
pub enum KernFehler {
    /// Eingabe des Benutzers prüfen (Text sagt, was).
    Eingabe(String),
    /// Datei oder Ordner nicht lesbar/schreibbar.
    Datei(std::io::Error),
    /// Fehler der Stapel-Engine.
    Stapler(fokus_stapler::StaplerFehler),
    /// Vom Benutzer abgebrochen.
    Abgebrochen,
    /// Teil ist noch nicht gebaut.
    NochNichtGebaut(&'static str),
}

impl std::fmt::Display for KernFehler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Eingabe(s) => write!(f, "{s}"),
            Self::Datei(e) => match fokus_stapler::datentraeger_voll(e) {
                Some(text) => write!(f, "{text}"),
                None => write!(f, "Dateizugriff nicht möglich: {e}"),
            },
            Self::Stapler(e) => write!(f, "{e}"),
            Self::Abgebrochen => write!(f, "Abgebrochen"),
            Self::NochNichtGebaut(s) => write!(f, "{s} ist noch nicht gebaut"),
        }
    }
}
impl std::error::Error for KernFehler {}
impl From<std::io::Error> for KernFehler {
    fn from(e: std::io::Error) -> Self {
        Self::Datei(e)
    }
}
impl From<fokus_stapler::StaplerFehler> for KernFehler {
    fn from(e: fokus_stapler::StaplerFehler) -> Self {
        Self::Stapler(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voller_datentraeger_wird_verstaendlich_gemeldet() {
        let text =
            KernFehler::Datei(std::io::Error::from(std::io::ErrorKind::StorageFull)).to_string();
        assert!(
            text.contains("Datenträger") && text.contains("Was tun"),
            "{text}"
        );
    }
}
