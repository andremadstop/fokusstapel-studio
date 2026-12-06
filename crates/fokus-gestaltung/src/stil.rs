//! Designsystem: die eine Quelle aller Gestaltungswerte (Regeln DS-01…07, erklärt in `docs/style.md`).
//!
//! Drei Ebenen nach dem Design-Tokens-Format: [`roh`] hält die Rohfarben nach Farbton, ein
//! [`Farbsatz`] ordnet ihnen Rollen zu (DS-02), und die Konstanten unten sind die Rollen des
//! Betriebssatzes [`DUNKEL`]. Dunkel, damit das Bild die hellste Fläche ist und die
//! Oberfläche die Beurteilung von Helligkeit und Farbe nicht stört. [`HELL`]
//! ist der geprüfte zweite Satz derselben Rollen.
//!
//! Signalfarben nur für Abweichungen (DS-06): Schärfe markiert Fuchsie, der Akzent das, was
//! gerade läuft oder gewählt ist.
use egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle,
};
use std::sync::Arc;

/// Rohfarben nach Farbton. Nur [`Farbsatz`]-Einträge verweisen hierauf (Alias-Ebene).
pub mod roh {
    use egui::Color32;
    pub const SCHIEFER_950: Color32 = Color32::from_rgb(22, 27, 32);
    pub const SCHIEFER_900: Color32 = Color32::from_rgb(29, 35, 41);
    pub const SCHIEFER_850: Color32 = Color32::from_rgb(37, 44, 51);
    pub const SCHIEFER_800: Color32 = Color32::from_rgb(47, 55, 64);
    pub const SCHIEFER_700: Color32 = Color32::from_rgb(62, 72, 83);
    pub const SCHIEFER_500: Color32 = Color32::from_rgb(120, 130, 142);
    pub const SCHIEFER_400: Color32 = Color32::from_rgb(155, 165, 175);
    pub const SCHIEFER_600: Color32 = Color32::from_rgb(84, 90, 98);
    pub const SCHIEFER_100: Color32 = Color32::from_rgb(28, 32, 36);
    pub const PAPIER: Color32 = Color32::from_rgb(237, 231, 220);
    pub const PAPIER_HELL: Color32 = Color32::from_rgb(255, 253, 250);
    pub const PAPIER_GRUND: Color32 = Color32::from_rgb(246, 243, 238);
    pub const PAPIER_ERHABEN: Color32 = Color32::from_rgb(233, 228, 220);
    pub const PAPIER_LINIE: Color32 = Color32::from_rgb(214, 207, 196);
    pub const PAPIER_RAHMEN: Color32 = Color32::from_rgb(122, 116, 108);
    pub const FUCHSIE: Color32 = Color32::from_rgb(240, 85, 154);
    pub const FUCHSIE_TIEF: Color32 = Color32::from_rgb(176, 30, 104);
    pub const FUCHSIE_ZART: Color32 = Color32::from_rgb(236, 150, 195);
    pub const POLLEN: Color32 = Color32::from_rgb(242, 193, 78);
    pub const POLLEN_TIEF: Color32 = Color32::from_rgb(138, 94, 0);
    pub const SALBEI: Color32 = Color32::from_rgb(140, 199, 166);
    pub const SALBEI_TIEF: Color32 = Color32::from_rgb(30, 112, 70);
    pub const ROST: Color32 = Color32::from_rgb(255, 122, 89);
    pub const ROST_TIEF: Color32 = Color32::from_rgb(180, 50, 20);
    pub const WEINROT: Color32 = Color32::from_rgb(68, 43, 42);
    pub const LACHS_HELL: Color32 = Color32::from_rgb(252, 232, 226);
    pub const EISBLAU: Color32 = Color32::from_rgb(110, 220, 255);
    pub const EISBLAU_TIEF: Color32 = Color32::from_rgb(0, 110, 150);
    pub const WEISS: Color32 = Color32::WHITE;
    pub const SCHWARZ: Color32 = Color32::BLACK;
}

