//! Ausgabeliste unten: je Ergebnis Miniatur (aus `vorschau.png`), „Pyramide 8/4 · 52 s“ und Stern.
//! Klick macht aktiv; Rechtsklick: Speichern unter, Einstellungen übernehmen, Löschen.
//! Löschen fragt im Panel nach, nicht in einem Modaldialog.
use crate::{
    app::{kurzname_in, Aktion, App},
    texte::{fremdtext, Sprache, T},
    texturen::Laden,
};
use egui::{RichText, Sense, Vec2};
use fokus_gestaltung::{
    komponenten as k,
    stil::{self, abstand},
};

/// Lange Kante der angeforderten Vorschau.
pub const VORSCHAU_KANTE: u32 = 256;
/// Anzeigegröße der Vorschau in einer Karte.
pub const VORSCHAU: Vec2 = Vec2::new(120.0, 80.0);
/// Startgröße und kleinste Höhe des Panels (Titel, Vorschau, Beschriftung).
pub const HOEHE: f32 = 172.0;
pub const HOEHE_MIN: f32 = 120.0;
/// Höhe ohne Ergebnis (eine Zeile: Titel und Hinweis).
pub const HOEHE_LEER: f32 = 44.0;
/// Kleinste Vorschauhöhe in einer Karte, wenn das Panel niedrig ist.
pub const VORSCHAU_MIN_HOEHE: f32 = 40.0;
/// Stern gesetzt / nicht gesetzt.
pub const STERN: &str = "★";
pub const STERN_LEER: &str = "☆";

/// Zeichnet das Panel.
pub fn zeigen(ui: &mut egui::Ui, app: &mut App) {
    let f = stil::farben(ui.ctx());
    let Some(s) = &app.sitzung else { return };
    let nummern: Vec<u32> = s.ergebnisse.iter().map(|e| e.nummer).collect();
    ui.horizontal(|ui| {
        ui.label(RichText::new(app.t(T::Ausgaben)).font(stil::zahl(stil::SCHRIFT_BETONT)));
        if nummern.is_empty() {
            // Der Hinweis steht neben dem Titel: Das leere Panel bleibt eine Zeile hoch,
            // und der Satz gehört sichtbar zur Liste (Law of proximity).
            ui.add_space(abstand::M);
            let strg_r = crate::app::kuerzel(ui.ctx(), app.sprache, &crate::app::STRG_R);
            ui.add(
                egui::Label::new(
                    RichText::new(app.tf(T::NochKeinErgebnis, &[("kuerzel", &strg_r)]))
                        .color(f.text_leise),
                )
                .truncate(),
            );
        }
        if let Some(n) = app.loeschen_frage {
            ui.add_space(abstand::L);
            crate::app::stufe_zeigen(ui, fokus_texte::Stufe::Warnung, app.sprache);
            ui.label(app.tf(T::ErgebnisLoeschenFrage, &[("n", &n)]))
                .on_hover_text(app.t(T::LoeschenTipp));
            if k::knopf_zerstoererisch(ui, app.t(T::Loeschen)).clicked() {
                app.aktionen.push(Aktion::ErgebnisLoeschen(n));
            }
            if k::knopf_sekundaer(ui, app.t(T::Behalten)).clicked() {
                app.loeschen_frage = None;
            }
        }
    });
    if nummern.is_empty() {
        return;
    }
    // Die Vorschau wächst und schrumpft mit dem Panel, damit die Beschriftung auch im
    // kleinen Fenster nicht abgeschnitten wird.
    // Unter der Vorschau: Abstand, Beschriftungszeile, Innenrand oben und unten.
    let platz =
        ui.available_height() - ui.spacing().item_spacing.y - stil::HOEHE_KLEIN - 2.0 * abstand::S;
    let hoehe = platz.clamp(VORSCHAU_MIN_HOEHE, VORSCHAU.y);
    let vorschau = Vec2::new(hoehe * VORSCHAU.x / VORSCHAU.y, hoehe);
    egui::ScrollArea::horizontal()
        .id_salt("ausgaben")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for n in nummern {
                    karte(ui, app, n, vorschau);
                }
            });
        });
}

fn karte(ui: &mut egui::Ui, app: &mut App, nummer: u32, vorschau: Vec2) {
    let Some(e) = app.ergebnis(nummer).cloned() else {
        return;
    };
    let aktiv = app.aktiv == Some(nummer);
    let antwort = ui
        .scope_builder(
            egui::UiBuilder::new()
                .id_salt(("karte", nummer))
                .sense(Sense::click()),
            |ui| karteninhalt(ui, app, &e, aktiv, nummer, vorschau),
        )
        .response
        .on_hover_text(kartentipp_in(app.sprache, &e));
    let name = app.tf(T::ErgebnisN, &[("n", &nummer)]);
    antwort.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, aktiv, &name));
    if antwort.clicked() {
        app.aktionen.push(Aktion::ErgebnisAktiv(nummer));
    }
    antwort.context_menu(|ui| {
        // Solange die Retusche für eine wartende Ausgabe geschrieben wird, gesperrt mit
        // Grund (wie „Speichern unter“ im Menü).
        let sperre = crate::retusche::ausgabe_sperre(app);
        if k::mit_grund(ui, sperre.is_none(), sperre.unwrap_or(""), |ui| {
            ui.button(app.t(T::SpeichernUnterPunkte))
        })
        .clicked()
        {
            app.aktionen.push(Aktion::SpeichernUnter(Some(nummer)));
            ui.close();
        }
        if ui.button(app.t(T::EinstellungenUebernehmen)).clicked() {
            app.aktionen.push(Aktion::EinstellungenUebernehmen(nummer));
            ui.close();
        }
        crate::retusche::kontextmenue(ui, app, nummer);
        ui.separator();
        if k::knopf_zerstoererisch(ui, app.t(T::LoeschenPunkte)).clicked() {
            app.loeschen_frage = Some(nummer);
            ui.close();
        }
    });
}

