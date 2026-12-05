//! Navigationselemente ohne Kenntnis eines App-Modells.
use egui::Ui;

/// Benannter Ansichtsumschalter; liefert die Absicht statt den App-Zustand zu ändern.
/// `tipps[n]` erklärt die Ansicht beim Darüberfahren (leer: kein Tooltip).
pub fn ansichten(ui: &mut Ui, namen: &[&str], tipps: &[&str], gewaehlt: usize) -> Option<usize> {
    let mut wechsel = None;
    ui.horizontal_wrapped(|ui| {
        for (n, name) in namen.iter().enumerate() {
            let mut r = ui.selectable_label(n == gewaehlt, *name);
            if let Some(t) = tipps.get(n).filter(|t| !t.is_empty()) {
                r = r.on_hover_text(*t);
            }
            if r.clicked() {
                wechsel = Some(n);
            }
        }
    });
    wechsel
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bild::{self, Blick, Kachel},
        stil,
    };
    use egui_kittest::Harness;
    #[test]
    fn galerie_navigation_und_bild_hell_dunkel_960_1920() {
        for (thema, name) in [(egui::Theme::Dark, "dunkel"), (egui::Theme::Light, "hell")] {
            for breite in [960.0, 1920.0] {
                let mut h = Harness::builder()
                    .with_size(egui::vec2(breite, 760.0))
                    .with_theme(thema)
                    .with_context_setup(move |ctx| stil::einrichten_mit(ctx, thema))
                    .build_ui_state(
                        |ui, textur: &mut Option<egui::TextureHandle>| {
                            ui.heading("Navigation und Bildfläche");
                            ansichten(ui, &["Ergebnis", "Vergleich", "Retusche"], &[], 0);
                            if textur.is_none() {
                                let pixel = (0..256 * 256)
                                    .map(|i| {
                                        if (i / 256 / 32 + i % 256 / 32) % 2 == 0 {
                                            stil::BILD_UNGETOENT
                                        } else {
                                            stil::BILD_GRUND
                                        }
                                    })
                                    .collect();
                                *textur = Some(ui.ctx().load_texture(
                                    "galerie",
                                    egui::ColorImage::new([256, 256], pixel),
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                            let k = Kachel {
                                textur: textur.as_ref().unwrap().clone(),
                                ursprung: egui::Vec2::ZERO,
                                groesse: egui::vec2(256.0, 256.0),
                            };
                            bild::ansicht(ui, k.groesse, &[k], Blick::default());
                        },
                        None,
                    );
                h.run_steps(3);
                let bild = h.render().unwrap();
                let wurzel = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
                let datei = format!("navigation-{name}-{breite}.png");
                let aus = wurzel.join("../../target/galerie");
                std::fs::create_dir_all(&aus).unwrap();
                bild.save(aus.join(&datei)).unwrap();
                let referenz = wurzel.join("tests/snapshots").join(datei);
                if matches!(
                    std::env::var("UPDATE_SNAPSHOTS").as_deref(),
                    Ok("1" | "true")
                ) {
                    std::fs::create_dir_all(referenz.parent().unwrap()).unwrap();
                    bild.save(&referenz).unwrap();
                }
                let alt = image_laden(&referenz);
                crate::vergleich::gleich_bis_auf_rundung(
                    &bild,
                    &alt,
                    &referenz.display().to_string(),
                );
            }
        }
    }
    fn image_laden(p: &std::path::Path) -> image::RgbaImage {
        image::open(p)
            .expect("Referenz fehlt: UPDATE_SNAPSHOTS=1")
            .into_rgba8()
    }
}
