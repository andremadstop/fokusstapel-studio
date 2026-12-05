//! Stufen der Meldungen: Hinweis, Warnung, Halt, je mit Symbol und Wort. Die App meldet
//! über die Meldungszeile mit diesen drei Stufen.

/// Drei Stufen. Reihenfolge = Wichtigkeit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stufe {
    /// Information mit möglicher Handlung.
    Hinweis,
    /// Ergebnis gefährdet, die Arbeit kann weiter.
    Warnung,
    /// Arbeit steht, Handgriff nötig.
    Halt,
}

impl Stufe {
    /// Symbol **und** Wort (nie nur Farbe).
    #[must_use]
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Hinweis => "ℹ",
            Self::Warnung => "⚠",
            Self::Halt => "⛔",
        }
    }
    #[must_use]
    pub fn wort(self) -> &'static str {
        match self {
            Self::Hinweis => "Hinweis",
            Self::Warnung => "Warnung",
            Self::Halt => "Halt",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn bf_05_stufe_hat_symbol_und_wort() {
        for s in [Stufe::Hinweis, Stufe::Warnung, Stufe::Halt] {
            assert!(!s.symbol().is_empty() && !s.wort().is_empty());
        }
        let symbole: HashSet<_> = [Stufe::Hinweis, Stufe::Warnung, Stufe::Halt]
            .iter()
            .map(|s| s.symbol())
            .collect();
        assert_eq!(symbole.len(), 3, "Stufen auch ohne Farbe unterscheidbar");
    }
}
