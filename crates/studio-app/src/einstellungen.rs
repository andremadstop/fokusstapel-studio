//! Einstellungen rechts: Methode, Radius, Glättung, Ausrichten, Belichtung, Format,
//! Rendern mit Fortschritt und Abbrechen über `studio_kern::render::Lauf`.
use crate::{
    app::{methode_name_in, schritt_wort_in, Aktion, App},
    texte::{Sprache, T},
};
use egui::{RichText, Vec2};
use fokus_gestaltung::{
    komponenten as k,
    stil::{self, abstand},
};
use studio_kern::{
    sitzung::{Einstellungen, Format},
    Methode, MethodenParameter,
};

/// Bereich des Belichtungsreglers in Blenden.
pub const BELICHTUNG_EV: std::ops::RangeInclusive<f32> = -3.0..=3.0;
/// JPEG-Qualität beim Umschalten auf JPEG.
pub const JPEG_STANDARD: u8 = 92;

/// Kurzerklärung je Methode (Tooltip am Segmentknopf; Deutsch, siehe [`erklaerung_in`]).
#[must_use]
pub fn erklaerung(m: Methode) -> &'static str {
    erklaerung_in(Sprache::De, m)
}

/// Kurzerklärung je Methode in der gewählten Sprache.
#[must_use]
pub fn erklaerung_in(sprache: Sprache, m: Methode) -> &'static str {
    match m {
        Methode::Gewichtet => T::ErklaerungGewichtet,
        Methode::Tiefenkarte => T::ErklaerungTiefenkarte,
        Methode::Pyramide => T::ErklaerungPyramide,
    }
    .in_(sprache)
}

/// Zeichnet das Panel.
pub fn zeigen(ui: &mut egui::Ui, app: &mut App) {
    let Some(s) = &app.sitzung else { return };
    let alt = s.einstellungen.clone();
    let mut e = alt.clone();
    let gesperrt = app.rendert();
    // Rendern bleibt unten sichtbar, auch wenn die Regler scrollen müssen.
    egui::Panel::bottom("rendern")
        .show_separator_line(false)
        .resizable(false)
        .show(ui, |ui| {
            ui.add_space(abstand::S);
            rendern(ui, app);
            ui.add_space(abstand::S);
        });
    stil::seitenleiste(ui, |ui| {
        // Regler füllen die Breite, lassen aber Platz für das Zahlenfeld daneben; sonst
        // wüchse das Panel mit jedem Bild.
        let feld = ui.spacing().interact_size.x * 2.0 + ui.spacing().item_spacing.x;
        ui.spacing_mut().slider_width = (ui.available_width() - feld).max(abstand::XXL * 2.0);
        let mut verstellt = app.regler_verstellt;
        let sprache = app.sprache;
        ui.add_enabled_ui(!gesperrt, |ui| regler(ui, &mut e, &mut verstellt, sprache));
        app.regler_verstellt = verstellt;
        crate::retusche::panel(ui, app);
    });
    if e != alt {
        if let Some(s) = &mut app.sitzung {
            s.einstellungen = e;
        }
        app.aktionen.push(Aktion::Geaendert);
    }
}

fn abschnitt(ui: &mut egui::Ui, titel: &str) {
    ui.add_space(abstand::M);
    ui.label(
        RichText::new(titel)
            .font(stil::zahl(stil::SCHRIFT_KLEIN))
            .color(stil::farben(ui.ctx()).text_leise),
    );
}

