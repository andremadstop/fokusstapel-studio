//! Retusche bei verborgenem Fenster: eframe ruft dann nur `eframe::App::logic`, nie
//! `ui` (siehe `start_ohne_eingabe.rs`). Die Hintergrundergebnisse der Retusche kommen
//! trotzdem an, aber
//!
//! 1. die Anzeigekacheln gehen erst mit dem nächsten Bild hoch (egui hebt Texturen ohne
//!    Bild auf, das gedrosselte Hochladen käme sonst beim Aufwachen auf einmal), und
//! 2. ein Export, der auf das Schreiben der Retusche wartet, geht beim Schließen ohne
//!    weiteres Bild nicht verloren.
//!
//! Der Harness ruft je Bild wie eframe 0.37 erst `logic`, dann `ui`.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen (8 Bit) berechnet.
#![allow(clippy::cast_possible_truncation)]

use egui::Key;
use egui_kittest::{kittest::Queryable, Harness};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use studio_app::{
    app::{Aktion, App, Start},
    arbeiter::Dienste,
    retusche::{ausgabe_sperre, sperre, zeigt_hier},
};
use studio_kern::{render::Lauf, retusche::Bild16, sitzung::Sitzung, Methode};

struct Temp(PathBuf);
impl Temp {
    fn neu(name: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("retusche-verborgen-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sitzung(ordner: &Path) -> Sitzung {
    for k in 0..2u32 {
        let img = image::RgbImage::from_fn(80, 60, |x, y| {
            let hell = (x < 40) == (k == 0);
            let v = if hell { 200 } else { 40 } + ((x * 7 + y * 3) % 11) as u8;
            image::Rgb([v, v / 2 + 20, 255 - v])
        });
        img.save(ordner.join(format!("bild-{}.png", k + 1)))
            .unwrap();
    }
    let mut s = Sitzung::oeffnen(ordner).unwrap();
    s.einstellungen.regler.methode = Methode::Gewichtet;
    s.einstellungen.ausrichten = false;
    let mut lauf = Lauf::starten(&s).unwrap();
    let start = Instant::now();
    let e = loop {
        if let Some(e) = lauf.ergebnis() {
            break e.unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(300), "Rendern hängt");
        std::thread::sleep(Duration::from_millis(5));
    };
    s.ergebnisse.push(e);
    s
}

struct Zustand {
    app: App,
    frame: eframe::Frame,
}

fn harness(s: Sitzung) -> Harness<'static, Zustand> {
    let mut app = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: None,
            dienste: Dienste::default(),
            vorlieben_pfad: None,
            sofort: false,
            sprache: studio_app::texte::Sprache::De,
        },
    );
    app.sitzung_setzen(s);
    let z = Zustand {
        app,
        frame: eframe::Frame::_new_kittest(),
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(
            |ui, z: &mut Zustand| {
                eframe::App::logic(&mut z.app, ui.ctx(), &mut z.frame);
                eframe::App::ui(&mut z.app, ui, &mut z.frame);
            },
            z,
        );
    h.run_steps(2);
    h
}

