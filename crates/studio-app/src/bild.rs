//! Bildfläche in der Mitte: gewähltes Quellbild oder Ergebnis, Zoom zur Maus, Ziehen,
//! Einpassen/100 %, Lupe und Vorher/Nachher-Teiler (aktives Ergebnis links, gewähltes
//! Quellbild rechts). Großbilder liegen als Kacheln auf der GPU (siehe [`crate::texturen`]),
//! geladen wird im Arbeitsthread. Zoom- und Lupenrechnung wie `fokus_gestaltung::bild`.
use crate::{
    app::{kurzname_in, Aktion, Anzeige, App},
    texte::{fremdtext, Sprache, T},
    texturen::{Grosstextur, Laden},
};
use egui::{Pos2, Rect, RichText, Sense, Vec2};
use fokus_gestaltung::{
    bild::{Blick, Kachel},
    komponenten as k,
    stil::{self, abstand},
};
use std::path::PathBuf;

/// Kantenlänge der Lupe in Punkten.
pub const LUPE: f32 = 180.0;
/// Größter Zoom (Bildschirmpixel je Bildpixel).
pub const ZOOM_MAX: f32 = 16.0;
/// Fangbreite des Teilers in Punkten (je Seite).
pub const TEILER_FANG: f32 = abstand::M;
/// Mindestbreite für den Titel, bevor die Zoomangabe weicht.
pub const TITEL_MIN: f32 = 120.0;

/// Zustand der Bildfläche.
#[derive(Clone, Copy, Debug)]
pub struct Ansicht {
    pub blick: Blick,
    /// Vorher/Nachher-Teiler an.
    pub vergleich: bool,
    /// Lage des Teilers, 0 = links, 1 = rechts.
    pub teiler: f32,
    teiler_zieht: bool,
}

impl Default for Ansicht {
    fn default() -> Self {
        Self {
            blick: Blick::default(),
            vergleich: false,
            teiler: 0.5,
            teiler_zieht: false,
        }
    }
}

/// Was eine Seite der Bildfläche zeigt.
struct Seite {
    pfad: PathBuf,
    titel: String,
}

fn seiten(app: &App) -> (Option<Seite>, Option<Seite>) {
    let Some(s) = &app.sitzung else {
        return (None, None);
    };
    let quelle = |i: usize| {
        s.quellen.get(i).map(|q| Seite {
            pfad: q.pfad.clone(),
            titel: app.tf(T::QuelleNr, &[("nr", &format!("{:03}", i + 1))]),
        })
    };
    let ergebnis = |n: u32| {
        app.ergebnis(n).map(|e| Seite {
            // Retuschiert: die gespeicherte Retuscheebene zeigen.
            pfad: if e.retuschiert {
                e.ordner.join(studio_kern::export::RETUSCHE_ERGEBNIS)
            } else {
                e.bild.clone()
            },
            titel: app.tf(
                T::ErgebnisTitel,
                &[("n", &e.nummer), ("kurz", &kurzname_in(app.sprache, e))],
            ),
        })
    };
    if app.ansicht.vergleich {
        if let (Some(e), Some(q)) = (app.aktiv.and_then(ergebnis), app.auswahl.and_then(quelle)) {
            return (Some(e), Some(q));
        }
    }
    let einzeln = match app.anzeige {
        Anzeige::Quelle(i) => quelle(i),
        Anzeige::Ergebnis(n) => ergebnis(n),
    };
    (einzeln, None)
}

/// Zeichnet Werkzeugzeile und Bildfläche.
pub fn zeigen(ui: &mut egui::Ui, app: &mut App) {
    let (links, rechts) = seiten(app);
    werkzeugzeile(ui, app, links.as_ref(), rechts.as_ref());
    if crate::retusche::zeigt_hier(app) {
        crate::retusche::flaeche(ui, app);
        return;
    }
    let ctx = ui.ctx().clone();
    for s in [&links, &rechts].into_iter().flatten() {
        let _ = app.texturen.grossbild(&ctx, &mut app.arbeiter, &s.pfad);
    }
    let a = links
        .as_ref()
        .and_then(|s| app.texturen.grossbild_holen(&s.pfad));
    let b = rechts
        .as_ref()
        .and_then(|s| app.texturen.grossbild_holen(&s.pfad));
    let titel = rechts.as_ref().map(|r| {
        (
            links.as_ref().map_or_else(String::new, |l| l.titel.clone()),
            r.titel.clone(),
        )
    });
    flaeche(ui, &mut app.ansicht, a, b, titel.as_ref(), app.sprache);
}

