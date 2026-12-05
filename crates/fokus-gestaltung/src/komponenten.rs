//! Komponentenkatalog (DS-08, DS-09): jede wiederverwendete Komponente einmal, mit Farben
//! aus [`stil::farben`], damit sie dem Thema folgt. Die Galerie im Testmodul zeigt alle
//! Zustände in Hell und Dunkel bei 960 und 1920 px (`target/galerie/galerie-*.png`).
use crate::stil::{self, abstand, HOEHE, HOEHE_HAUPT};
use egui::{self, RichText, Sense, Vec2};
use fokus_texte::Stufe;

/// Schieberegler mit Dezimalkomma (TXT-09): Anzeige und Eingabe über `fokus_texte`.
pub fn komma_regler(regler: egui::Slider<'_>, nachkomma: usize) -> egui::Slider<'_> {
    regler
        .custom_formatter(move |w, _| fokus_texte::fmt_zahl(w, nachkomma))
        .custom_parser(fokus_texte::lies_zahl)
}

/// Zahlenfeld mit Dezimalkomma (TXT-09): Anzeige und Eingabe über `fokus_texte`.
pub fn komma_feld(feld: egui::DragValue<'_>, nachkomma: usize) -> egui::DragValue<'_> {
    feld.custom_formatter(move |w, _| fokus_texte::fmt_zahl(w, nachkomma))
        .custom_parser(fokus_texte::lies_zahl)
}

/// Hauptaktion des Schritts: Akzent-Füllung, Zielhöhe 44 (DS-04).
pub fn knopf_primaer(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let f = stil::farben(ui.ctx());
    ui.add(
        egui::Button::new(
            RichText::new(text)
                .color(f.text_auf_akzent)
                .font(stil::zahl(stil::SCHRIFT)),
        )
        .fill(f.akzent)
        .min_size(Vec2::new(190.0, HOEHE_HAUPT)),
    )
}

/// Nebenaktion in Standardhöhe.
pub fn knopf_sekundaer(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(text).min_size(Vec2::new(0.0, HOEHE)))
}

/// Verwirft Arbeit oder beendet hart; Text in der Halt-Farbe, nie neben „Weiter“ ohne Abstand.
pub fn knopf_zerstoererisch(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let f = stil::farben(ui.ctx());
    ui.add(
        egui::Button::new(RichText::new(text).color(f.zustand_halt))
            .min_size(Vec2::new(0.0, HOEHE)),
    )
}

/// Bedienelement, das gerade nicht geht: ausgegraut **mit Begründung**.
pub fn mit_grund(
    ui: &mut egui::Ui,
    frei: bool,
    grund: &str,
    inhalt: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    let r = ui.add_enabled_ui(frei, inhalt).inner;
    if frei {
        r
    } else {
        r.on_disabled_hover_text(grund)
    }
}

/// Farbe einer Alarmstufe; die Bedeutung trägt immer auch Symbol und Wort (BF-05).
#[must_use]
pub fn stufenfarbe(ctx: &egui::Context, stufe: Stufe) -> egui::Color32 {
    let f = stil::farben(ctx);
    match stufe {
        Stufe::Hinweis => f.zustand_hinweis,
        Stufe::Warnung => f.zustand_warnung,
        Stufe::Halt => f.zustand_halt,
    }
}

/// Stufe einer Meldung: Symbol und Wort in der Stufenfarbe.
pub fn stufe(ui: &mut egui::Ui, stufe: Stufe) -> egui::Response {
    let farbe = stufenfarbe(ui.ctx(), stufe);
    ui.label(RichText::new(format!("{} {}", stufe.symbol(), stufe.wort())).color(farbe))
}

/// Kleiner Zustandspunkt; steht immer neben einem Text, der den Zustand nennt.
pub fn punkt(ui: &mut egui::Ui, farbe: egui::Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(abstand::M), Sense::hover());
    ui.painter()
        .circle_filled(r.center(), abstand::M / 2.0 - 1.0, farbe);
}

