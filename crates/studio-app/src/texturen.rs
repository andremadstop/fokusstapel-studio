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

    /// Fertige Miniatur aus einem Ereignis übernehmen.
    pub fn miniatur_einlegen(
        &mut self,
        ctx: &egui::Context,
        pfad: PathBuf,
        ergebnis: Result<ColorImage, String>,
    ) {
        let zustand = match ergebnis {
            Ok(b) => {
                self.zaehler += 1;
                Laden::Fertig(ctx.load_texture(
                    format!("miniatur-{}", self.zaehler),
                    b,
                    TextureOptions::LINEAR,
                ))
            }
            Err(e) => Laden::Fehler(e),
        };
        self.miniaturen.insert(pfad, zustand);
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

    /// Kacheln warten noch auf das Hochladen.
    #[must_use]
    pub fn wartet(&self) -> bool {
        !self.ausstehend.is_empty()
    }

    /// Vergisst Miniatur und Großbild zu einem Pfad (Datei wurde neu geschrieben).
    pub fn vergessen(&mut self, pfad: &Path) {
        self.miniaturen.remove(pfad);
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
        self.gross.clear();
        self.ausstehend.clear();
    }
}