fn werkzeugzeile(ui: &mut egui::Ui, app: &mut App, links: Option<&Seite>, rechts: Option<&Seite>) {
    let f = stil::farben(ui.ctx());
    ui.horizontal(|ui| {
        // Knöpfe brechen nie Buchstabe für Buchstabe um; der Titel kürzt sich.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        // Im Vergleich nennen die Schilder auf dem Bild beide Seiten; derselbe Text noch
        // einmal in der Zeile wäre doppelt und würde bei 960 px abgeschnitten (Occam's razor).
        let titel = match (links, rechts) {
            (Some(l), None) => l.titel.clone(),
            _ => String::new(),
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (frei, grund) = app.vergleich_frei();
            if k::mit_grund(ui, frei || app.ansicht.vergleich, grund, |ui| {
                ui.add(
                    egui::Button::new(app.t(T::VorherNachher))
                        .selected(app.ansicht.vergleich)
                        .min_size(Vec2::new(0.0, stil::HOEHE)),
                )
            })
            .on_hover_text(app.t(T::VergleichTipp))
            .clicked()
            {
                app.aktionen.push(Aktion::VergleichUmschalten);
            }
            // Der Pinsel sitzt sichtbar neben Lupe und Vergleich statt nur im Menü
            // „Bearbeiten“ und auf der Taste B (Recognition over recall).
            let hat_ergebnis = app.aktiv.and_then(|n| app.ergebnis(n)).is_some();
            if k::mit_grund(
                ui,
                hat_ergebnis || app.retusche.an,
                app.t(T::SperreErgebnis),
                |ui| {
                    ui.add(
                        egui::Button::new(app.t(T::Pinsel))
                            .selected(app.retusche.an)
                            .min_size(Vec2::new(0.0, stil::HOEHE)),
                    )
                },
            )
            .on_hover_text(app.t(T::PinselTipp))
            .clicked()
            {
                crate::retusche::umschalten(app);
            }
            if ui
                .add(
                    egui::Button::new(app.t(T::Lupe))
                        .selected(app.ansicht.blick.lupe)
                        .min_size(Vec2::new(0.0, stil::HOEHE)),
                )
                .on_hover_text(app.t(T::LupeTipp))
                .clicked()
            {
                app.ansicht.blick.lupe = !app.ansicht.blick.lupe;
            }
            // Ein Knopf statt zwei: zeigt, wohin er schaltet (Occam's razor; spart die
            // Breite, die bei 960 px dem Titel fehlte). Bei 100 % führt er zurück zum
            // ganzen Bild, sonst auf 100 %. Tasten 0 und 1 und das Menü Ansicht bleiben.
            let zoom = app.ansicht.blick.zoom;
            let eingepasst = zoom == 0.0;
            let (text, tipp, aktion) = zoom_knopf_in(app.sprache, zoom);
            if k::knopf_sekundaer(ui, text).on_hover_text(tipp).clicked() {
                app.aktionen.push(aktion);
            }
            if ui.available_width() > 2.0 * TITEL_MIN {
                ui.label(
                    RichText::new(if eingepasst {
                        app.t(T::Eingepasst).into()
                    } else {
                        fokus_texte::fmt_prozent_in(app.sprache, f64::from(zoom), 0)
                    })
                    .color(f.text_leise),
                );
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(titel).font(stil::zahl(stil::SCHRIFT)))
                        .truncate(),
                );
            });
        });
    });
}

/// Beschriftung, Tooltip und Wirkung des Zoomknopfs (Deutsch, siehe [`zoom_knopf_in`]).
#[must_use]
pub fn zoom_knopf(zoom: f32) -> (&'static str, &'static str, Aktion) {
    zoom_knopf_in(Sprache::De, zoom)
}

/// Beschriftung, Tooltip und Wirkung des Zoomknopfs: bei 100 % „Einpassen“, sonst „100 %“.
#[must_use]
pub fn zoom_knopf_in(sprache: Sprache, zoom: f32) -> (&'static str, &'static str, Aktion) {
    let t = |k: T| k.in_(sprache);
    if (zoom - 1.0).abs() < 1e-3 {
        (t(T::Einpassen), t(T::EinpassenTipp), Aktion::Einpassen)
    } else {
        (t(T::Hundert), t(T::HundertTipp), Aktion::Hundert)
    }
}

