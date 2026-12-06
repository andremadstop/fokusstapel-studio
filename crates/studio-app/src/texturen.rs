//! Texturzwischenspeicher der Oberfläche: Miniaturen je Pfad und wenige Großbilder in
//! Kacheln. Laden fordert beim [`Arbeiter`] an; hochgeladen wird im Zeichenpfad in kleinen
//! Portionen, damit kein Bild ein Bild lang die Oberfläche anhält.
use crate::arbeiter::{Arbeiter, Auftrag, Grossbild};
use egui::{ColorImage, TextureHandle, TextureOptions, Vec2};
use fokus_gestaltung::bild::Kachel;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
};

/// Höchstens so viele Großbilder bleiben als Textur liegen (Quelle, Ergebnis, Vergleich).
pub const GROSSBILDER_MAX: usize = 3;
/// Kacheln je Bild, die höchstens in einem Durchlauf hochgeladen werden.
pub const UPLOADS_JE_BILD: usize = 2;
/// Größte Kachelkante, auch wenn die GPU mehr kann.
pub const KACHEL_MAX: u32 = 2048;

/// Ladezustand eines Bildes.
pub enum Laden<T> {
    Laedt,
    Fertig(T),
    Fehler(String),
}

/// Ein Großbild auf der GPU.
pub struct Grosstextur {
    pub groesse: Vec2,
    pub kacheln: Vec<Kachel>,
    /// Kacheln, die noch hochgeladen werden.
    erwartet: usize,
}

impl Grosstextur {
    /// Alle Kacheln sind auf der GPU.
    #[must_use]
    pub fn vollstaendig(&self) -> bool {
        self.kacheln.len() >= self.erwartet
    }
}

#[derive(Default)]
pub struct Texturen {
    miniaturen: HashMap<PathBuf, Laden<TextureHandle>>,
    /// Neuestes zuletzt.
    gross: Vec<(PathBuf, Laden<Grosstextur>)>,
    ausstehend: VecDeque<(PathBuf, Vec2, ColorImage)>,
    /// Fertig geladene Miniaturen, die mit dem nächsten Bild hochgehen.
    miniaturen_ausstehend: Vec<(PathBuf, ColorImage)>,
    zaehler: u64,
}

impl Texturen {
    /// Miniatur zu `pfad`; fordert sie beim ersten Aufruf an.
    pub fn miniatur(
        &mut self,
        arbeiter: &mut Arbeiter,
        pfad: &Path,
        kante: u32,
    ) -> &Laden<TextureHandle> {
        self.miniaturen.entry(pfad.to_owned()).or_insert_with(|| {
            arbeiter.einreihen(Auftrag::Miniatur {
                pfad: pfad.to_owned(),
                kante,
            });
            Laden::Laedt
        })
    }

    /// Fertige Miniatur aus einem Ereignis übernehmen. Die Textur entsteht erst in
    /// [`Texturen::hochladen`], also mit dem nächsten Bild: Ereignisse kommen auch in
    /// `logic` ohne Bild an, und egui höbe die Uploads bis zum Aufwachen auf.
    pub fn miniatur_einlegen(&mut self, pfad: PathBuf, ergebnis: Result<ColorImage, String>) {
        // Nur angeforderte Pfade: Nach `vergessen` (Datei neu geschrieben) oder `leeren`
        // (neue Sitzung) ist ein spät eintreffendes Ergebnis veraltet.
        if !matches!(self.miniaturen.get(&pfad), Some(Laden::Laedt)) {
            return;
        }
        match ergebnis {
            Ok(b) => self.miniaturen_ausstehend.push((pfad, b)),
            Err(e) => {
                // Ein früher eingetroffenes, noch wartendes Ok ist älter: der Fehler gilt.
                self.miniaturen_ausstehend.retain(|(p, _)| *p != pfad);
                self.miniaturen.insert(pfad, Laden::Fehler(e));
            }
        }
    }

