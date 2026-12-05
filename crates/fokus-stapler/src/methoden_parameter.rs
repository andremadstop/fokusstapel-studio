//! Bedienschnittstelle der Methoden: Methode mit Radius und Glättung.
//!
//! Methode, Radius und Glättung der App gehen nur über diese Schnittstelle an die Engine.
//! Welche internen Verfahren und Parameter dahinterstehen, entscheidet allein dieses
//! Modul. Für Bildleser, ausgerichtete Quellen der Retusche, Ausgabe und Befund nutzt
//! der Kern weitere öffentliche Teile der Engine.
//!
//! # Abbildung der Regler
//!
//! Ausrichten (Verschiebung, Drehung, Maßstab) ist für alle Methoden dieselbe Stufe der
//! Pipeline und wird über `Optionen::ausrichten` der Basis geschaltet, nicht hier.
//!
//! **Gewichtet** (`Verfahren::Gewichtet`, `fusion_gewichtet`): Radius = Halbbreite des
//! Fensters der Kontrastmessung in Pixeln (`Parameter::fenster_radius`), Glättung =
//! Halbbreite des Boxfilters auf den Gewichten (`Parameter::glaettung`), vor der Mischung
//! im Pyramidenraum. Direkte Abbildung, weil das Verfahren genau diese beiden Größen hat.
//!
//! **Tiefenkarte** (`Verfahren::Tiefenkarte`, `fusion_tiefenkarte`): Radius = Halbbreite
//! des Fensters der Schärfemessung, Glättung = Halbbreite des zuverlässigkeitsgewichteten
//! Medians auf der Tiefenkarte. Ebenfalls direkt.
//!
//! **Pyramide** (`Verfahren::Pyramide`, `fusion_pyramide`, Laplace-Pyramide):
//! - Radius → `tiefe_radius` = round(Radius · 15 / 8). `tiefe_radius` ist die Umgebung
//!   der Feinband-Entscheidung (Regionsfenster im Viertelraster und Medianfenster der
//!   groben Indexkarte). Der Faktor sorgt dafür, dass der Standard Radius 8 den
//!   Standardwert 15 der Pyramide ergibt; Radius 64 ergibt 120 (Grenze 127).
//! - Glättung → `alpha`, die Ähnlichkeitsschwelle, ab der zwei Quellen im Detailband
//!   gemischt statt hart gewählt werden (Burt/Kolczynski): kleineres alpha = breitere
//!   Mischung. Stückweise linear: Glättung 0 → 0,95 (fast nur harte Wahl),
//!   Glättung 4 → 0,75 (Standard), Glättung 20 → 0,05.
//!
//! So ergibt die Werkseinstellung (Pyramide, 8, 4) genau die Standardparameter der
//! Pyramide (`tiefe_radius` 15, `alpha` 0,75); die Abbildung selbst verändert das
//! Verfahren nicht.
//!
//! # Werkseinstellung je Methode ([`MethodenParameter::werkseinstellung`])
//!
//! `Default` ist Pyramide 8/4. Wechselt der Benutzer in der Oberfläche die Methode, setzt
//! sie Radius und Glättung auf die Werkseinstellung dieser Methode, solange er die Regler
//! in der Sitzung nicht selbst verstellt hat; die Kommandozeile `stapeln` nimmt sie ohne
//! `--radius`/`--glaettung`.
//!
//! - **Gewichtet 16/10:** Mit dem größeren Fenster und der stärkeren Glättung der Gewichte
//!   bleibt weniger Lichthof (heller Schleier neben kontrastreichen Kanten) im Grund; die
//!   Schärfe sinkt dabei nur wenig.
//! - **Tiefenkarte 8/4:** Die Tiefenkarte hängt kaum von Radius und Glättung ab; größere
//!   Werte kosten nur Schärfe.
//! - **Pyramide 8/4:** die Standardparameter des Verfahrens.
use crate::{pipeline::Optionen, StaplerFehler};
use serde::{Deserialize, Serialize};