/// Fertiges Großbild mit mindestens einer Kachel.
fn bereit(l: Option<&Laden<Grosstextur>>) -> Option<&Grosstextur> {
    match l {
        Some(Laden::Fertig(g)) if !g.kacheln.is_empty() => Some(g),
        _ => None,
    }
}

fn flaeche(
    ui: &mut egui::Ui,
    ansicht: &mut Ansicht,
    a: Option<&Laden<Grosstextur>>,
    b: Option<&Laden<Grosstextur>>,
    titel: Option<&(String, String)>,
    sprache: Sprache,
) {
    let (r, antwort) = ui.allocate_exact_size(
        ui.available_size().max(Vec2::splat(1.0)),
        Sense::click_and_drag(),
    );
    antwort.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Image, true, T::Bildflaeche.in_(sprache))
    });
    let painter = ui.painter().with_clip_rect(r);
    painter.rect_filled(r, stil::RADIUS_KLEIN, stil::BILD_GRUND);
    let Some(ga) = bereit(a) else {
        status(ui, r, a, sprache);
        return;
    };
    let groesse = ga.groesse;
    let physisch = ui.ctx().pixels_per_point();
    let fit = (r.width() / groesse.x).min(r.height() / groesse.y);
    let mut blick = ansicht.blick;
    if blick.zoom > 0.0 {
        blick.zoom = blick.zoom.clamp(0.01, ZOOM_MAX);
    }
    let mut z = if blick.zoom == 0.0 {
        fit
    } else {
        blick.zoom / physisch
    };
    let vergleich = b.is_some();
    bedienen(
        ui, &antwort, r, ansicht, &mut blick, &mut z, fit, vergleich, false,
    );
    let ursprung = r.center() - groesse * z / 2.0 + blick.versatz;
    let teiler_x = r.left() + ansicht.teiler.clamp(0.0, 1.0) * r.width();
    let gb = bereit(b);
    match (vergleich, gb) {
        (true, Some(gb)) => {
            let links = Rect::from_min_max(r.min, Pos2::new(teiler_x, r.max.y));
            let rechts = Rect::from_min_max(Pos2::new(teiler_x, r.min.y), r.max);
            zeichnen(ui, links, ursprung, z, &ga.kacheln);
            // Das Quellbild füllt dieselbe Fläche wie das Ergebnis.
            zeichnen(
                ui,
                rechts,
                ursprung,
                z * groesse.x / gb.groesse.x,
                &gb.kacheln,
            );
        }
        (true, None) => {
            let links = Rect::from_min_max(r.min, Pos2::new(teiler_x, r.max.y));
            zeichnen(ui, links, ursprung, z, &ga.kacheln);
            let rechts = Rect::from_min_max(Pos2::new(teiler_x, r.min.y), r.max);
            status(ui, rechts, b, sprache);
        }
        _ => zeichnen(ui, r, ursprung, z, &ga.kacheln),
    }
    if vergleich {
        teiler(ui, r, teiler_x, titel);
        if antwort
            .hover_pos()
            .is_some_and(|p| (p.x - teiler_x).abs() <= TEILER_FANG)
            || ansicht.teiler_zieht
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }
    if blick.lupe && !ansicht.teiler_zieht {
        if let Some(p) = antwort.hover_pos() {
            let ausschnitt = Rect::from_center_size(p, Vec2::splat(LUPE)).intersect(r);
            let (kacheln, z_quelle) = match gb {
                Some(gb) if vergleich && p.x > teiler_x => {
                    (&gb.kacheln, z * groesse.x / gb.groesse.x)
                }
                _ => (&ga.kacheln, z),
            };
            // 200 % in Pixeln des Bildes unter dem Zeiger.
            let pixel = (p - ursprung) / z_quelle;
            let lupenzoom = 2.0 / physisch;
            let lupenursprung = p - pixel * lupenzoom;
            zeichnen(ui, ausschnitt, lupenursprung, lupenzoom, kacheln);
            ui.painter().rect_stroke(
                ausschnitt,
                stil::RADIUS_KLEIN,
                egui::Stroke::new(stil::STRICH, stil::farben(ui.ctx()).akzent),
                egui::StrokeKind::Inside,
            );
        }
    }
    ansicht.blick = blick;
}