    /// Großbild zu `pfad`; fordert es beim ersten Aufruf an und verdrängt das älteste.
    pub fn grossbild(
        &mut self,
        ctx: &egui::Context,
        arbeiter: &mut Arbeiter,
        pfad: &Path,
    ) -> &Laden<Grosstextur> {
        let i = if let Some(i) = self.gross.iter().position(|(p, _)| p == pfad) {
            i
        } else {
            let kachelkante = u32::try_from(ctx.input(|i| i.max_texture_side))
                .unwrap_or(KACHEL_MAX)
                .min(KACHEL_MAX);
            arbeiter.einreihen(Auftrag::Grossbild {
                pfad: pfad.to_owned(),
                kachelkante,
            });
            self.gross.push((pfad.to_owned(), Laden::Laedt));
            if self.gross.len() > GROSSBILDER_MAX {
                let (alt, _) = self.gross.remove(0);
                self.ausstehend.retain(|(p, _, _)| *p != alt);
                // Noch nicht begonnenes Dekodieren des verdrängten Bildes sparen.
                arbeiter.grossbild_verwerfen(&alt);
            }
            self.gross.len() - 1
        };
        &self.gross[i].1
    }

    /// Bereits angefordertes Großbild, ohne neu anzufordern.
    #[must_use]
    pub fn grossbild_holen(&self, pfad: &Path) -> Option<&Laden<Grosstextur>> {
        self.gross.iter().find(|(p, _)| p == pfad).map(|(_, l)| l)
    }

    /// Fertiges Großbild aus einem Ereignis übernehmen; Kacheln gehen in die Warteschlange.
    pub fn grossbild_einlegen(&mut self, pfad: &Path, ergebnis: Result<Grossbild, String>) {
        let Some(eintrag) = self.gross.iter_mut().find(|(p, _)| p == pfad) else {
            // Inzwischen verdrängt.
            return;
        };
        eintrag.1 = match ergebnis {
            Ok(g) => {
                let erwartet = g.kacheln.len();
                self.ausstehend
                    .extend(g.kacheln.into_iter().map(|(u, b)| (pfad.to_owned(), u, b)));
                Laden::Fertig(Grosstextur {
                    groesse: g.groesse,
                    kacheln: Vec::with_capacity(erwartet),
                    erwartet,
                })
            }
            Err(e) => Laden::Fehler(e),
        };
    }

