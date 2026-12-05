//! Eigener Ordnerdialog in egui, ohne native Abhängigkeit: Pfadfeld, Unterordner,
//! „Zuletzt“. Er ersetzt die Bildfläche in der Mitte (kein Modalfenster); gelesen wird der
//! Ordner im Arbeitsthread, damit ein hängendes Netzlaufwerk die Oberfläche nicht anhält.
//! Derselbe Dialog dient mit Dateinamenfeld als „Speichern unter“.
use crate::{
    arbeiter::{Arbeiter, Auftrag, Verzeichnis},
    texte::{fremdtext, Sprache, T},
    texturen::Laden,
};
use egui::RichText;
use fokus_gestaltung::{
    komponenten as k,
    stil::{self, abstand},
};
use std::path::{Path, PathBuf};

/// Wofür der Dialog offen ist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zweck {
    Oeffnen,
    Speichern { nummer: u32, dateiname: String },
}

/// Ergebnis eines Durchlaufs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wahl {
    Abbrechen,
    Oeffnen(PathBuf),
    Speichern { nummer: u32, ziel: PathBuf },
}

pub struct Ordnerwahl {
    pub zweck: Zweck,
    /// Angezeigter Ordner.
    pub pfad: PathBuf,
    /// Inhalt des Pfadfelds.
    pub eingabe: String,
    pub inhalt: Laden<Verzeichnis>,
}

impl Ordnerwahl {
    /// Dialog zum Öffnen, beginnt in `start`.
    #[must_use]
    pub fn oeffnen(start: PathBuf, arbeiter: &mut Arbeiter) -> Self {
        let mut w = Self {
            zweck: Zweck::Oeffnen,
            pfad: PathBuf::new(),
            eingabe: String::new(),
            inhalt: Laden::Laedt,
        };
        w.gehe(start, arbeiter);
        w
    }

    /// Dialog „Speichern unter“ für Ergebnis `nummer`.
    #[must_use]
    pub fn speichern(
        start: PathBuf,
        nummer: u32,
        dateiname: String,
        arbeiter: &mut Arbeiter,
    ) -> Self {
        let mut w = Self::oeffnen(start, arbeiter);
        w.zweck = Zweck::Speichern { nummer, dateiname };
        w
    }

    /// Wechselt in einen Ordner und fordert seinen Inhalt an.
    pub fn gehe(&mut self, pfad: PathBuf, arbeiter: &mut Arbeiter) {
        self.eingabe = pfad.display().to_string();
        self.inhalt = Laden::Laedt;
        arbeiter.einreihen(Auftrag::Verzeichnis { pfad: pfad.clone() });
        self.pfad = pfad;
    }

    /// Inhalt aus dem Arbeitsthread; veraltete Antworten werden verworfen.
    pub fn inhalt_einlegen(&mut self, pfad: &Path, ergebnis: Result<Verzeichnis, String>) {
        if pfad == self.pfad {
            self.inhalt = match ergebnis {
                Ok(v) => Laden::Fertig(v),
                Err(e) => Laden::Fehler(e),
            };
        }
    }
}

/// Zeichnet den Dialog in die Mitte (Deutsch, siehe [`zeigen_in`]).
pub fn zeigen(
    ui: &mut egui::Ui,
    w: &mut Ordnerwahl,
    zuletzt: &[PathBuf],
    arbeiter: &mut Arbeiter,
    sperre: Option<&str>,
) -> Option<Wahl> {
    zeigen_in(ui, w, zuletzt, arbeiter, sperre, Sprache::De)
}

