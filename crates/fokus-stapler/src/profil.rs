//! Versioniertes Profil; unbekannte Lineal-Felder bleiben beim Schreiben erhalten.
use crate::{geometrie::Aehnlichkeit, StaplerFehler};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verzeichnung {
    /// Brown-Modell: x_d = x_u * (1 + k1*r² + k2*r⁴), normiert auf lange Bildkante.
    pub k1: f64,
    pub k2: f64,
    pub bildmitte: [f64; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profil {
    pub version: u32,
    #[serde(default)]
    pub massstab_je_schritt: Vec<f64>,
    #[serde(default)]
    pub verschiebung_je_schritt: Vec<[f64; 2]>,
    #[serde(default)]
    pub verzeichnung_je_schritt: Vec<Verzeichnung>,
    #[serde(default)]
    pub bildmasse: Option<[usize; 2]>,
    #[serde(default)]
    pub startschritt: Option<u32>,
    #[serde(default)]
    pub inkrement: Option<u8>,
    #[serde(flatten)]
    pub zusatz: BTreeMap<String, serde_json::Value>,
}
impl Profil {
    pub fn lesen(path: &Path) -> Result<Vec<Self>, StaplerFehler> {
        let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        let profiles: Vec<Self> = if value.is_array() {
            serde_json::from_value(value)?
        } else {
            vec![serde_json::from_value(value)?]
        };
        if profiles.is_empty() {
            return Err(fehler("Leere Profilliste"));
        }
        for p in &profiles {
            p.pruefen()?;
        }
        Ok(profiles)
    }
    pub fn pruefen(&self) -> Result<(), StaplerFehler> {
        if !(1..=2).contains(&self.version) {
            return Err(fehler("Unbekannte Profilversion"));
        }
        let n = self.massstab_je_schritt.len();
        if self.version == 2
            && (n < 2
                || self.verschiebung_je_schritt.len() != n
                || self.verzeichnung_je_schritt.len() != n
                || self.bildmasse.is_none_or(|v| v[0] < 16 || v[1] < 16)
                || self.startschritt.is_none()
                || self.inkrement.is_none_or(|v| v == 0))
        {
            return Err(fehler("Unvollständiges Geometrieprofil"));
        }
        if self
            .massstab_je_schritt
            .iter()
            .any(|s| !s.is_finite() || *s <= 0.0)
            || self
                .verschiebung_je_schritt
                .iter()
                .flatten()
                .any(|v| !v.is_finite())
            || self.verzeichnung_je_schritt.iter().any(|v| {
                !v.k1.is_finite() || !v.k2.is_finite() || v.bildmitte.iter().any(|x| !x.is_finite())
            })
        {
            return Err(fehler("Nicht endliche oder ungültige Profilwerte"));
        }
        Ok(())
    }
    /// Verschiebungen (volle Auflösung, Maßstab je Schritt, keine Drehung) in eine
    /// durch Halbieren entstandene Ausrichtungsansicht umrechnen, siehe
    /// [`Aehnlichkeit::auf_vorschau`] und [`crate::geometrie::vorschau_versatz`].
    pub fn auf_vorschau(&mut self, faktor: f64, versatz: [f64; 2]) {
        for (t, s) in self
            .verschiebung_je_schritt
            .iter_mut()
            .zip(self.massstab_je_schritt.iter())
        {
            let a = Aehnlichkeit {
                a: *s,
                b: 0.0,
                tx: t[0],
                ty: t[1],
            }
            .auf_vorschau(faktor, versatz);
            *t = [a.tx, a.ty];
        }
    }
    /// Indizes sind Aufnahmen ab startschritt, keine Einheiten des Inkrementreglers.
    pub fn transformation(&self, index: usize) -> Result<Aehnlichkeit, StaplerFehler> {
        self.pruefen()?;
        let s = *self
            .massstab_je_schritt
            .get(index)
            .ok_or_else(|| fehler("Schritt außerhalb der Kalibrierung; keine Extrapolation"))?;
        let t = self.verschiebung_je_schritt.get(index).ok_or_else(|| {
            fehler("Linealprofil enthält keine Geometrie; Punktraster erforderlich")
        })?;
        Ok(Aehnlichkeit {
            a: s,
            b: 0.0,
            tx: t[0],
            ty: t[1],
        })
    }
}
pub(crate) fn fehler(text: &str) -> StaplerFehler {
    StaplerFehler::Eingabe(text.into())
}