/// Nur `logic`, kein Bild, bis `fertig` gilt.
fn verborgen_bis(h: &mut Harness<'_, Zustand>, was: &str, fertig: impl Fn(&App) -> bool) {
    let ctx = h.ctx.clone();
    let z = h.state_mut();
    let start = Instant::now();
    while !fertig(&z.app) {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "wartet ohne Bild auf: {was}"
        );
        eframe::App::logic(&mut z.app, &ctx, &mut z.frame);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn texturen(h: &Harness<'_, Zustand>) -> usize {
    h.ctx.tex_manager().read().num_allocated()
}

/// Strich ab `versatz` von der Mitte der Bildfläche, 30 Punkte nach rechts.
fn strich(h: &mut Harness<'_, Zustand>, versatz: egui::Vec2) {
    let mitte = h.get_by_label("Bildfläche").rect().center() + versatz;
    h.hover_at(mitte);
    h.run_steps(1);
    h.drag_at(mitte);
    h.run_steps(1);
    h.hover_at(mitte + egui::vec2(30.0, 0.0));
    h.run_steps(1);
    h.drop_at(mitte + egui::vec2(30.0, 0.0));
    h.run_steps(1);
}

#[test]
fn verborgen_laedt_retusche_ohne_kacheln_hochzuladen() {
    let t = Temp::neu("kacheln");
    let mut h = harness(sitzung(&t.0));
    let vorher = texturen(&h);
    // Ab hier ohne Bild (wie Taste B kurz vor dem Verbergen): Das Laden startet im
    // Hintergrund, die geladene Retusche kommt an, Kacheln bleiben in der Reihe.
    studio_app::retusche::umschalten(&mut h.state_mut().app);
    assert!(h.state().app.retusche.an);
    assert!(h.state().app.retusche.offen_nummer().is_none());
    verborgen_bis(&mut h, "Retusche geladen", |a| {
        a.retusche.offen_nummer().is_some()
    });
    for _ in 0..20 {
        let ctx = h.ctx.clone();
        let z = h.state_mut();
        eframe::App::logic(&mut z.app, &ctx, &mut z.frame);
    }
    assert_eq!(
        texturen(&h),
        vorher,
        "ohne Bild wurden Texturen angelegt; sie kämen beim Aufwachen auf einmal"
    );
    assert!(!zeigt_hier(&h.state().app), "Kacheln schon ohne Bild da");
    // Das nächste Bild lädt sie hoch.
    let start = Instant::now();
    while sperre(&h.state().app).is_some() {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "Pinsel kommt nicht"
        );
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(zeigt_hier(&h.state().app));
    assert!(texturen(&h) > vorher, "Kacheln mit dem Bild hochgeladen");
}

#[test]
fn wartender_export_ueberlebt_verborgenes_fenster_und_schliessen() {
    let t = Temp::neu("export");
    let s = sitzung(&t.0);
    let nummer = s.ergebnisse[0].nummer;
    let mut h = harness(s);
    h.key_press(Key::B);
    h.run_steps(1);
    let start = Instant::now();
    while sperre(&h.state().app).is_some() {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "Pinsel kommt nicht"
        );
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Der Schreibthread kann bei 80 × 60 Pixeln vor der Prüfung fertig sein; dann ist der
    // Versuch ohne Aussage, und es folgt ein weiterer Strich.
    let mut ausgabe = None;
    for versuch in 0..20u8 {
        strich(&mut h, egui::vec2(-60.0 + 6.0 * f32::from(versuch), 0.0));
        let ziel = t.0.join(format!("ausgabe-{versuch}.tiff"));
        let ctx = h.ctx.clone();
        h.state_mut().app.ausfuehren(
            Aktion::Exportieren {
                nummer,
                ziel: ziel.clone(),
            },
            &ctx,
        );
        if ausgabe_sperre(&h.state().app).is_some() {
            ausgabe = Some(ziel);
            break;
        }
        // Ohne Aussage: den sofort gestarteten Export abwarten.
        let start = Instant::now();
        while !h
            .state()
            .app
            .meldung
            .as_ref()
            .is_some_and(|m| m.text.starts_with("Gespeichert"))
        {
            assert!(start.elapsed() < Duration::from_secs(120), "Export hängt");
            h.run_steps(1);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let ausgabe = ausgabe.unwrap_or_else(|| panic!("kein Export musste auf das Schreiben warten"));
    let gemalt = h.state().app.retusche.retusche().unwrap().bild().clone();
    // Ab hier ohne Bild: Das Schreiben endet, der Export wird freigegeben.
    verborgen_bis(&mut h, "Schreiben fertig", |a| ausgabe_sperre(a).is_none());
    for _ in 0..5 {
        let ctx = h.ctx.clone();
        let z = h.state_mut();
        eframe::App::logic(&mut z.app, &ctx, &mut z.frame);
    }
    h.state_mut().app.schliessen();
    assert!(
        ausgabe.is_file(),
        "Export nach Schreiben ohne Bild beim Schließen verloren"
    );
    assert_eq!(Bild16::laden(&ausgabe).unwrap(), gemalt);
}