/// Stapelmethode der Oberfläche.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Methode {
    /// Mischung aller Bilder, Gewicht = lokaler Kontrast (über eine Laplace-Pyramide).
    #[serde(rename = "gewichtet")]
    Gewichtet,
    /// Tiefenkarte: je Pixel das schärfste Bild, Karte geglättet.
    #[serde(rename = "tiefenkarte")]
    Tiefenkarte,
    /// Laplace-Pyramide: feinste Details aus allen Bildern.
    #[default]
    #[serde(rename = "pyramide")]
    Pyramide,
}

/// Die drei Regler der Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodenParameter {
    pub methode: Methode,
    /// 1 bis 64.
    pub radius: u32,
    /// 0 bis 20.
    pub glaettung: u32,
}

impl Default for MethodenParameter {
    fn default() -> Self {
        Self {
            methode: Methode::Pyramide,
            radius: 8,
            glaettung: 4,
        }
    }
}

impl MethodenParameter {
    pub const RADIUS: std::ops::RangeInclusive<u32> = 1..=64;
    pub const GLAETTUNG: std::ops::RangeInclusive<u32> = 0..=20;

    /// Werkseinstellung je Methode (Begründung im Modulkommentar):
    /// Gewichtet 16/10, Tiefenkarte 8/4, Pyramide 8/4. `Default` ist Pyramide 8/4.
    pub fn werkseinstellung(methode: Methode) -> Self {
        let (radius, glaettung) = match methode {
            Methode::Gewichtet => (16, 10),
            Methode::Tiefenkarte | Methode::Pyramide => (8, 4),
        };
        Self {
            methode,
            radius,
            glaettung,
        }
    }

    /// Prüft die Wertebereiche.
    ///
    /// # Errors
    /// `StaplerFehler::Eingabe`, wenn Radius oder Glättung außerhalb liegen.
    pub fn pruefen(&self) -> Result<(), StaplerFehler> {
        if !Self::RADIUS.contains(&self.radius) || !Self::GLAETTUNG.contains(&self.glaettung) {
            return Err(StaplerFehler::Eingabe(
                "Radius muss zwischen 1 und 64, Glättung zwischen 0 und 20 liegen".into(),
            ));
        }
        Ok(())
    }
}

/// Regionsradius der Pyramide (siehe Modulkommentar).
fn pyramide_tiefe_radius(radius: u32) -> usize {
    (radius as usize * 15 + 4) / 8
}
/// Mischschwelle alpha der Pyramide (siehe Modulkommentar).
fn pyramide_alpha(glaettung: u32) -> f64 {
    let g = f64::from(glaettung);
    if g <= 4.0 {
        0.95 - 0.05 * g
    } else {
        0.75 - (g - 4.0) * 0.7 / 16.0
    }
}