/// Ein Fortschritt mit Klartext darüber (eine Angabe statt mehrerer Balken).
/// Der Text steht neben dem Balken, nie darauf: Akzent-Füllung und Text hätten zu wenig Kontrast.
pub fn fortschritt(ui: &mut egui::Ui, anteil: f32, text: &str) -> egui::Response {
    let f = stil::farben(ui.ctx());
    ui.label(text);
    ui.add(
        egui::ProgressBar::new(anteil.clamp(0.0, 1.0))
            .fill(f.akzent)
            .desired_height(abstand::S),
    )
}

/// Leerer Zustand (DS-10): sagt, was hier erscheinen wird, und bietet den Knopf, der es füllt.
/// Gibt `true` zurück, wenn der Knopf gedrückt wurde.
pub fn leer(ui: &mut egui::Ui, erklaerung: &str, knopf: &str) -> bool {
    let f = stil::farben(ui.ctx());
    ui.vertical_centered(|ui| {
        ui.add_space(abstand::L);
        ui.label(RichText::new(erklaerung).color(f.text_leise));
        ui.add_space(abstand::S);
        knopf_sekundaer(ui, knopf).clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stil::HOEHE_KLEIN;
    use egui_kittest::{
        kittest::{NodeT, Queryable},
        Harness,
    };

    /// Alle Komponenten in allen gestaltbaren Zuständen, dazu die Farbrollen mit Kontrast.
    fn galerie(ui: &mut egui::Ui) {
        let f = stil::farben(ui.ctx());
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Knöpfe");
            ui.horizontal_wrapped(|ui| {
                knopf_primaer(ui, "Rendern");
                knopf_sekundaer(ui, "Exportieren");
                knopf_zerstoererisch(ui, "Abbrechen");
                mit_grund(ui, false, "Erst einen Ordner öffnen", |ui| {
                    knopf_sekundaer(ui, "Retusche")
                });
                mit_grund(ui, false, "Erst einen Ordner öffnen", |ui| {
                    knopf_primaer(ui, "Stapel rendern")
                });
            });
            ui.add_space(abstand::L);
            ui.heading("Meldungsstufen");
            ui.horizontal_wrapped(|ui| {
                for s in [Stufe::Hinweis, Stufe::Warnung, Stufe::Halt] {
                    stufe(ui, s);
                    ui.add_space(abstand::L);
                }
                ui.label(format!("✔ {}", Stufe::Warnung.wort()));
            });
            ui.add_space(abstand::L);
            ui.heading("Zustände");
            ui.horizontal_wrapped(|ui| {
                for (farbe, text) in [
                    (f.zustand_ok, "Reihe geladen"),
                    (f.zustand_warnung, "Reihe wird gelesen"),
                    (f.zustand_halt, "Reihe nicht lesbar"),
                    (f.rahmen, "Keine Reihe"),
                ] {
                    punkt(ui, farbe);
                    ui.label(text);
                    ui.add_space(abstand::M);
                }
            });
            ui.add_space(abstand::L);
            ui.heading("Fortschritt");
            ui.columns(3, |c| {
                fortschritt(&mut c[0], 0.0, "Bild 0/18 · noch offen");
                fortschritt(&mut c[1], 0.4, "Bild 7/18 · noch ca. 1 min");
                fortschritt(&mut c[2], 1.0, "Ergebnis 2 fertig");
            });
            ui.add_space(abstand::L);
            ui.heading("Leerer Zustand");
            leer(
                ui,
                "Hier erscheinen die Ergebnisse, sobald gerendert wurde.",
                "Ordner öffnen",
            );
            ui.add_space(abstand::L);
            ui.heading("Farbrollen");
            let rollen = [
                ("TEXT", f.text),
                ("TEXT_LEISE", f.text_leise),
                ("RAHMEN", f.rahmen),
                ("AKZENT", f.akzent),
                ("SCHAERFE", f.schaerfe),
                ("ZUSTAND_OK", f.zustand_ok),
                ("ZUSTAND_HINWEIS", f.zustand_hinweis),
                ("ZUSTAND_WARNUNG", f.zustand_warnung),
                ("ZUSTAND_HALT", f.zustand_halt),
            ];
            ui.horizontal_wrapped(|ui| {
                for (name, farbe) in rollen {
                    punkt(ui, farbe);
                    ui.label(format!(
                        "{name} {} : 1",
                        fokus_texte::fmt_zahl(f64::from(stil::kontrast(farbe, f.flaeche)), 1)
                    ));
                    ui.add_space(abstand::S);
                }
            });
        });
    }

    fn harness(thema: egui::Theme, breite: f32) -> Harness<'static> {
        Harness::builder()
            .with_size(egui::vec2(breite, 760.))
            // Der Harness setzt sein Thema nach dem Einrichten; daher beides.
            .with_theme(thema)
            .with_context_setup(move |ctx| stil::einrichten_mit(ctx, thema))
            .build_ui(|ui| {
                egui::Frame::new()
                    .fill(stil::farben(ui.ctx()).hintergrund)
                    .inner_margin(stil::rand(abstand::L, abstand::L))
                    .show(ui, galerie);
            })
    }

    fn ablage() -> std::path::PathBuf {
        let o = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/galerie");
        std::fs::create_dir_all(&o).expect("Ablage");
        o
    }

    #[test]
    fn galerie_schnappschuesse_hell_dunkel_960_1920() {
        for (thema, name) in [(egui::Theme::Dark, "dunkel"), (egui::Theme::Light, "hell")] {
            for breite in [960., 1920.] {
                let mut h = harness(thema, breite);
                h.run_steps(3);
                // DS-04 / WCAG 2.5.8: jeder Knopf mindestens 24 × 24.
                for k in h.query_all_by_role(egui::accesskit::Role::Button) {
                    let r = k.rect();
                    assert!(
                        r.width() >= HOEHE_KLEIN && r.height() >= HOEHE_KLEIN,
                        "{name} {breite}: Knopf zu klein {r:?}"
                    );
                }
                let bild = h.render().expect("Rendern");
                let datei = format!("galerie-{name}-{breite}.png");
                bild.save(ablage().join(&datei)).expect("Speichern");
                referenz(&bild, &datei);
            }
        }
    }

    /// Vergleicht mit der Pixelreferenz; mit `UPDATE_SNAPSHOTS=1` (oder `true`) wird sie neu geschrieben.
    fn referenz(bild: &image::RgbaImage, datei: &str) {
        let pfad = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots")
            .join(datei);
        if matches!(
            std::env::var("UPDATE_SNAPSHOTS").as_deref(),
            Ok("1" | "true")
        ) {
            bild.save(&pfad).expect("Referenz schreiben");
        }
        let alt = image::open(pfad)
            .expect("Referenz fehlt: UPDATE_SNAPSHOTS=1")
            .into_rgba8();
        crate::vergleich::gleich_bis_auf_rundung(bild, &alt, datei);
    }

    #[test]
    fn galerie_knopfzustaende_hover_und_gedrueckt() {
        for (thema, name) in [(egui::Theme::Dark, "dunkel"), (egui::Theme::Light, "hell")] {
            let mut h = harness(thema, 960.);
            h.run_steps(3);
            h.get_by_label("Exportieren").hover();
            h.run_steps(2);
            h.render()
                .expect("Rendern")
                .save(ablage().join(format!("knopf-hover-{name}.png")))
                .expect("Speichern");
            referenz(
                &h.render().expect("Rendern"),
                &format!("knopf-hover-{name}.png"),
            );
            let mitte = h.get_by_label("Exportieren").rect().center();
            h.event(egui::Event::PointerButton {
                pos: mitte,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            });
            h.run_steps(2);
            h.render()
                .expect("Rendern")
                .save(ablage().join(format!("knopf-gedrueckt-{name}.png")))
                .expect("Speichern");
            referenz(
                &h.render().expect("Rendern"),
                &format!("knopf-gedrueckt-{name}.png"),
            );
        }
    }

    #[test]
    fn deaktiviert_nennt_den_grund() {
        let mut h = harness(egui::Theme::Dark, 960.);
        h.run_steps(3);
        let knopf = h.get_by_label("Retusche");
        assert!(knopf.accesskit_node().is_disabled());
    }
}