/// Zeichnet Methode, Radius, Glättung und Ausrichten.
///
/// Beim Methodenwechsel springen Radius und Glättung auf die Werkseinstellung der neuen
/// Methode ([`MethodenParameter::werkseinstellung`]), solange `verstellt` falsch ist. Wer
/// Radius oder Glättung selbst bewegt, setzt `verstellt`; ab dann bleiben seine Werte
/// beim Wechsel stehen (Default effect, ohne eigene Eingaben zu überschreiben).
fn regler(ui: &mut egui::Ui, e: &mut Einstellungen, verstellt: &mut bool, sprache: Sprache) {
    let t = |k: T| k.in_(sprache);
    // Gesperrt sind die Regler nur während des Renderns; gesperrte Bedienelemente nennen
    // den Grund, `on_hover_text` erscheint an ihnen nicht.
    let sperre = t(T::SperreWaehrendRendern);
    ui.label(RichText::new(t(T::Einstellungen)).font(stil::zahl(stil::SCHRIFT_BETONT)));
    abschnitt(ui, t(T::Methode));
    // Untereinander statt nebeneinander: Die Namen sind Wörter, nebeneinander verbreiterten
    // sie das Panel im kleinen Fenster auf Kosten der Quellbildliste.
    ui.vertical(|ui| {
        let breite = ui.available_width().max(stil::HOEHE);
        for m in [Methode::Gewichtet, Methode::Tiefenkarte, Methode::Pyramide] {
            let gewaehlt = e.regler.methode == m;
            let r = ui
                .add(
                    egui::Button::new(
                        RichText::new(methode_name_in(sprache, m)).size(stil::SCHRIFT),
                    )
                    .selected(gewaehlt)
                    .min_size(Vec2::new(breite, stil::HOEHE)),
                )
                .on_hover_text(erklaerung_in(sprache, m))
                .on_disabled_hover_text(sperre);
            if r.clicked() && e.regler.methode != m {
                e.regler = if *verstellt {
                    MethodenParameter {
                        methode: m,
                        ..e.regler
                    }
                } else {
                    MethodenParameter::werkseinstellung(m)
                };
            }
        }
    });
    abschnitt(ui, t(T::Radius));
    let radius = ui
        .add(
            egui::Slider::new(&mut e.regler.radius, MethodenParameter::RADIUS)
                .clamping(egui::SliderClamping::Always),
        )
        .on_hover_text(t(T::RadiusTipp))
        .on_disabled_hover_text(sperre);
    abschnitt(ui, t(T::Glaettung));
    let glaettung = ui
        .add(
            egui::Slider::new(&mut e.regler.glaettung, MethodenParameter::GLAETTUNG)
                .clamping(egui::SliderClamping::Always),
        )
        .on_hover_text(t(T::GlaettungTipp))
        .on_disabled_hover_text(sperre);
    if radius.changed() || glaettung.changed() {
        *verstellt = true;
    }
    abschnitt(ui, t(T::Vorbereitung));
    ui.checkbox(&mut e.ausrichten, t(T::Ausrichten))
        .on_hover_text(t(T::AusrichtenTipp))
        .on_disabled_hover_text(sperre);
    // Belichtung und Format bleiben meist beim Standard und klappen deshalb ein
    // (Progressive disclosure, Pareto). Die Kopfzeile nennt ihren Stand, damit nichts
    // verborgen verstellt ist (Recognition over recall). So passt der Pinsel bei
    // 1440 × 900 ohne Scrollen. Ausrichten bleibt sichtbar.
    ui.add_space(abstand::M);
    egui::CollapsingHeader::new(
        RichText::new(mehr_zusammenfassung_in(sprache, e)).color(stil::farben(ui.ctx()).text_leise),
    )
    .id_salt("einstellungen-mehr")
    .default_open(false)
    .show(ui, |ui| mehr(ui, e, sprache))
    .header_response
    .on_disabled_hover_text(sperre);
}

/// Kopfzeile des eingeklappten Teils (Deutsch, siehe [`mehr_zusammenfassung_in`]).
#[must_use]
pub fn mehr_zusammenfassung(e: &Einstellungen) -> String {
    mehr_zusammenfassung_in(Sprache::De, e)
}

/// Kopfzeile des eingeklappten Teils: „Mehr · TIFF“, mit Belichtung, wenn sie vom
/// Standard abweicht („Mehr · JPEG 92 · +0,5 EV“, englisch „More · JPEG 92 · +0.5 EV“).
#[must_use]
pub fn mehr_zusammenfassung_in(sprache: Sprache, e: &Einstellungen) -> String {
    let mut teile = vec![
        T::Mehr.in_(sprache).to_owned(),
        match e.format {
            Format::Tiff16 => "TIFF".to_owned(),
            Format::Png16 => "PNG".to_owned(),
            Format::Jpeg { qualitaet } => format!("JPEG {qualitaet}"),
        },
    ];
    if e.belichtung_ev.abs() >= 0.05 {
        teile.push(format!(
            "{}{}{}EV",
            if e.belichtung_ev > 0.0 { "+" } else { "−" },
            fokus_texte::fmt_zahl_in(sprache, f64::from(e.belichtung_ev.abs()), 1),
            fokus_texte::SCHMAL
        ));
    }
    teile.join(" · ")
}

