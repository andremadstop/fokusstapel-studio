//! Zeitprotokoll für Leistungsmessungen an echten Bildern.
//!
//! Aus, solange die Umgebungsvariable `FOKUSSTAPEL_PROTOKOLL` fehlt oder leer ist. Ist sie
//! gesetzt, schreibt die App je Hintergrundauftrag, Texturupload und langsamem Bild eine
//! Zeile mit Zeitstempel (Sekunden seit Programmstart) auf stderr. Die Zeilen sind zum
//! Auswerten gedacht (`grep`), nicht für Benutzer; sie enthalten nur Dateinamen, keine Pfade.
use std::{
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};

/// Ein Bild der Oberfläche, das länger braucht, wird protokolliert (60 Hz ≈ 17 ms).
pub const LANGSAMES_BILD: Duration = Duration::from_millis(34);

fn beginn() -> Instant {
    static BEGINN: OnceLock<Instant> = OnceLock::new();
    *BEGINN.get_or_init(Instant::now)
}

/// Protokoll eingeschaltet?
#[must_use]
pub fn an() -> bool {
    static AN: OnceLock<bool> = OnceLock::new();
    *AN.get_or_init(|| {
        // Startzeit beim ersten Blick festhalten, damit Zeitstempel ab Programmstart zählen.
        let _ = beginn();
        std::env::var_os("FOKUSSTAPEL_PROTOKOLL").is_some_and(|v| !v.is_empty())
    })
}

/// Schreibt eine Zeile, wenn das Protokoll an ist.
pub fn zeile(text: impl FnOnce() -> String) {
    if an() {
        eprintln!("[{:9.3} s] {}", beginn().elapsed().as_secs_f64(), text());
    }
}

/// Nur der Dateiname, damit das Protokoll keine Ordnernamen trägt.
#[must_use]
pub fn name(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Millisekunden mit einer Nachkommastelle.
#[must_use]
pub fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}
