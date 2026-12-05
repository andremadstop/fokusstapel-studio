#![forbid(unsafe_code)]
//! Eine Textquelle für Formate, Sprache, Glossar und Meldungsstufen.
//!
//! - [`format`]: Zahlen, Einheiten, Dauern, Uhrzeiten (TXT-09).
//! - [`alarm`]: Stufen der Meldungen (Hinweis, Warnung, Halt).
//! - [`sprache`]: Sprache der Oberfläche (Deutsch, Englisch) und sprachgerechte Zahlen.
//! - [`glossar`]: feste Fachbegriffe der Oberfläche.
pub mod alarm;
pub mod format;
pub mod glossar;
pub mod sprache;

pub use alarm::Stufe;
pub use format::*;
pub use sprache::{
    fmt_einheit_in, fmt_prozent_in, fmt_zahl_in, sprache_aus, sprache_aus_umgebung, Sprache,
};
