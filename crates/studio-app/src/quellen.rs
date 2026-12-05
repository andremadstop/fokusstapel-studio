//! Quellbildliste links: Haken, Miniatur, Nummer, Schärfebalken (relativ zum schärfsten
//! Bild der Reihe, siehe [`balkenanteil`]). Klick zeigt groß,
//! Rechtsklick „Nur dieses“ und „Ab hier aus“. Miniaturen und Schärfe kommen aus dem
//! Arbeitsthread über `studio_kern::vorschau`.
use crate::{
    app::{Aktion, App},
    arbeiter::Auftrag,
    texte::{fremdtext, T},
    texturen::Laden,
};
use egui::{RichText, Sense, Vec2};
use fokus_gestaltung::{
    komponenten as k,
    stil::{self, abstand},
};
use studio_kern::sitzung::{Quellbild, Sitzung};

/// Lange Kante der angeforderten Miniatur (für bis zu 2× Bildschirmskalierung).
pub const MINIATUR_KANTE: u32 = 128;
/// Höhe einer Zeile.
pub const ZEILE: f32 = stil::HOEHE_HAUPT;
/// Anzeigegröße der Miniatur.
pub const MINIATUR: Vec2 = Vec2::new(56.0, 40.0);
/// Breite des Schärfebalkens.
pub const BALKEN: f32 = 56.0;

/// Füllung des Schärfebalkens: Wert relativ zum schärfsten Bild der Reihe.
///
/// Der Kern misst absolut (Anteil scharfer Fläche). An echten Reihen vor dunklem Grund
/// liegen alle Werte bei 0–4 %, absolut gezeichnet wären alle Balken leer. Relativ
/// zeigt die Liste auf einen Blick, wo die Schärfe durch die Reihe wandert, und das
/// schärfste Bild hebt sich ab (Von Restorff). Ohne messbare Schärfe (Höchstwert 0)
/// bleiben alle Balken leer.
#[must_use]
pub fn balkenanteil(wert: f32, hoechster: f32) -> f32 {
    if hoechster > 0.0 && hoechster.is_finite() && wert.is_finite() {
        (wert / hoechster).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Höchster gemessener Schärfewert der Reihe (0, wenn noch keiner da ist).
#[must_use]
pub fn hoechste_schaerfe(s: &Sitzung) -> f32 {
    s.quellen
        .iter()
        .filter_map(|q| q.schaerfe)
        .fold(0.0, f32::max)
}

/// Nur Bild `i` aktiv; ein Index hinter dem Ende ändert nichts.
pub fn nur_dieses(s: &mut Sitzung, i: usize) {
    if i >= s.quellen.len() {
        return;
    }
    for (j, q) in s.quellen.iter_mut().enumerate() {
        q.aktiv = j == i;
    }
}

/// Bild `i` und alle folgenden aus; davor bleibt unverändert.
pub fn ab_hier_aus(s: &mut Sitzung, i: usize) {
    for q in s.quellen.iter_mut().skip(i) {
        q.aktiv = false;
    }
}

/// Alle an oder aus.
pub fn alle(s: &mut Sitzung, an: bool) {
    for q in &mut s.quellen {
        q.aktiv = an;
    }
}

/// Zeichnet die Liste.
pub fn zeigen(ui: &mut egui::Ui, app: &mut App) {
    let f = stil::farben(ui.ctx());
    let Some(s) = &app.sitzung else { return };
    let (aktiv, gesamt) = (
        s.quellen.iter().filter(|q| q.aktiv).count(),
        s.quellen.len(),
    );
    ui.horizontal(|ui| {
        ui.label(RichText::new(app.t(T::HilfeQuellbilder)).font(stil::zahl(stil::SCHRIFT_BETONT)));
        ui.label(
            RichText::new(format!("{aktiv}/{gesamt}"))
                .font(stil::tabellenzahl(stil::SCHRIFT_KLEIN))
                .color(f.text_leise),
        )
        .on_hover_text(app.t(T::AktiveVonAllen));
    });
    let hoechster = hoechste_schaerfe(s);
    let mut neu: Option<Aenderung> = None;
    ui.horizontal(|ui| {
        // Gesperrt sagt der Knopf, warum.
        if k::mit_grund(ui, aktiv < gesamt, app.t(T::AlleSchonAn), |ui| {
            ui.button(app.t(T::AlleAn))
        })
        .on_hover_text(app.t(T::AlleAnTipp))
        .clicked()
        {
            neu = Some(Box::new(|s| alle(s, true)));
        }
        if k::mit_grund(ui, aktiv > 0, app.t(T::AlleSchonAus), |ui| {
            ui.button(app.t(T::AlleAus))
        })
        .on_hover_text(app.t(T::AlleAusTipp))
        .clicked()
        {
            neu = Some(Box::new(|s| alle(s, false)));
        }
    });
    ui.add_space(abstand::XS);
    egui::ScrollArea::vertical()
        .id_salt("quellen")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = abstand::XS;
            for i in 0..gesamt {
                if let Some(aenderung) = zeile(ui, app, i, hoechster) {
                    neu = Some(aenderung);
                }
            }
        });
    if let (Some(aenderung), Some(s)) = (neu, &mut app.sitzung) {
        aenderung(s);
        app.aktionen.push(Aktion::Geaendert);
    }
}