/// Übersetzt die Regler in Engine-Optionen. `basis` liefert Ausgabe, Speicher, Threads
/// und `ausrichten`.
///
/// # Errors
/// `StaplerFehler::Eingabe` bei ungültigen Reglern.
pub fn optionen(basis: &Optionen, p: &MethodenParameter) -> Result<Optionen, StaplerFehler> {
    p.pruefen()?;
    let mut o = basis.clone();
    match p.methode {
        Methode::Pyramide => {
            o.verfahren = crate::Verfahren::Pyramide;
            o.parameter.tiefe_radius = pyramide_tiefe_radius(p.radius);
            o.parameter.alpha = pyramide_alpha(p.glaettung);
        }
        Methode::Gewichtet | Methode::Tiefenkarte => {
            o.verfahren = if p.methode == Methode::Gewichtet {
                crate::Verfahren::Gewichtet
            } else {
                crate::Verfahren::Tiefenkarte
            };
            o.parameter.fenster_radius = p.radius as usize;
            o.parameter.glaettung = p.glaettung as usize;
        }
    }
    o.pruefen()?;
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn werkseinstellung_ergibt_standardparameter_der_pyramide() {
        let o = optionen(&Optionen::default(), &MethodenParameter::default()).unwrap();
        assert_eq!(o.verfahren, crate::Verfahren::Pyramide);
        assert_eq!(o.parameter, crate::Parameter::default());
        // Vollständiger Vergleich mit einer Basis abseits der Standardwerte: Außer
        // Verfahren und Parametern reicht die Abbildung alles unverändert durch. Damit
        // ist die Werkseinstellung dieselbe Optionsmenge wie die Pyramide mit
        // Standardparametern; die Bildgleichheit folgt daraus, weil `stapeln`
        // deterministisch ist.
        let basis = Optionen {
            ausrichten: false,
            speicher_mb: 777,
            threads: 3,
            eingabe_linear: true,
            kachel_kante: 96,
            verfahren: crate::Verfahren::Gewichtet,
            ..Optionen::default()
        };
        let c = optionen(&basis, &MethodenParameter::default()).unwrap();
        let erwartet = Optionen {
            verfahren: crate::Verfahren::Pyramide,
            parameter: crate::Parameter::default(),
            ..basis
        };
        assert_eq!(
            serde_json::to_value(&c).unwrap(),
            serde_json::to_value(&erwartet).unwrap()
        );
    }
    #[test]
    fn pyramiden_abbildung_bleibt_im_gueltigen_bereich_und_monoton() {
        for r in MethodenParameter::RADIUS {
            assert!(pyramide_tiefe_radius(r) <= 127);
        }
        assert_eq!(pyramide_tiefe_radius(1), 2);
        assert_eq!(pyramide_tiefe_radius(64), 120);
        let mut alt = 1.0;
        for g in MethodenParameter::GLAETTUNG {
            let a = pyramide_alpha(g);
            assert!((0.0..1.0).contains(&a) && a < alt, "{g}: {a}");
            alt = a;
        }
        assert_eq!(pyramide_alpha(4), 0.75);
    }
    #[test]
    fn gewichtet_und_tiefenkarte_uebernehmen_radius_und_glaettung_direkt() {
        for (m, v) in [
            (Methode::Gewichtet, crate::Verfahren::Gewichtet),
            (Methode::Tiefenkarte, crate::Verfahren::Tiefenkarte),
        ] {
            let p = MethodenParameter {
                methode: m,
                radius: 12,
                glaettung: 0,
            };
            let o = optionen(&Optionen::default(), &p).unwrap();
            assert_eq!(o.verfahren, v);
            assert_eq!((o.parameter.fenster_radius, o.parameter.glaettung), (12, 0));
            assert_eq!(o.parameter.tiefe_radius, 15);
        }
    }
    #[test]
    fn werkseinstellung_je_methode() {
        assert_eq!(
            MethodenParameter::werkseinstellung(Methode::Pyramide),
            MethodenParameter::default()
        );
        for m in [Methode::Gewichtet, Methode::Tiefenkarte, Methode::Pyramide] {
            let p = MethodenParameter::werkseinstellung(m);
            assert_eq!(p.methode, m);
            p.pruefen().unwrap();
            optionen(&Optionen::default(), &p).unwrap();
        }
        let a = MethodenParameter::werkseinstellung(Methode::Gewichtet);
        assert_eq!((a.radius, a.glaettung), (16, 10));
        let b = MethodenParameter::werkseinstellung(Methode::Tiefenkarte);
        assert_eq!((b.radius, b.glaettung), (8, 4));
    }
    #[test]
    fn ausrichten_kommt_aus_der_basis() {
        let basis = Optionen {
            ausrichten: false,
            ..Optionen::default()
        };
        for methode in [Methode::Gewichtet, Methode::Tiefenkarte, Methode::Pyramide] {
            let p = MethodenParameter {
                methode,
                ..MethodenParameter::default()
            };
            assert!(!optionen(&basis, &p).unwrap().ausrichten);
        }
    }
}