/// Zeichnet den Dialog in die Mitte. `sperre`: Warum „Speichern“ gerade nicht geht (etwa
/// solange die Retusche geschrieben wird, `retusche::ausgabe_sperre`).
pub fn zeigen_in(
    ui: &mut egui::Ui,
    w: &mut Ordnerwahl,
    zuletzt: &[PathBuf],
    arbeiter: &mut Arbeiter,
    sperre: Option<&str>,
    sprache: Sprache,
) -> Option<Wahl> {
    let f = stil::farben(ui.ctx());
    let t = |k: T| k.in_(sprache);
    let mut wahl = None;
    let mut gehe: Option<PathBuf> = None;
    let titel = match w.zweck {
        Zweck::Oeffnen => t(T::OrdnerOeffnen).to_owned(),
        Zweck::Speichern { nummer, .. } => T::ErgebnisSpeichernUnter.f(sprache, &[("n", &nummer)]),
    };
    ui.heading(titel);
    ui.add_space(abstand::S);
    ui.horizontal(|ui| {
        let hoch = w.pfad.parent().map(Path::to_owned);
        if k::mit_grund(ui, hoch.is_some(), t(T::SchonGanzOben), |ui| {
            k::knopf_sekundaer(ui, t(T::NachOben))
        })
        .on_hover_text(t(T::UebergeordneterOrdner))
        .clicked()
        {
            gehe = hoch;
        }
        let feld = ui.add(
            egui::TextEdit::singleline(&mut w.eingabe)
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(0.0, stil::HOEHE))
                .hint_text(t(T::PfadEingeben)),
        );
        if feld.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            gehe = Some(PathBuf::from(w.eingabe.trim()));
        }
    });
    ui.add_space(abstand::S);
    let unten = stil::HOEHE_HAUPT + abstand::XL;
    ui.horizontal_top(|ui| {
        let hoehe = (ui.available_height() - unten).max(stil::HOEHE * 3.0);
        ui.allocate_ui(egui::vec2(ui.available_width() * 0.62, hoehe), |ui| {
            liste(ui, &w.inhalt, &mut gehe, sprache);
        });
        ui.vertical(|ui| {
            ui.label(RichText::new(t(T::Zuletzt)).font(stil::zahl(stil::SCHRIFT_BETONT)));
            if zuletzt.is_empty() {
                ui.label(RichText::new(t(T::NochNichtsGeoeffnet)).color(f.text_leise));
            }
            for p in zuletzt {
                let name = p.file_name().map_or_else(
                    || p.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                if ui
                    .add(egui::Button::selectable(false, name))
                    .on_hover_text(p.display().to_string())
                    .clicked()
                {
                    gehe = Some(p.clone());
                }
            }
        });
    });
    ui.add_space(abstand::S);
    fusszeile(ui, w, &mut wahl, sperre, sprache);
    if let Some(p) = gehe {
        w.gehe(p, arbeiter);
    }
    wahl
}

fn liste(
    ui: &mut egui::Ui,
    inhalt: &Laden<Verzeichnis>,
    gehe: &mut Option<PathBuf>,
    sprache: Sprache,
) {
    let f = stil::farben(ui.ctx());
    egui::Frame::new()
        .fill(f.flaeche_vertieft)
        .corner_radius(stil::RADIUS)
        .inner_margin(stil::rand(abstand::S, abstand::S))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            egui::ScrollArea::vertical()
                .id_salt("ordnerliste")
                .auto_shrink([false, false])
                .show(ui, |ui| match inhalt {
                    Laden::Laedt => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(T::LeseOrdner.in_(sprache));
                        });
                    }
                    Laden::Fehler(e) => {
                        crate::app::stufe_zeigen(ui, fokus_texte::Stufe::Warnung, sprache);
                        ui.label(fremdtext(sprache, e));
                    }
                    Laden::Fertig(v) => {
                        if v.ordner.is_empty() {
                            ui.label(
                                RichText::new(T::KeineUnterordner.in_(sprache)).color(f.text_leise),
                            );
                        }
                        for o in &v.ordner {
                            let name = o
                                .file_name()
                                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                            let zeile = ui.add(
                                egui::Button::selectable(false, format!("⏵ {name}"))
                                    .min_size(egui::vec2(ui.available_width(), stil::HOEHE_KLEIN)),
                            );
                            if zeile.clicked() {
                                *gehe = Some(o.clone());
                            }
                        }
                    }
                });
        });
}

fn fusszeile(
    ui: &mut egui::Ui,
    w: &mut Ordnerwahl,
    wahl: &mut Option<Wahl>,
    sperre: Option<&str>,
    sprache: Sprache,
) {
    let t = |k: T| k.in_(sprache);
    ui.horizontal(|ui| {
        let bilder = match &w.inhalt {
            Laden::Fertig(v) => v.bilder,
            _ => 0,
        };
        match &mut w.zweck {
            Zweck::Oeffnen => {
                let grund = t(T::KeineBilderHier);
                let text = T::OeffnenBilder.f(sprache, &[("n", &bilder)]);
                if k::mit_grund(ui, bilder > 0, grund, |ui| k::knopf_primaer(ui, &text)).clicked() {
                    *wahl = Some(Wahl::Oeffnen(w.pfad.clone()));
                }
            }
            Zweck::Speichern { nummer, dateiname } => {
                ui.label(t(T::Dateiname));
                ui.add(
                    egui::TextEdit::singleline(dateiname)
                        .desired_width(320.0)
                        .min_size(egui::vec2(0.0, stil::HOEHE)),
                );
                let grund = if dateiname.trim().is_empty() {
                    Some(t(T::DateinameFehlt))
                } else {
                    sperre
                };
                if k::mit_grund(ui, grund.is_none(), grund.unwrap_or(""), |ui| {
                    k::knopf_primaer(ui, t(T::Speichern))
                })
                .clicked()
                {
                    *wahl = Some(Wahl::Speichern {
                        nummer: *nummer,
                        ziel: w.pfad.join(dateiname.trim()),
                    });
                }
            }
        }
        if k::knopf_sekundaer(ui, t(T::Abbrechen))
            .on_hover_text(t(T::AuchEsc))
            .clicked()
        {
            *wahl = Some(Wahl::Abbrechen);
        }
    });
}