type Aenderung = Box<dyn FnOnce(&mut Sitzung)>;

fn zeile(ui: &mut egui::Ui, app: &mut App, i: usize, hoechster: f32) -> Option<Aenderung> {
    let farben = stil::farben(ui.ctx());
    let quelle = app.sitzung.as_ref()?.quellen.get(i)?.clone();
    let gewaehlt = app.auswahl == Some(i);
    let nummer = format!("{:03}", i + 1);
    let mut aenderung: Option<Aenderung> = None;

    let (rect, antwort) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ZEILE), Sense::click());
    if gewaehlt {
        ui.painter()
            .rect_filled(rect, stil::RADIUS, stil::mit_deckkraft(farben.akzent, 48));
        ui.painter().rect_stroke(
            rect,
            stil::RADIUS,
            egui::Stroke::new(stil::STRICH, farben.akzent),
            egui::StrokeKind::Inside,
        );
    } else if antwort.hovered() {
        ui.painter()
            .rect_filled(rect, stil::RADIUS, farben.flaeche_hover);
    }
    let mut innen = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(abstand::S, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let mut haken = quelle.aktiv;
    let kasten = innen
        .add(egui::Checkbox::without_text(&mut haken))
        .on_hover_text(app.t(T::BeimRendernVerwenden));
    let name = app.tf(T::QuellbildVerwenden, &[("nr", &nummer)]);
    kasten.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, haken, &name));
    if kasten.changed() {
        aenderung = Some(Box::new(move |s| {
            if let Some(q) = s.quellen.get_mut(i) {
                q.aktiv = haken;
            }
        }));
    }
    miniatur(&mut innen, app, &quelle, i);
    innen.label(
        RichText::new(&nummer)
            .font(stil::tabellenzahl(stil::SCHRIFT))
            .color(if quelle.aktiv {
                farben.text
            } else {
                farben.text_leise
            }),
    );
    schaerfebalken(&mut innen, app, &quelle, hoechster);

    let antwort = antwort.on_hover_text(quelle.pfad.display().to_string());
    if antwort.clicked() {
        app.aktionen.push(Aktion::QuelleWaehlen(i));
    }
    antwort.context_menu(|ui| {
        if ui.button(app.t(T::NurDieses)).clicked() {
            aenderung = Some(Box::new(move |s| nur_dieses(s, i)));
            ui.close();
        }
        if ui.button(app.t(T::AbHierAus)).clicked() {
            aenderung = Some(Box::new(move |s| ab_hier_aus(s, i)));
            ui.close();
        }
    });
    if gewaehlt && app.auswahl_neu {
        antwort.scroll_to_me(None);
        app.auswahl_neu = false;
    }
    aenderung
}

fn miniatur(ui: &mut egui::Ui, app: &mut App, quelle: &Quellbild, i: usize) {
    let farben = stil::farben(ui.ctx());
    let sprache = app.sprache;
    let (rect, _) = ui.allocate_exact_size(MINIATUR, Sense::hover());
    let tint = if quelle.aktiv {
        stil::BILD_UNGETOENT
    } else {
        stil::mit_deckkraft(stil::BILD_UNGETOENT, 90)
    };
    match app
        .texturen
        .miniatur(&mut app.arbeiter, &quelle.pfad, MINIATUR_KANTE)
    {
        Laden::Fertig(t) => {
            let g = t.size_vec2();
            let massstab = (MINIATUR.x / g.x).min(MINIATUR.y / g.y);
            ui.painter().image(
                t.id(),
                egui::Rect::from_center_size(rect.center(), g * massstab),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                tint,
            );
        }
        Laden::Laedt => {
            ui.painter()
                .rect_filled(rect, stil::RADIUS_KLEIN, farben.flaeche_vertieft);
        }
        Laden::Fehler(fehler) => {
            ui.painter()
                .rect_filled(rect, stil::RADIUS_KLEIN, farben.flaeche_vertieft);
            ui.interact(rect, ui.scope_id().with(("miniatur", i)), Sense::hover())
                .on_hover_text(
                    T::KeineMiniatur.f(sprache, &[("fehler", &fremdtext(sprache, fehler))]),
                );
        }
    }
}

