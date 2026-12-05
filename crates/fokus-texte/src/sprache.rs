//! Sprache der Oberfläche (Deutsch oder Englisch) und sprachgerechte Zahlen.
//!
//! Deutsch ist Standard. Die Wahl beim ersten Start folgt der Umgebung (POSIX-Reihenfolge
//! `LC_ALL`, `LC_MESSAGES`, `LANG`; der erste nicht leere Wert zählt): `de…`, `C`, `C.…`,
//! `POSIX` oder nichts gesetzt ergibt Deutsch, jede andere Sprache Englisch.
//!
//! Zahlen: Deutsch mit Dezimalkomma, Englisch mit Dezimalpunkt. Tausendertrenner und
//! Abstand zur Einheit bleiben in beiden Sprachen das schmale geschützte Leerzeichen
//! (U+202F, SI-Schreibweise), damit Spalten und Schnappschüsse gleich breit bleiben.
use crate::{fmt_zahl, Stufe, SCHMAL};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;

/// Sprache der Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sprache {
    /// Deutsch (Standard).
    #[default]
    De,
    /// Englisch.
    En,
}

impl Sprache {
    /// Alle Sprachen in Menüreihenfolge.
    pub const ALLE: [Sprache; 2] = [Sprache::De, Sprache::En];

    /// Name der Sprache in ihr selbst („Deutsch“, „English“), wie im Sprachmenü üblich.
    #[must_use]
    pub fn eigenname(self) -> &'static str {
        match self {
            Self::De => "Deutsch",
            Self::En => "English",
        }
    }

    /// Kürzel nach ISO 639-1.
    #[must_use]
    pub fn kuerzel(self) -> &'static str {
        match self {
            Self::De => "de",
            Self::En => "en",
        }
    }
}

/// Sprache aus den Werten von `LC_ALL`, `LC_MESSAGES` und `LANG` (in dieser Reihenfolge,
/// der erste nicht leere zählt). Rein, damit Tests nicht an der Umgebung hängen.
#[must_use]
pub fn sprache_aus(
    lc_all: Option<&OsStr>,
    lc_messages: Option<&OsStr>,
    lang: Option<&OsStr>,
) -> Sprache {
    let Some(wert) = [lc_all, lc_messages, lang]
        .into_iter()
        .flatten()
        .find(|w| !w.is_empty())
    else {
        return Sprache::De;
    };
    let wert = wert.to_string_lossy();
    let sprache = wert
        .split(['_', '.', '@', '-'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match sprache.as_str() {
        "de" | "c" | "posix" | "" => Sprache::De,
        _ => Sprache::En,
    }
}

/// Sprache aus der Umgebung dieses Prozesses.
#[must_use]
pub fn sprache_aus_umgebung() -> Sprache {
    let lesen = std::env::var_os;
    sprache_aus(
        lesen("LC_ALL").as_deref(),
        lesen("LC_MESSAGES").as_deref(),
        lesen("LANG").as_deref(),
    )
}

/// Wie [`fmt_zahl`], im Englischen mit Dezimalpunkt: `12.5, 1` → „12,5“ / „12.5“.
#[must_use]
pub fn fmt_zahl_in(sprache: Sprache, wert: f64, nachkomma: usize) -> String {
    let text = fmt_zahl(wert, nachkomma);
    match sprache {
        Sprache::De => text,
        Sprache::En => text.replace(',', "."),
    }
}

/// Wie [`crate::fmt_einheit`] in der gewählten Sprache.
#[must_use]
pub fn fmt_einheit_in(sprache: Sprache, wert: f64, nachkomma: usize, einheit: &str) -> String {
    format!("{}{SCHMAL}{einheit}", fmt_zahl_in(sprache, wert, nachkomma))
}

/// Wie [`crate::fmt_prozent`] in der gewählten Sprache (Anteil 0…1).
#[must_use]
pub fn fmt_prozent_in(sprache: Sprache, anteil: f64, nachkomma: usize) -> String {
    fmt_einheit_in(sprache, anteil * 100.0, nachkomma, "%")
}

impl Stufe {
    /// Wort der Stufe in der gewählten Sprache (Deutsch wie [`Stufe::wort`]).
    #[must_use]
    pub fn wort_in(self, sprache: Sprache) -> &'static str {
        match (sprache, self) {
            (Sprache::De, _) => self.wort(),
            (Sprache::En, Self::Hinweis) => "Note",
            (Sprache::En, Self::Warnung) => "Warning",
            (Sprache::En, Self::Halt) => "Stop",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(w: &str) -> Option<&OsStr> {
        [OsStr::new(w)].into_iter().next()
    }

    #[test]
    fn umgebung_deutsch_ist_standard() {
        assert_eq!(sprache_aus(None, None, None), Sprache::De);
        assert_eq!(sprache_aus(None, None, s("de_DE.UTF-8")), Sprache::De);
        assert_eq!(sprache_aus(None, None, s("de_AT")), Sprache::De);
        assert_eq!(sprache_aus(None, None, s("C")), Sprache::De);
        assert_eq!(sprache_aus(None, None, s("C.UTF-8")), Sprache::De);
        assert_eq!(sprache_aus(None, None, s("POSIX")), Sprache::De);
        assert_eq!(sprache_aus(s(""), s(""), s("")), Sprache::De);
    }

    #[test]
    fn umgebung_andere_sprache_ist_englisch() {
        assert_eq!(sprache_aus(None, None, s("en_US.UTF-8")), Sprache::En);
        assert_eq!(sprache_aus(None, None, s("fr_FR.UTF-8")), Sprache::En);
        assert_eq!(sprache_aus(None, None, s("ja_JP")), Sprache::En);
    }

    #[test]
    fn umgebung_reihenfolge_lc_all_vor_lc_messages_vor_lang() {
        assert_eq!(
            sprache_aus(s("en_GB.UTF-8"), s("de_DE"), s("de_DE")),
            Sprache::En
        );
        assert_eq!(sprache_aus(None, s("de_DE.UTF-8"), s("en_US")), Sprache::De);
        // Leer zählt als nicht gesetzt.
        assert_eq!(sprache_aus(s(""), s("en_US"), s("de_DE")), Sprache::En);
    }

    #[test]
    fn zahlen_sprachgerecht() {
        assert_eq!(fmt_zahl_in(Sprache::De, 12.5, 1), "12,5");
        assert_eq!(fmt_zahl_in(Sprache::En, 12.5, 1), "12.5");
        assert_eq!(fmt_zahl_in(Sprache::En, 1234.56, 1), "1\u{202F}234.6");
        assert_eq!(fmt_prozent_in(Sprache::De, 0.125, 1), "12,5\u{202F}%");
        assert_eq!(fmt_prozent_in(Sprache::En, 0.125, 1), "12.5\u{202F}%");
        assert_eq!(fmt_einheit_in(Sprache::En, 52.0, 1, "s"), "52.0\u{202F}s");
    }

    #[test]
    fn stufenwort_in_beiden_sprachen() {
        for st in [Stufe::Hinweis, Stufe::Warnung, Stufe::Halt] {
            assert_eq!(st.wort_in(Sprache::De), st.wort());
            assert_ne!(st.wort_in(Sprache::En), "");
            assert_ne!(st.wort_in(Sprache::En), st.wort());
        }
    }

    #[test]
    fn serde_kuerzel() {
        assert_eq!(Sprache::En.kuerzel(), "en");
        assert_eq!(Sprache::De.eigenname(), "Deutsch");
    }
}