/// Ziehen (Teiler oder Verschieben) und Mausrad-Zoom zur Maus.
#[expect(
    clippy::too_many_arguments,
    reason = "Ein Rechenschritt mit gemeinsamem Zustand der Fläche; ein Hilfstyp nur dafür brächte nichts"
)]
/// `malen`: Die linke Maustaste gehört dem Pinsel, verschoben wird mit den anderen.
pub(crate) fn bedienen(
    ui: &egui::Ui,
    antwort: &egui::Response,
    r: Rect,
    ansicht: &mut Ansicht,
    blick: &mut Blick,
    z: &mut f32,
    fit: f32,
    vergleich: bool,
    malen: bool,
) {
    let physisch = ui.ctx().pixels_per_point();
    let teiler_x = r.left() + ansicht.teiler.clamp(0.0, 1.0) * r.width();
    if antwort.drag_started() {
        ansicht.teiler_zieht = vergleich
            && antwort
                .interact_pointer_pos()
                .is_some_and(|p| (p.x - teiler_x).abs() <= TEILER_FANG);
    }
    if antwort.dragged() {
        if ansicht.teiler_zieht {
            if let Some(p) = antwort.interact_pointer_pos() {
                ansicht.teiler = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0);
            }
        } else if !(malen && antwort.dragged_by(egui::PointerButton::Primary)) {
            blick.versatz += antwort.drag_motion();
        }
    }
    if antwort.drag_stopped() {
        ansicht.teiler_zieht = false;
    }
    if antwort.hovered() {
        let rad = ui.input(|i| i.smooth_scroll_delta.y);
        if rad != 0.0 {
            let alt = *z;
            *z = (*z * (rad / 300.0).exp()).clamp(fit.min(0.01), ZOOM_MAX / physisch);
            if let Some(p) = antwort.hover_pos() {
                blick.versatz = (blick.versatz - (p - r.center())) * (*z / alt) + (p - r.center());
            }
            blick.zoom = *z * physisch;
        }
    }
}

fn status(ui: &egui::Ui, r: Rect, l: Option<&Laden<Grosstextur>>, sprache: Sprache) {
    let text = match l {
        Some(Laden::Fehler(e)) => {
            T::BildNichtLadbar.f(sprache, &[("fehler", &fremdtext(sprache, e))])
        }
        None => String::new(),
        _ => T::LaedtPunkte.in_(sprache).to_owned(),
    };
    let p = ui.painter().with_clip_rect(r);
    p.text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(stil::SCHRIFT),
        stil::BILD_TEXT,
    );
}

fn teiler(ui: &egui::Ui, r: Rect, x: f32, titel: Option<&(String, String)>) {
    let p = ui.painter().with_clip_rect(r);
    let akzent = stil::farben(ui.ctx()).akzent;
    p.line_segment(
        [Pos2::new(x, r.top()), Pos2::new(x, r.bottom())],
        egui::Stroke::new(abstand::XXS, akzent),
    );
    p.circle_filled(Pos2::new(x, r.center().y), abstand::M, akzent);
    p.circle_stroke(
        Pos2::new(x, r.center().y),
        abstand::M,
        egui::Stroke::new(stil::STRICH, stil::BILD_GRUND),
    );
    if let Some((l, rt)) = titel {
        schild(
            &p,
            Pos2::new(r.left() + abstand::S, r.top() + abstand::S),
            l,
            egui::Align2::LEFT_TOP,
        );
        schild(
            &p,
            Pos2::new(r.right() - abstand::S, r.top() + abstand::S),
            rt,
            egui::Align2::RIGHT_TOP,
        );
    }
}

/// Beschriftung auf dem Bild (auf `BILD_PLATTE`, DS-15).
fn schild(p: &egui::Painter, an: Pos2, text: &str, ausrichtung: egui::Align2) {
    let galley = p.layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(stil::SCHRIFT_KLEIN),
        stil::BILD_TEXT,
    );
    let rect = ausrichtung
        .anchor_size(an, galley.size())
        .expand2(Vec2::new(abstand::S, abstand::XS));
    p.rect_filled(rect, stil::RADIUS_KLEIN, stil::BILD_PLATTE);
    p.galley(
        rect.min + Vec2::new(abstand::S, abstand::XS),
        galley,
        stil::BILD_TEXT,
    );
}

pub(crate) fn zeichnen(ui: &egui::Ui, clip: Rect, ursprung: Pos2, zoom: f32, kacheln: &[Kachel]) {
    let p = ui.painter().with_clip_rect(clip);
    for k in kacheln {
        let ziel = Rect::from_min_size(ursprung + k.ursprung * zoom, k.groesse * zoom);
        if ziel.intersects(clip) {
            p.image(
                k.textur.id(),
                ziel,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                stil::BILD_UNGETOENT,
            );
        }
    }
}