fn schaerfebalken(ui: &mut egui::Ui, app: &mut App, quelle: &Quellbild, hoechster: f32) {
    let farben = stil::farben(ui.ctx());
    if quelle.schaerfe.is_none()
        && !app.schaerfe_angefordert.contains(&quelle.pfad)
        && !app.schaerfe_fehler.contains_key(&quelle.pfad)
    {
        app.schaerfe_angefordert.insert(quelle.pfad.clone());
        app.arbeiter.einreihen(Auftrag::Schaerfe {
            pfad: quelle.pfad.clone(),
        });
    }
    // Schmale Liste: der Balken gibt nach, statt abgeschnitten zu werden.
    let breite = ui.available_width().clamp(abstand::XL, BALKEN);
    let (rect, antwort) = ui.allocate_exact_size(Vec2::new(breite, abstand::S), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, stil::RADIUS_KLEIN, farben.flaeche_vertieft);
    let hinweis = match (quelle.schaerfe, app.schaerfe_fehler.get(&quelle.pfad)) {
        (Some(v), _) => {
            let mut voll = rect;
            voll.set_width(rect.width() * balkenanteil(v, hoechster));
            p.rect_filled(voll, stil::RADIUS_KLEIN, farben.schaerfe);
            let s = app.sprache;
            T::Scharf.f(
                s,
                &[
                    ("anteil", &fokus_texte::fmt_prozent_in(s, f64::from(v), 1)),
                    (
                        "relativ",
                        &fokus_texte::fmt_prozent_in(s, f64::from(balkenanteil(v, hoechster)), 0),
                    ),
                ],
            )
        }
        (None, Some(e)) => app.tf(T::SchaerfeNichtMessbar, &[("fehler", &app.fremd(e))]),
        (None, None) => app.t(T::SchaerfeWirdGemessen).to_owned(),
    };
    p.rect_stroke(
        rect,
        stil::RADIUS_KLEIN,
        egui::Stroke::new(stil::STRICH, farben.rahmen),
        egui::StrokeKind::Inside,
    );
    antwort.on_hover_text(hinweis);
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_kern::sitzung::Einstellungen;

    fn sitzung(n: usize) -> Sitzung {
        Sitzung {
            ordner: "/synthetisch".into(),
            arbeitsordner: "/synthetisch/.fokusstapel-studio".into(),
            quellen: (0..n)
                .map(|i| Quellbild {
                    pfad: format!("/synthetisch/{i:03}.png").into(),
                    aktiv: true,
                    schaerfe: None,
                    zeit: None,
                })
                .collect(),
            einstellungen: Einstellungen::default(),
            ergebnisse: Vec::new(),
        }
    }
    fn haken(s: &Sitzung) -> Vec<bool> {
        s.quellen.iter().map(|q| q.aktiv).collect()
    }

    #[test]
    fn balken_relativ_zum_schaerfsten_bild() {
        let mut s = sitzung(4);
        assert!(
            hoechste_schaerfe(&s).abs() < f32::EPSILON,
            "noch nichts gemessen"
        );
        // Werte wie in einer echten Reihe vor dunklem Grund (0–4 %).
        for (q, v) in s.quellen.iter_mut().zip([0.0, 0.009, 0.036, 0.018]) {
            q.schaerfe = Some(v);
        }
        let h = hoechste_schaerfe(&s);
        assert!((h - 0.036).abs() < 1e-6);
        assert!((balkenanteil(0.036, h) - 1.0).abs() < 1e-6);
        assert!((balkenanteil(0.018, h) - 0.5).abs() < 1e-6);
        assert!(balkenanteil(0.0, h).abs() < f32::EPSILON);
        // Ohne messbare Schärfe bleibt der Balken leer statt voll oder NaN.
        assert!(balkenanteil(0.0, 0.0).abs() < f32::EPSILON);
        assert!(balkenanteil(f32::NAN, h).abs() < f32::EPSILON);
    }

    #[test]
    fn nur_dieses_und_ab_hier_aus() {
        let mut s = sitzung(5);
        ab_hier_aus(&mut s, 3);
        assert_eq!(haken(&s), [true, true, true, false, false]);
        nur_dieses(&mut s, 4);
        assert_eq!(haken(&s), [false, false, false, false, true]);
        alle(&mut s, true);
        ab_hier_aus(&mut s, 0);
        assert_eq!(haken(&s), [false; 5]);
        // Index hinter dem Ende ändert nichts und stürzt nicht.
        alle(&mut s, true);
        ab_hier_aus(&mut s, 9);
        nur_dieses(&mut s, 9);
        assert_eq!(haken(&s), [true; 5]);
    }
}
