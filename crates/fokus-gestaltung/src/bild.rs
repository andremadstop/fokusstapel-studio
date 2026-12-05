//! Gekachelte GPU-Bildfläche. TIFF-Dekodierung und Kachelerzeugung gehören dem Aufrufer.
use crate::{komponenten::knopf_sekundaer, stil};
use egui::{self, Pos2, Rect, Sense, TextureHandle, Vec2};

pub struct Kachel {
    pub textur: TextureHandle,
    pub ursprung: Vec2,
    pub groesse: Vec2,
}

#[derive(Clone, Copy, Debug)]
pub struct Blick {
    /// 0 bedeutet Einpassen, sonst Bildpixel pro physischem Bildschirmpixel bei 100 %.
    pub zoom: f32,
    pub versatz: Vec2,
    pub lupe: bool,
}
impl Default for Blick {
    fn default() -> Self {
        Self {
            zoom: 0.0,
            versatz: Vec2::ZERO,
            lupe: false,
        }
    }
}

/// Liefert den neuen Blick zurück; kein Zugriff auf Platten- oder App-Zustand.
pub fn ansicht(ui: &mut egui::Ui, groesse: Vec2, kacheln: &[Kachel], blick: Blick) -> Blick {
    let mut neu = blick;
    ui.horizontal_wrapped(|ui| {
        if knopf_sekundaer(ui, "Einpassen")
            .on_hover_text("Ganzes Bild ins Fenster einpassen und Verschiebung zurücksetzen.")
            .clicked()
        {
            neu = Blick::default();
        }
        if knopf_sekundaer(ui, "100 %")
            .on_hover_text("Ein Bildpunkt je Bildschirmpunkt: Schärfe im Detail beurteilen.")
            .clicked()
        {
            neu.zoom = 1.0;
            neu.versatz = Vec2::ZERO;
        }
        if knopf_sekundaer(ui, "Verkleinern")
            .on_hover_text("Weiter herauszoomen (auch Mausrad).")
            .clicked()
        {
            neu.zoom = basiszoom(ui, neu, groesse) / 1.5;
        }
        if knopf_sekundaer(ui, "Vergrößern")
            .on_hover_text("Weiter hineinzoomen (auch Mausrad).")
            .clicked()
        {
            neu.zoom = basiszoom(ui, neu, groesse) * 1.5;
        }
        if ui
            .selectable_label(neu.lupe, "Lupe")
            .on_hover_text("Zeigt 200 % unter dem Mauszeiger, ohne den Zoom zu ändern.")
            .clicked()
        {
            neu.lupe = !neu.lupe;
        }
        ui.label(if neu.zoom == 0.0 {
            "Einpassen".into()
        } else {
            fokus_texte::fmt_prozent(f64::from(neu.zoom), 0)
        });
    });
    let (r, antwort) = ui.allocate_exact_size(
        ui.available_size().max(Vec2::splat(1.0)),
        Sense::click_and_drag(),
    );
    antwort.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            true,
            "Stapelbild – ziehen oder Pfeiltasten zum Verschieben",
        )
    });
    let antwort = antwort
        .on_hover_text("Mausrad zoomt am Zeiger, Ziehen verschiebt; nach Klick auch Pfeiltasten.");
    if antwort.clicked() {
        antwort.request_focus();
    }
    if antwort.has_focus() {
        for (taste, delta) in [
            (egui::Key::ArrowLeft, Vec2::new(-stil::abstand::XXL, 0.0)),
            (egui::Key::ArrowRight, Vec2::new(stil::abstand::XXL, 0.0)),
            (egui::Key::ArrowUp, Vec2::new(0.0, -stil::abstand::XXL)),
            (egui::Key::ArrowDown, Vec2::new(0.0, stil::abstand::XXL)),
        ] {
            if ui.input(|i| i.key_pressed(taste)) {
                neu.versatz += delta;
            }
        }
    }
    if neu.zoom > 0.0 {
        neu.zoom = neu.zoom.clamp(0.01, 16.0);
    }
    let fit = (r.width() / groesse.x).min(r.height() / groesse.y);
    let physisch = ui.ctx().pixels_per_point();
    let mut z = if neu.zoom == 0.0 {
        fit
    } else {
        neu.zoom / physisch
    };
    if antwort.dragged() {
        neu.versatz += antwort.drag_motion();
    }
    if antwort.hovered() {
        let rad = ui.input(|i| i.smooth_scroll_delta.y);
        if rad != 0.0 {
            let alt = z;
            z = (z * (rad / 300.0).exp()).clamp(fit.min(0.01), 16.0 / physisch);
            if let Some(p) = antwort.hover_pos() {
                neu.versatz = (neu.versatz - (p - r.center())) * (z / alt) + (p - r.center());
            }
            neu.zoom = z * physisch;
        }
    }
    let ursprung = r.center() - groesse * z / 2.0 + neu.versatz;
    zeichnen(ui, r, ursprung, z, kacheln);
    if neu.lupe {
        if let Some(p) = antwort.hover_pos() {
            let ausschnitt = Rect::from_center_size(p, Vec2::splat(180.0)).intersect(r);
            let pixel = (p - ursprung) / z;
            let lupenursprung = p - pixel * (2.0 / physisch);
            zeichnen(ui, ausschnitt, lupenursprung, 2.0 / physisch, kacheln);
            ui.painter().rect_stroke(
                ausschnitt,
                stil::RADIUS_KLEIN,
                egui::Stroke::new(stil::STRICH, stil::farben(ui.ctx()).akzent),
                egui::StrokeKind::Inside,
            );
        }
    }
    neu
}
fn basiszoom(ui: &egui::Ui, blick: Blick, groesse: Vec2) -> f32 {
    if blick.zoom > 0.0 {
        blick.zoom
    } else {
        (ui.available_width() / groesse.x).min(ui.available_height() / groesse.y)
            * ui.ctx().pixels_per_point()
    }
}
fn zeichnen(ui: &egui::Ui, clip: Rect, ursprung: Pos2, zoom: f32, kacheln: &[Kachel]) {
    let p = ui.painter().with_clip_rect(clip);
    p.rect_filled(clip, stil::RADIUS_KLEIN, stil::BILD_GRUND);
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