/// Farbrollen (DS-02, DS-06). Beide Sätze belegen jede Rolle; Kontraste prüft
/// `bf_03_bf_04_kontraste_in_beiden_saetzen`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Farbsatz {
    /// Fensterhintergrund und Seitenleisten.
    pub hintergrund: Color32,
    /// Karten, Fenster, Meldungsfläche ohne Meldung.
    pub flaeche: Color32,
    /// Bedienelemente in Ruhe, hervorgehobene Kästen.
    pub flaeche_erhaben: Color32,
    /// Bedienelement unter dem Zeiger.
    pub flaeche_hover: Color32,
    /// Eingabefelder, Bildgrund.
    pub flaeche_vertieft: Color32,
    /// Grenzen von Bedienelementen und Zustandsgrafiken (≥ 3 : 1, BF-04).
    pub rahmen: Color32,
    /// Reine Zierlinien und Trenner (von BF-04 ausgenommen).
    pub trenner: Color32,
    pub text: Color32,
    /// Nebentext, Einheiten, deaktivierte Beschriftung (≥ 4,5 : 1).
    pub text_leise: Color32,
    /// Was gerade läuft oder gewählt ist; Fokusrahmen.
    pub akzent: Color32,
    /// Text auf einer Akzent-Füllung.
    pub text_auf_akzent: Color32,
    /// Schärfe: Markierung scharfer Bereiche, Schärfekurve.
    pub schaerfe: Color32,
    /// Text auf einer Schärfe-Füllung.
    pub text_auf_schaerfe: Color32,
    /// Füllung von Fortschrittsbalken mit Text darauf; `text` darauf ≥ 4,5 : 1.
    pub fortschritt: Color32,
    pub zustand_ok: Color32,
    pub zustand_hinweis: Color32,
    pub zustand_warnung: Color32,
    pub zustand_halt: Color32,
    /// Grund der Meldungsfläche, solange eine Meldung steht.
    pub meldung_grund: Color32,
}

/// Betriebssatz.
pub const DUNKEL: Farbsatz = Farbsatz {
    hintergrund: roh::SCHIEFER_900,
    flaeche: roh::SCHIEFER_850,
    flaeche_erhaben: roh::SCHIEFER_800,
    flaeche_hover: roh::SCHIEFER_700,
    flaeche_vertieft: roh::SCHIEFER_950,
    rahmen: roh::SCHIEFER_500,
    trenner: roh::SCHIEFER_700,
    text: roh::PAPIER,
    text_leise: roh::SCHIEFER_400,
    akzent: roh::POLLEN,
    text_auf_akzent: roh::SCHIEFER_900,
    schaerfe: roh::FUCHSIE,
    text_auf_schaerfe: roh::SCHIEFER_900,
    fortschritt: roh::FUCHSIE_TIEF,
    zustand_ok: roh::SALBEI,
    zustand_hinweis: roh::EISBLAU,
    zustand_warnung: roh::POLLEN,
    zustand_halt: roh::ROST,
    meldung_grund: roh::WEINROT,
};

/// Zweiter Satz derselben Rollen (DS-07), geprüft, in der App noch nicht wählbar.
pub const HELL: Farbsatz = Farbsatz {
    hintergrund: roh::PAPIER_GRUND,
    flaeche: roh::PAPIER_HELL,
    flaeche_erhaben: roh::PAPIER_ERHABEN,
    flaeche_hover: roh::PAPIER_LINIE,
    flaeche_vertieft: roh::WEISS,
    rahmen: roh::PAPIER_RAHMEN,
    trenner: roh::PAPIER_LINIE,
    text: roh::SCHIEFER_100,
    text_leise: roh::SCHIEFER_600,
    akzent: roh::POLLEN_TIEF,
    text_auf_akzent: roh::PAPIER_HELL,
    schaerfe: roh::FUCHSIE_TIEF,
    text_auf_schaerfe: roh::PAPIER_HELL,
    fortschritt: roh::FUCHSIE_ZART,
    zustand_ok: roh::SALBEI_TIEF,
    zustand_hinweis: roh::EISBLAU_TIEF,
    zustand_warnung: roh::POLLEN_TIEF,
    zustand_halt: roh::ROST_TIEF,
    meldung_grund: roh::LACHS_HELL,
};

