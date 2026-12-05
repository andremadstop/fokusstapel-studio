//! Fachbegriffe der Oberfläche.
//!
//! Die Liste dokumentiert den heutigen Gebrauch und die Synonyme, die in Texten nicht
//! vorkommen sollen (etwa „Reihe“ gegen „Serie“). Die Tests in [`tests`] sichern, dass
//! die Liste selbst widerspruchsfrei ist.

/// Ein Begriff mit Erklärung und bekannten Synonymen, die in Texten nicht vorkommen sollen.
#[derive(Clone, Copy, Debug)]
pub struct Begriff {
    pub wort: &'static str,
    pub bedeutung: &'static str,
    pub synonyme: &'static [&'static str],
}

pub const REIHE: &str = "Reihe";
pub const QUELLBILD: &str = "Quellbild";
pub const ERGEBNIS: &str = "Ergebnis";
pub const METHODE: &str = "Methode";
pub const ARBEITSORDNER: &str = "Arbeitsordner";
pub const RETUSCHE: &str = "Retusche";

/// Heutiger Bestand; „synonyme“ sind Kandidaten für das Verbotsverzeichnis.
pub const BEGRIFFE: &[Begriff] = &[
    Begriff {
        wort: REIHE,
        bedeutung: "Die Aufnahmen eines Motivs mit von Bild zu Bild verschobener Schärfeebene.",
        synonyme: &["Serie", "Stack"],
    },
    Begriff {
        wort: QUELLBILD,
        bedeutung: "Eine einzelne Aufnahme der Reihe; wird nur gelesen, nie verändert.",
        synonyme: &["Einzelbild", "Frame"],
    },
    Begriff {
        wort: ERGEBNIS,
        bedeutung: "Ein aus der Reihe gerechnetes, von vorn bis hinten scharfes Bild.",
        synonyme: &["Stapelbild", "Output"],
    },
    Begriff {
        wort: METHODE,
        bedeutung: "Das Verfahren des Verschmelzens: Gewichtet, Tiefenkarte oder Pyramide.",
        synonyme: &["Modus", "Algorithmus"],
    },
    Begriff {
        wort: ARBEITSORDNER,
        bedeutung: "Der Ordner `.fokusstapel-studio` neben den Quellbildern mit Ergebnissen und Zwischenständen.",
        synonyme: &["Projektordner", "Cache"],
    },
    Begriff {
        wort: RETUSCHE,
        bedeutung: "Stellen eines Ergebnisses mit dem Pinsel aus einem Quellbild übernehmen.",
        synonyme: &["Nachbearbeitung"],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_01_kein_begriff_ist_synonym_eines_anderen() {
        for b in BEGRIFFE {
            for s in b.synonyme {
                assert!(
                    BEGRIFFE.iter().all(|a| a.wort != *s),
                    "{s} ist zugleich Begriff und Synonym"
                );
            }
            assert_ne!(b.bedeutung, "");
        }
    }
}