fn karteninhalt(
    ui: &mut egui::Ui,
    app: &mut App,
    erg: &studio_kern::sitzung::Ergebnis,
    aktiv: bool,
    nummer: u32,
    vorschau: Vec2,
) {
    let farben = stil::farben(ui.ctx());
    let sprache = app.sprache;
    let rahmen = if aktiv {
        egui::Stroke::new(abstand::XXS, farben.akzent)
    } else {
        egui::Stroke::new(stil::STRICH, farben.trenner)
    };
    egui::Frame::new()
        .fill(if aktiv {
            farben.flaeche_erhaben
        } else {
            farben.flaeche
        })
        .stroke(rahmen)
        .corner_radius(stil::RADIUS)
        .inner_margin(stil::rand(abstand::S, abstand::S))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                let (r, _) = ui.allocate_exact_size(vorschau, Sense::hover());
                ui.painter()
                    .rect_filled(r, stil::RADIUS_KLEIN, stil::BILD_GRUND);
                match app
                    .texturen
                    .miniatur(&mut app.arbeiter, &erg.vorschau, VORSCHAU_KANTE)
                {
                    Laden::Fertig(t) => {
                        let g = t.size_vec2();
                        let m = (vorschau.x / g.x).min(vorschau.y / g.y);
                        ui.painter().image(
                            t.id(),
                            egui::Rect::from_center_size(r.center(), g * m),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            stil::BILD_UNGETOENT,
                        );
                    }
                    Laden::Laedt => {}
                    Laden::Fehler(fehler) => {
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            "⚠",
                            egui::FontId::proportional(stil::SCHRIFT),
                            stil::BILD_TEXT,
                        );
                        ui.interact(r, ui.scope_id().with(("vorschau", nummer)), Sense::hover())
                            .on_hover_text(
                                T::KeineVorschau
                                    .f(sprache, &[("fehler", &fremdtext(sprache, fehler))]),
                            );
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{nummer}"))
                            .font(stil::zahl(stil::SCHRIFT_KLEIN))
                            .color(farben.text_leise),
                    );
                    ui.label(
                        RichText::new(kurzname_in(sprache, erg))
                            .font(stil::tabellenzahl(stil::SCHRIFT_KLEIN))
                            .color(if aktiv {
                                farben.text
                            } else {
                                farben.text_leise
                            }),
                    );
                    stern(ui, app, erg.favorit, nummer);
                });
            });
        });
}

fn stern(ui: &mut egui::Ui, app: &mut App, favorit: bool, nummer: u32) {
    let farben = stil::farben(ui.ctx());
    let stern = ui
        .add(
            egui::Button::new(
                RichText::new(if favorit { STERN } else { STERN_LEER }).color(if favorit {
                    farben.akzent
                } else {
                    farben.text_leise
                }),
            )
            .frame(false)
            .min_size(Vec2::splat(stil::HOEHE_KLEIN)),
        )
        .on_hover_text(if favorit {
            app.t(T::SternEntfernen)
        } else {
            app.t(T::SternSetzen)
        });
    let name = app.tf(T::SternErgebnis, &[("n", &nummer)]);
    stern.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, favorit, &name));
    if stern.clicked() {
        if let Some(x) = app
            .sitzung
            .as_mut()
            .and_then(|s| s.ergebnisse.iter_mut().find(|x| x.nummer == nummer))
        {
            x.favorit = !x.favorit;
        }
        app.aktionen.push(Aktion::Geaendert);
    }
}

/// Tooltip einer Ergebniskarte (Deutsch, siehe [`kartentipp_in`]).
#[must_use]
pub fn kartentipp(e: &studio_kern::sitzung::Ergebnis) -> String {
    kartentipp_in(Sprache::De, e)
}

/// Tooltip einer Ergebniskarte; Hinweise der Engine aus dem Lauf stehen darunter, im
/// Englischen übersetzt, soweit bekannt (siehe [`fremdtext`]).
#[must_use]
pub fn kartentipp_in(sprache: Sprache, e: &studio_kern::sitzung::Ergebnis) -> String {
    let mut text = T::Kartentipp.f(sprache, &[("n", &e.nummer)]);
    if !e.hinweise.is_empty() {
        text.push('\n');
        text.push_str(T::HinweiseEngine.in_(sprache));
        for h in &e.hinweise {
            text.push_str("\n· ");
            text.push_str(&fremdtext(sprache, h));
        }
    }
    text
}