fn mehr(ui: &mut egui::Ui, e: &mut Einstellungen, sprache: Sprache) {
    let t = |k: T| k.in_(sprache);
    let sperre = t(T::SperreWaehrendRendern);
    abschnitt(ui, t(T::Belichtung));
    {
        let regler = egui::Slider::new(&mut e.belichtung_ev, BELICHTUNG_EV)
            .step_by(0.1)
            .suffix(format!("{}EV", fokus_texte::SCHMAL));
        // Deutsch mit Dezimalkomma (`k::komma_regler`), Englisch mit Dezimalpunkt.
        let regler = match sprache {
            Sprache::De => k::komma_regler(regler, 1),
            Sprache::En => regler
                .custom_formatter(|w, _| fokus_texte::fmt_zahl_in(Sprache::En, w, 1))
                .custom_parser(fokus_texte::lies_zahl),
        };
        // Nur Eingaben klemmen: Werte von der Kommandozeile (bis ±20 EV) bleiben beim
        // Zeichnen unverändert (`Always` schriebe den geklemmten Wert sofort zurück).
        ui.add(regler.clamping(egui::SliderClamping::Edits))
            .on_hover_text(t(T::BelichtungTipp))
            .on_disabled_hover_text(sperre);
    }
    abschnitt(ui, t(T::Ausgabe));
    ui.horizontal(|ui| {
        for (name, f, tipp) in [
            ("TIFF", Format::Tiff16, t(T::TiffTipp)),
            ("PNG", Format::Png16, t(T::PngTipp)),
            (
                "JPEG",
                Format::Jpeg {
                    qualitaet: JPEG_STANDARD,
                },
                t(T::JpegTipp),
            ),
        ] {
            let gewaehlt = std::mem::discriminant(&e.format) == std::mem::discriminant(&f);
            if ui
                .add(
                    egui::Button::new(name)
                        .selected(gewaehlt)
                        .min_size(Vec2::new(0.0, stil::HOEHE)),
                )
                .on_hover_text(tipp)
                .on_disabled_hover_text(sperre)
                .clicked()
                && !gewaehlt
            {
                e.format = f;
            }
        }
    });
    if let Format::Jpeg { qualitaet } = &mut e.format {
        abschnitt(ui, t(T::JpegQualitaet));
        ui.add(egui::Slider::new(qualitaet, 1..=100).clamping(egui::SliderClamping::Always))
            .on_disabled_hover_text(sperre);
    }
}

fn rendern(ui: &mut egui::Ui, app: &mut App) {
    if let Some(l) = &app.lauf {
        let st = l.stand();
        let sekunden = (app.zeit - app.lauf_beginn).max(0.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "verstrichene Sekunden, nicht negativ, nur Anzeige"
        )]
        let dauer = crate::app::dauer_text(sekunden as u64);
        k::fortschritt(
            ui,
            st.anteil,
            &format!(
                "{} · {} · {dauer}",
                schritt_wort_in(app.sprache, st.schritt),
                fokus_texte::fmt_prozent_in(app.sprache, f64::from(st.anteil), 0)
            ),
        );
        ui.add_space(abstand::S);
        if k::knopf_sekundaer(ui, app.t(T::Abbrechen))
            .on_hover_text(app.t(T::RendernAbbrechenTipp))
            .clicked()
        {
            app.aktionen.push(Aktion::Abbrechen);
        }
        return;
    }
    let sperre = app.render_sperre();
    let strg_r = crate::app::kuerzel(ui.ctx(), app.sprache, &crate::app::STRG_R);
    let r = k::mit_grund(ui, sperre.is_none(), sperre.unwrap_or_default(), |ui| {
        k::knopf_primaer(ui, app.t(T::Rendern))
    });
    if r.on_hover_text(app.tf(T::RendernTipp, &[("kuerzel", &strg_r)]))
        .clicked()
    {
        app.aktionen.push(Aktion::Rendern);
    }
}