/// Farbsatz zum Thema des Kontexts; Katalog-Komponenten lesen ihre Farben hierüber.
#[must_use]
pub fn farben(ctx: &egui::Context) -> Farbsatz {
    match ctx.theme() {
        egui::Theme::Dark => DUNKEL,
        egui::Theme::Light => HELL,
    }
}

// Rollen des Betriebssatzes als Konstanten für den Bestand.
pub const HINTERGRUND: Color32 = DUNKEL.hintergrund;
pub const FLAECHE: Color32 = DUNKEL.flaeche;
pub const FLAECHE_ERHABEN: Color32 = DUNKEL.flaeche_erhaben;
pub const RAHMEN: Color32 = DUNKEL.rahmen;
pub const TRENNER: Color32 = DUNKEL.trenner;
pub const TEXT: Color32 = DUNKEL.text;
pub const TEXT_LEISE: Color32 = DUNKEL.text_leise;
pub const AKZENT: Color32 = DUNKEL.akzent;
pub const SCHAERFE: Color32 = DUNKEL.schaerfe;
pub const FORTSCHRITT: Color32 = DUNKEL.fortschritt;
pub const ZUSTAND_OK: Color32 = DUNKEL.zustand_ok;
pub const ZUSTAND_WARNUNG: Color32 = DUNKEL.zustand_warnung;
pub const ZUSTAND_HALT: Color32 = DUNKEL.zustand_halt;
pub const MELDUNG_GRUND: Color32 = DUNKEL.meldung_grund;

// Bildnahe Rollen: gelten in beiden Sätzen, weil das Live-Bild seine eigene Helligkeit hat.
/// Bild ohne Einfärbung zeichnen (Multiplikator Weiß).
pub const BILD_UNGETOENT: Color32 = roh::WEISS;
/// Grund hinter einem Bild, das die Fläche nicht füllt.
pub const BILD_GRUND: Color32 = roh::SCHWARZ;
/// Text und Hilfslinien direkt über dem Bild, nur auf [`BILD_PLATTE`] (DS-15).
pub const BILD_TEXT: Color32 = roh::WEISS;
/// Deckende Unterlage für Text über dem Bild (DS-15).
pub const BILD_PLATTE: Color32 = Color32::from_black_alpha(160);
/// Abdunkeln außerhalb eines gewählten Bildausschnitts.
pub const BILD_ABDUNKELN: Color32 = Color32::from_black_alpha(110);
/// Feine Hilfslinien über dem Bild (Zoom-Raster); Weiß mit Deckkraft 180, vormultipliziert.
pub const BILD_HILFSLINIE: Color32 = Color32::from_rgba_premultiplied(180, 180, 180, 180);
/// Kurven und Punkte in Diagrammen.
pub const DIAGRAMM: Color32 = roh::EISBLAU;

/// Token mit eigener Deckkraft (z. B. Auswahlmaske), ohne neue Farbe zu erfinden.
#[must_use]
pub fn mit_deckkraft(farbe: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(farbe.r(), farbe.g(), farbe.b(), alpha)
}

/// Abstandsskala auf dem 4-Punkt-Raster (DS-03).
pub mod abstand {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
    pub const SKALA: [f32; 7] = [XXS, XS, S, M, L, XL, XXL];
}

/// Innenrand aus der Skala (egui rechnet Ränder in ganzen Punkten).
#[must_use]
pub const fn rand(waagrecht: f32, senkrecht: f32) -> Margin {
    Margin::symmetric(waagrecht as i8, senkrecht as i8)
}

/// Zielhöhen für Bedienelemente (DS-04, WCAG 2.5.8 ≥ 24).
pub const HOEHE_KLEIN: f32 = 24.0;
pub const HOEHE: f32 = 36.0;
pub const HOEHE_HAUPT: f32 = 44.0;

