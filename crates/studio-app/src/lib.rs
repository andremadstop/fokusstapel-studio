//! Fenster von fokusstapel-studio. Eine Datei je Bereich:
//! - [`app`]: Rahmen, Menü, Tastatur, Panels anordnen, Zustand.
//! - [`quellen`]: Quellbildliste links.
//! - [`bild`]: Bildansicht Mitte (Zoom, Ziehen, Lupe, Vorher/Nachher).
//! - [`einstellungen`]: Einstellungen rechts, Rendern.
//! - [`ausgaben`]: Ausgabeliste unten.
//! - [`retusche`]: Retusche-Pinsel (Quelle wählen, malen, Rückgängig/Wiederholen, Sichern).
//! - [`stapel`]: Stapelverarbeitung (Ansicht mit Warteschlange) und Kommandozeile `stapeln`.
//!
//! Hilfsmodule: [`arbeiter`] (Hintergrundarbeit), [`texturen`] (Miniaturen und Kacheln),
//! [`ordnerwahl`] (Ordnerdialog in der Mitte), [`vorlieben`] (Zuletzt-Liste), [`protokoll`]
//! (Zeitprotokoll für Leistungsmessungen), [`texte`] (Textkatalog Deutsch/Englisch).
#![forbid(unsafe_code)]

pub mod app;
pub mod arbeiter;
pub mod ausgaben;
pub mod bild;
pub mod einstellungen;
pub mod ordnerwahl;
pub mod protokoll;
pub mod quellen;
pub mod retusche;
pub mod stapel;
pub mod texte;
pub mod texturen;
pub mod vorlieben;

#[cfg(test)]
mod tests;