    /// Lädt einige ausstehende Kacheln hoch; `true`, solange noch welche warten.
    #[expect(
        clippy::cast_precision_loss,
        reason = "Kachelmaße sind auf KACHEL_MAX begrenzt und nur Anzeigegeometrie"
    )]
    pub fn hochladen(&mut self, ctx: &egui::Context) -> bool {
        // Miniaturen sind klein: alle auf einmal, ohne Drossel wie bei den Kacheln. Das
        // war vorher genauso (egui hob die in `logic` angelegten bis zum Bild auf).
        for (pfad, b) in std::mem::take(&mut self.miniaturen_ausstehend) {
            self.zaehler += 1;
            let textur = ctx.load_texture(
                format!("miniatur-{}", self.zaehler),
                b,
                TextureOptions::LINEAR,
            );
            self.miniaturen.insert(pfad, Laden::Fertig(textur));
        }
        for _ in 0..UPLOADS_JE_BILD {
            let Some((pfad, ursprung, bild)) = self.ausstehend.pop_front() else {
                break;
            };
            let Some((_, Laden::Fertig(g))) = self.gross.iter_mut().find(|(p, _)| *p == pfad)
            else {
                continue;
            };
            self.zaehler += 1;
            let groesse = Vec2::new(bild.size[0] as f32, bild.size[1] as f32);
            let t = std::time::Instant::now();
            let textur = ctx.load_texture(
                format!("kachel-{}", self.zaehler),
                bild,
                TextureOptions::LINEAR,
            );
            crate::protokoll::zeile(|| {
                format!(
                    "kachel {} {}×{} hochgeladen: {} ({} wartend)",
                    crate::protokoll::name(&pfad),
                    groesse.x,
                    groesse.y,
                    crate::protokoll::ms(t.elapsed()),
                    self.ausstehend.len()
                )
            });
            g.kacheln.push(Kachel {
                textur,
                ursprung,
                groesse,
            });
        }
        !self.ausstehend.is_empty()
    }

    /// Kacheln oder Miniaturen warten noch auf das Hochladen.
    #[must_use]
    pub fn wartet(&self) -> bool {
        !self.ausstehend.is_empty() || !self.miniaturen_ausstehend.is_empty()
    }

    /// Vergisst Miniatur und Großbild zu einem Pfad (Datei wurde neu geschrieben).
    pub fn vergessen(&mut self, pfad: &Path) {
        self.miniaturen.remove(pfad);
        self.miniaturen_ausstehend.retain(|(p, _)| p != pfad);
        self.gross.retain(|(p, _)| p != pfad);
        self.ausstehend.retain(|(p, _, _)| p != pfad);
    }

    /// Vergisst alles (neue Sitzung); noch wartende Großbild-Aufträge werden zurückgenommen.
    pub fn leeren(&mut self, arbeiter: &mut Arbeiter) {
        for (p, laden) in &self.gross {
            if matches!(laden, Laden::Laedt) {
                arbeiter.grossbild_verwerfen(p);
            }
        }
        self.miniaturen.clear();
        self.miniaturen_ausstehend.clear();
        self.gross.clear();
        self.ausstehend.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine eintreffende Miniatur legt ohne Bild keine Textur an (Ereignisse kommen auch
    /// in `logic`); erst `hochladen` im Zeichenpfad tut es. Gegenprobe: danach ist sie da.
    #[test]
    fn miniatur_geht_erst_mit_dem_bild_hoch() {
        let ctx = egui::Context::default();
        let anzahl = || ctx.tex_manager().read().num_allocated();
        let mut t = Texturen::default();
        let vorher = anzahl();
        let pfad = PathBuf::from("/a.png");
        t.miniaturen.insert(pfad.clone(), Laden::Laedt);
        t.miniatur_einlegen(
            pfad.clone(),
            Ok(ColorImage::filled([4, 3], egui::Color32::RED)),
        );
        assert_eq!(anzahl(), vorher, "Textur ohne Bild angelegt");
        assert!(matches!(t.miniaturen.get(&pfad), None | Some(Laden::Laedt)));
        t.hochladen(&ctx);
        assert_eq!(anzahl(), vorher + 1);
        assert!(matches!(t.miniaturen.get(&pfad), Some(Laden::Fertig(_))));
    }

    /// Ein neuerer Fehler gewinnt gegen ein älteres, noch wartendes Ok derselben Datei;
    /// Gegenprobe: ein späteres Ok ersetzt den Fehler.
    #[test]
    fn neuerer_fehler_schlaegt_wartendes_ok() {
        let ctx = egui::Context::default();
        let mut t = Texturen::default();
        let pfad = PathBuf::from("/a.png");
        let bild = || Ok(ColorImage::filled([4, 3], egui::Color32::RED));
        t.miniaturen.insert(pfad.clone(), Laden::Laedt);
        t.miniatur_einlegen(pfad.clone(), bild());
        assert!(t.wartet(), "wartende Miniatur zählt als offen");
        t.miniatur_einlegen(pfad.clone(), Err("kaputt".into()));
        t.hochladen(&ctx);
        assert!(matches!(t.miniaturen.get(&pfad), Some(Laden::Fehler(_))));
        assert!(!t.wartet());
        // Erneut angefordert (wie nach `vergessen` und neuem `miniatur`).
        t.miniaturen.insert(pfad.clone(), Laden::Laedt);
        t.miniatur_einlegen(pfad.clone(), bild());
        t.hochladen(&ctx);
        assert!(matches!(t.miniaturen.get(&pfad), Some(Laden::Fertig(_))));
    }

    /// Ein Ergebnis für einen nicht (mehr) angeforderten Pfad wird verworfen, etwa nach
    /// `vergessen`; Gegenprobe: angefordert wird es übernommen.
    #[test]
    fn spaetes_ergebnis_nach_vergessen_wird_verworfen() {
        let ctx = egui::Context::default();
        let mut t = Texturen::default();
        let pfad = PathBuf::from("/a.png");
        let bild = || Ok(ColorImage::filled([4, 3], egui::Color32::RED));
        t.miniaturen.insert(pfad.clone(), Laden::Laedt);
        t.vergessen(&pfad);
        t.miniatur_einlegen(pfad.clone(), bild());
        t.miniatur_einlegen(pfad.clone(), Err("alt".into()));
        t.hochladen(&ctx);
        assert!(
            !t.miniaturen.contains_key(&pfad),
            "veraltetes Ergebnis übernommen"
        );
        t.miniaturen.insert(pfad.clone(), Laden::Laedt);
        t.miniatur_einlegen(pfad.clone(), bild());
        t.hochladen(&ctx);
        assert!(matches!(t.miniaturen.get(&pfad), Some(Laden::Fertig(_))));
    }
}