/// Strichstärke von Rahmen; Rand plus Strich ergibt einen Skalenwert.
pub const STRICH: f32 = 1.0;

/// Eckenradien.
pub const RADIUS_KLEIN: u8 = 4;
pub const RADIUS: u8 = 8;
pub const RADIUS_GROSS: u8 = 12;

/// Typoskala, fünf Stufen (DS-05). Ziffern: Atkinson Hyperlegible Next hat Tabellenziffern
/// als OpenType-Merkmal, egui 0.37 schaltet Merkmale nicht ein.
pub const SCHRIFT_KLEIN: f32 = 14.0;
pub const SCHRIFT: f32 = 17.0;
pub const SCHRIFT_BETONT: f32 = 20.0;
pub const SCHRIFT_TITEL: f32 = 24.0;
pub const SCHRIFT_KENNZAHL: f32 = 28.0;
/// Ziffern der Laufanzeige, lesbar aus 2 m. Bewusst außerhalb der Typoskala:
/// nur für Position und Restzeit im Lauf, nie für Text.
pub const SCHRIFT_FERN: f32 = 64.0;
pub const TYPOSKALA: [f32; 5] = [
    SCHRIFT_KLEIN,
    SCHRIFT,
    SCHRIFT_BETONT,
    SCHRIFT_TITEL,
    SCHRIFT_KENNZAHL,
];

/// Dauer der egui-Übergänge (Klappen, Hover); flach, keine Zieranimation (DS-12).
pub const DAUER_UEBERGANG: f32 = 1.0 / 12.0;

/// WCAG-2.2-Kontrastverhältnis (relative Luminanz), für Tests und Galerie.
#[must_use]
pub fn kontrast(a: Color32, b: Color32) -> f32 {
    fn kanal(v: u8) -> f32 {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    let l = |c: Color32| 0.2126 * kanal(c.r()) + 0.7152 * kanal(c.g()) + 0.0722 * kanal(c.b());
    let (h, d) = (l(a).max(l(b)), l(a).min(l(b)));
    (h + 0.05) / (d + 0.05)
}

pub const FETT: &str = "fett";

pub fn zahl(groesse: f32) -> FontId {
    FontId::new(groesse, FontFamily::Name(FETT.into()))
}

/// Tabellarische Ziffern für Messwerte und Zähler. Separat, damit die übrige Schrift
/// ihre Geometrie behält.
#[must_use]
pub fn tabellenzahl(groesse: f32) -> FontId {
    FontId::monospace(groesse)
}

/// Betriebsart: Schriften, Maße und der dunkle Satz.
pub fn einrichten(ctx: &egui::Context) {
    einrichten_mit(ctx, egui::Theme::Dark);
}

/// Wie [`einrichten`], aber mit wählbarem Thema; beide Sätze werden hinterlegt.
pub fn einrichten_mit(ctx: &egui::Context, thema: egui::Theme) {
    let mut schriften = FontDefinitions::default();
    schriften.font_data.insert(
        "atkinson".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/AtkinsonHyperlegibleNext-400.ttf"
        ))),
    );
    schriften.font_data.insert(
        "atkinson-fett".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/AtkinsonHyperlegibleNext-700.ttf"
        ))),
    );
    let mut fett = vec!["atkinson-fett".to_owned()];
    // Pfeile und Symbole aus den mitgelieferten egui-Schriften.
    fett.extend(
        schriften.families[&FontFamily::Proportional]
            .iter()
            .cloned(),
    );
    // egui legt die Familie immer an; fehlte sie, beginnt sie hier mit Atkinson.
    schriften
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "atkinson".into());
    schriften
        .families
        .insert(FontFamily::Name(FETT.into()), fett);
    ctx.set_fonts(schriften);

    ctx.set_theme(thema);
    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = true;
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(SCHRIFT_KLEIN)),
            (TextStyle::Body, FontId::proportional(SCHRIFT)),
            (TextStyle::Button, FontId::proportional(SCHRIFT)),
            (TextStyle::Heading, zahl(SCHRIFT_TITEL)),
            (TextStyle::Monospace, FontId::monospace(SCHRIFT_KLEIN)),
        ]
        .into();
        s.wrap_mode = Some(egui::TextWrapMode::Wrap);
        s.animation_time = DAUER_UEBERGANG;
        s.spacing.item_spacing = egui::vec2(abstand::S, abstand::S);
        s.spacing.button_padding = egui::vec2(abstand::M, abstand::S);
        s.spacing.interact_size.y = HOEHE;
    });
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        farbsatz_setzen(&mut s.visuals, &DUNKEL)
    });
    ctx.style_mut_of(egui::Theme::Light, |s| {
        farbsatz_setzen(&mut s.visuals, &HELL)
    });
}

