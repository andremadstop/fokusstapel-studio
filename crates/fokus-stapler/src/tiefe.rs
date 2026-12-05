//! Relative Fokustiefe. NaN bleibt unbekannt; keine erfundene Millimeterkalibrierung.
use crate::{atomar::TempDatei, Reihe, StaplerFehler};
use serde::Serialize;
use std::path::Path;
#[derive(Debug)]
pub struct Tiefenkarte {
    pub breite: usize,
    pub hoehe: usize,
    /// Nullbasierter interpolierter Quellindex, NaN = lokal nicht belegt.
    pub index: Vec<f32>,
    pub zuverlaessigkeit: Vec<f32>,
    pub quellen: usize,
}
#[derive(Debug, Serialize)]
pub struct Abdeckung {
    pub unbekannt_prozent: f64,
    pub indexspanne: Option<[f32; 2]>,
    /// Sichere Maxima am ersten/letzten Fokusbild; Hinweis auf fehlende Tiefe,
    /// kein Beweis: auch ein vollständig erfasstes Motiv kann dort scharf sein.
    pub randkontakt_prozent: f64,
}
impl Tiefenkarte {
    pub fn befund(&self) -> Abdeckung {
        let known: Vec<_> = self
            .index
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        Abdeckung {
            unbekannt_prozent: 100.0 * (self.index.len() - known.len()) as f64
                / self.index.len() as f64,
            indexspanne: if known.is_empty() {
                None
            } else {
                Some([
                    known.iter().copied().fold(f32::INFINITY, f32::min) + 1.0,
                    known.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 1.0,
                ])
            },
            randkontakt_prozent: if known.is_empty() {
                0.0
            } else {
                100.0
                    * known
                        .iter()
                        .filter(|v| **v <= 0.5 || **v >= self.quellen as f32 - 1.5)
                        .count() as f64
                    / known.len() as f64
            },
        }
    }
    pub fn codes(&self) -> Vec<u16> {
        self.index
            .iter()
            .map(|v| {
                if !v.is_finite() {
                    0
                } else if self.quellen == 1 {
                    1
                } else {
                    1 + (v.clamp(0.0, (self.quellen - 1) as f32) / (self.quellen - 1) as f32
                        * 65534.0)
                        .round() as u16
                }
            })
            .collect()
    }
    pub fn schreiben(&self, ziel: &Path, reihe: &Reihe) -> Result<(), StaplerFehler> {
        if self.quellen == 0
            || self.breite == 0
            || self.hoehe == 0
            || self.breite.checked_mul(self.hoehe) != Some(self.index.len())
            || self.index.len() != self.zuverlaessigkeit.len()
            || self.breite > u32::MAX as usize
            || self.hoehe > u32::MAX as usize
            || self.index.iter().any(|v| {
                !v.is_nan() && (!v.is_finite() || *v < 0.0 || *v > (self.quellen - 1) as f32)
            })
        {
            return Err(crate::profil::fehler("Ungültige Tiefenkarte"));
        }
        let path = ziel.join("tiefe16.tiff");
        let tmp = TempDatei::neu(&path)?;
        tiff::encoder::TiffEncoder::new(tmp.datei())?
            .write_image::<tiff::encoder::colortype::Gray16>(
                self.breite as u32,
                self.hoehe as u32,
                &self.codes(),
            )?;
        tmp.datei().sync_all()?;
        tmp.veroeffentlichen(&path)?;
        let mm = reihe
            .profil
            .as_ref()
            .and_then(|p| p.zusatz.get("tiefe_mm_je_inkrement"))
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0);
        crate::reihe::json_schreiben(
            &ziel.join("tiefe.json"),
            &serde_json::json!({
                "N":self.quellen,"inkrement":reihe.inkrement,"startschritt":reihe.startschritt,
                "tiefe_mm_je_inkrement":mm,"unbekannt":0,"kodierung":"1..65535 entsprechen Bild 1..N; linear interpoliert",
                "reihenrichtung":"Eingabereihenfolge; physische Nah-/Fernrichtung nicht unabhängig bekannt",
                "abdeckung":self.befund()
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn null_ist_unbekannt_und_erste_sowie_letzte_quelle_bleiben_unterscheidbar() {
        let depth = Tiefenkarte {
            breite: 5,
            hoehe: 1,
            index: vec![f32::NAN, 0.0, 1.0, 2.0, 3.0],
            zuverlaessigkeit: vec![0.0; 5],
            quellen: 4,
        };
        assert_eq!(depth.codes(), vec![0, 1, 21846, 43690, 65535]);
        let report = depth.befund();
        assert_eq!(report.unbekannt_prozent, 20.0);
        assert_eq!(report.indexspanne, Some([1.0, 4.0]));
        assert_eq!(report.randkontakt_prozent, 50.0);
    }
}