/// Überträgt die Rollen auf egui-`Visuals` (Zustände `noninteractive` … `open`, DS-09).
fn farbsatz_setzen(v: &mut egui::Visuals, f: &Farbsatz) {
    v.dark_mode = *f == DUNKEL;
    v.override_text_color = Some(f.text);
    v.panel_fill = f.hintergrund;
    v.window_fill = f.flaeche;
    v.extreme_bg_color = f.flaeche_vertieft;
    v.faint_bg_color = f.flaeche;
    v.window_stroke = Stroke::new(1.0, f.trenner);
    v.window_corner_radius = CornerRadius::same(RADIUS_GROSS);
    v.selection.bg_fill = f.akzent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.5, f.akzent);
    v.hyperlink_color = f.akzent;
    v.warn_fg_color = f.zustand_warnung;
    v.error_fg_color = f.zustand_halt;
    let r = CornerRadius::same(RADIUS);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = f.flaeche;
    w.noninteractive.bg_stroke = Stroke::new(1.0, f.trenner);
    w.noninteractive.fg_stroke = Stroke::new(1.0, f.text_leise);
    w.inactive.bg_fill = f.flaeche_erhaben;
    w.inactive.weak_bg_fill = f.flaeche_erhaben;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, f.text);
    w.inactive.corner_radius = r;
    w.hovered.bg_fill = f.flaeche_hover;
    w.hovered.weak_bg_fill = f.flaeche_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, f.rahmen);
    w.hovered.fg_stroke = Stroke::new(1.0, f.text);
    w.hovered.corner_radius = r;
    w.active.bg_fill = f.akzent.gamma_multiply(0.5);
    w.active.weak_bg_fill = f.akzent.gamma_multiply(0.5);
    w.active.bg_stroke = Stroke::new(1.0, f.akzent);
    w.active.fg_stroke = Stroke::new(1.0, f.text);
    w.active.corner_radius = r;
    w.open.corner_radius = r;
}

/// Eigener Knopf für längere Diagnosen und Pfade; kopiert den vollständigen Text.
pub fn kopieren(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let r = ui.small_button("Kopieren");
    if r.clicked() {
        ui.ctx().copy_text(text.to_owned());
    }
    r
}

/// Begrenzte Höhe und eigene Scroll-ID für den rechten Ablauf.
pub fn seitenleiste(
    ui: &mut egui::Ui,
    inhalt: impl FnOnce(&mut egui::Ui),
) -> egui::scroll_area::ScrollAreaOutput<()> {
    egui::ScrollArea::vertical()
        .id_salt("ablauf-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            inhalt(ui);
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bf_03_bf_04_kontraste_in_beiden_saetzen() {
        for (name, f) in [("Dunkel", DUNKEL), ("Hell", HELL)] {
            let flaechen = [
                ("hintergrund", f.hintergrund),
                ("flaeche", f.flaeche),
                ("flaeche_erhaben", f.flaeche_erhaben),
                ("flaeche_vertieft", f.flaeche_vertieft),
            ];
            let mut text = vec![("text", f.text), ("text_leise", f.text_leise)];
            text.extend([
                ("zustand_ok", f.zustand_ok),
                ("zustand_warnung", f.zustand_warnung),
                ("zustand_halt", f.zustand_halt),
                ("akzent", f.akzent),
            ]);
            for (t, tf) in &text {
                for (g, gf) in flaechen.iter().chain([&("meldung_grund", f.meldung_grund)]) {
                    let k = kontrast(*tf, *gf);
                    assert!(k >= 4.5, "{name}: {t} auf {g} nur {k:.2} : 1");
                }
            }
            for (t, tf, g) in [
                ("text_auf_akzent", f.text_auf_akzent, f.akzent),
                ("text_auf_schaerfe", f.text_auf_schaerfe, f.schaerfe),
                ("text auf fortschritt", f.text, f.fortschritt),
            ] {
                let k = kontrast(tf, g);
                assert!(k >= 4.5, "{name}: {t} nur {k:.2} : 1");
            }
            for (t, tf) in [
                ("rahmen", f.rahmen),
                ("schaerfe", f.schaerfe),
                ("zustand_hinweis", f.zustand_hinweis),
            ] {
                for (g, gf) in &flaechen {
                    let k = kontrast(tf, *gf);
                    assert!(k >= 3.0, "{name}: {t} gegen {g} nur {k:.2} : 1");
                }
            }
        }
    }

    #[test]
    fn kontrastformel_stimmt_an_den_enden() {
        assert!((kontrast(roh::WEISS, roh::SCHWARZ) - 21.0).abs() < 0.01);
        assert!((kontrast(TEXT, TEXT) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn ds_03_ds_04_ds_05_skalen() {
        for a in abstand::SKALA {
            assert_eq!(a % 2.0, 0.0, "{a} nicht auf dem Raster");
        }
        assert!(TYPOSKALA.len() <= 5);
        assert!(TYPOSKALA.windows(2).all(|w| w[0] < w[1]));
        for thema in [egui::Theme::Dark, egui::Theme::Light] {
            let ctx = egui::Context::default();
            einrichten_mit(&ctx, thema);
            let s = ctx.style_of(thema);
            assert!(s.spacing.interact_size.y >= HOEHE_KLEIN);
            assert_eq!(s.spacing.item_spacing.x, abstand::S);
            assert_eq!(s.visuals.panel_fill, farben(&ctx).hintergrund);
        }
    }

    #[test]
    fn kopierknopf_liefert_vollstaendigen_text_an_die_zwischenablage() {
        let ctx = egui::Context::default();
        einrichten(&ctx);
        let text = "Ein langer Fehler mit einem /synthetischen/pfad";
        let mut pos = egui::Pos2::ZERO;
        let mut aus = ctx.run_ui(egui::RawInput::default(), |ui| {
            pos = kopieren(ui, text).rect.center();
        });
        aus.textures_delta.clear();
        assert!(
            ctx.style_of(egui::Theme::Dark)
                .interaction
                .selectable_labels
        );
        let mut kopiert = false;
        for pressed in [true, false] {
            let mut aus = ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    kopieren(ui, text);
                },
            );
            kopiert |= aus
                .platform_output
                .commands
                .iter()
                .any(|c| matches!(c,egui::OutputCommand::CopyText(t) if t==text));
            aus.textures_delta.clear();
        }
        assert!(kopiert);
    }
    #[test]
    fn mausrad_scrollt_die_begrenzte_seitenleiste_mit_langem_fehler() {
        let ctx = egui::Context::default();
        let mut offset = 0.0;
        for n in 0..5 {
            let mut events = vec![egui::Event::PointerMoved(egui::pos2(80.0, 80.0))];
            if n == 2 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    delta: egui::vec2(0.0, -200.0),
                    modifiers: egui::Modifiers::default(),
                });
            }
            let mut aus = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 250.0),
                    )),
                    time: Some(n as f64 * 0.1),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let a = seitenleiste(ui, |ui| {
                        for _ in 0..50 {
                            ui.label("Lange Fehlerdiagnose; Wegweiser darunter");
                        }
                        ui.label("Als Nächstes");
                    });
                    assert!(a.content_size.y > a.inner_rect.height());
                    offset = a.state.clamped_offset().y;
                },
            );
            aus.textures_delta.clear();
        }
        assert!(offset > 0.0, "Mausrad hat nicht gescrollt");
    }
}
