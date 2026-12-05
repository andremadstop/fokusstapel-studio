//! Start ohne Eingabe: Ergebnisse der Hintergrund-Arbeiter kommen an, ohne dass jemand
//! die Maus bewegt oder eine Taste drückt.
//!
//! Der Harness ruft je Bild wie eframe 0.37 (`EpiIntegration::update`) erst
//! `eframe::App::logic` und dann `eframe::App::ui`, also die echte Verdrahtung der App.
//!
//! 1. Ein fertiger Auftrag weckt das Fenster (`request_repaint` aus dem Arbeiter-Thread),
//!    und das nächste Bild zeigt das Ergebnis. `logic` im selben Durchlauf rührt die
//!    Ergebnisse nicht an; sonst liefe alles je Bild doppelt (auch das gedrosselte
//!    Hochladen der Kacheln).
//! 2. Ist das Fenster verborgen (minimiert, Bildschirm aus, Wayland fordert keine Bilder
//!    an), ruft eframe nur `logic` ohne Durchlauf und nie `ui`. Dann holt die App die
//!    Ergebnisse dort ab und speichert die Sitzung entprellt, obwohl die egui-Zeit
//!    stillsteht.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]

use egui_kittest::Harness;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};
use studio_app::{
    app::{App, Start},
    arbeiter::Dienste,
};

struct Temp(PathBuf);
impl Temp {
    fn neu(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("start-{name}-{}", std::process::id()));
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

/// Zwei kleine Quellbilder.
fn reihe(ordner: &Path) {
    for k in 0..2u8 {
        let img = image::RgbImage::from_fn(64, 48, |x, y| {
            let v = u8::try_from((x * 3 + y * 5) % 200).unwrap();
            image::Rgb([v.wrapping_add(k * 40), v / 2, 255 - v])
        });
        img.save(ordner.join(format!("bild-{}.png", k + 1)))
            .unwrap();
    }
}

/// Schranke für die Schärfemessung: Die Arbeiter warten, bis der Test sie freigibt.
#[derive(Default)]
struct Schranke {
    offen: Mutex<bool>,
    signal: Condvar,
    begonnen: AtomicUsize,
    fertig: AtomicUsize,
    gespeichert: AtomicUsize,
}

impl Schranke {
    fn warten(&self) {
        let mut o = self.offen.lock().unwrap();
        while !*o {
            o = self.signal.wait(o).unwrap();
        }
    }
    fn oeffnen(&self) {
        *self.offen.lock().unwrap() = true;
        self.signal.notify_all();
    }
}

/// Echte Miniaturen und Großbilder, Schärfe hinter der Schranke, Speichern nur gezählt.
fn dienste(s: &Arc<Schranke>) -> Dienste {
    let (a, b) = (s.clone(), s.clone());
    Dienste {
        schaerfe: Arc::new(move |_| {
            a.begonnen.fetch_add(1, Ordering::SeqCst);
            a.warten();
            a.fertig.fetch_add(1, Ordering::SeqCst);
            Ok(0.5)
        }),
        sitzung_speichern: Arc::new(move |_| {
            b.gespeichert.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
        ..Dienste::default()
    }
}

/// Die App entsteht im ersten Bild mit dem Context des Harness, wie unter eframe mit
/// `cc.egui_ctx`: Nur dieser Context wird von den Arbeitern geweckt.
struct Zustand {
    start: Option<Start>,
    app: Option<App>,
    frame: eframe::Frame,
    /// Bilder, in denen `logic` vor `ui` Schärfewerte übernommen hat.
    logik_abgeholt: usize,
}

impl Zustand {
    fn app(&self) -> &App {
        self.app.as_ref().unwrap()
    }
}

fn harness(ordner: &Path, schranke: &Arc<Schranke>) -> Harness<'static, Zustand> {
    let z = Zustand {
        start: Some(Start {
            ordner: Some(ordner.to_owned()),
            dienste: dienste(schranke),
            vorlieben_pfad: None,
            sofort: false,
            sprache: studio_app::texte::Sprache::De,
        }),
        app: None,
        frame: eframe::Frame::_new_kittest(),
        logik_abgeholt: 0,
    };
    Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(
            |ui, z: &mut Zustand| {
                if z.app.is_none() {
                    if let Some(start) = z.start.take() {
                        z.app = Some(App::mit_start(ui.ctx(), start));
                    }
                }
                if let Some(a) = &mut z.app {
                    let vorher = a.sitzung.as_ref().map(|_| schaerfen(a));
                    eframe::App::logic(a, ui.ctx(), &mut z.frame);
                    if a.sitzung.as_ref().map(|_| schaerfen(a)) != vorher {
                        z.logik_abgeholt += 1;
                    }
                    eframe::App::ui(a, ui, &mut z.frame);
                }
            },
            z,
        )
}

fn bis(was: &str, mut fertig: impl FnMut() -> bool) {
    let start = Instant::now();
    while !fertig() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "wartet zu lange auf: {was}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Gezeichnete Schärfebalken im letzten Bild: gefüllte Rechtecke in der Schärfefarbe
/// (die Liste zeigt den Wert nur als Balken, ohne Text oder Accesskit-Knoten).
fn balken_gezeigt(h: &Harness<'_, Zustand>) -> usize {
    fn zaehlen(s: &egui::Shape, farbe: egui::Color32) -> usize {
        match s {
            egui::Shape::Rect(r) => usize::from(r.fill == farbe),
            egui::Shape::Vec(v) => v.iter().map(|s| zaehlen(s, farbe)).sum(),
            _ => 0,
        }
    }
    let farbe = fokus_gestaltung::stil::farben(&h.ctx).schaerfe;
    h.output()
        .shapes
        .iter()
        .map(|c| zaehlen(&c.shape, farbe))
        .sum()
}

fn schaerfen(a: &App) -> Vec<Option<f32>> {
    a.sitzung
        .as_ref()
        .unwrap()
        .quellen
        .iter()
        .map(|q| q.schaerfe)
        .collect()
}

/// Bilder ohne Eingabe, bis alle Schärfemessungen hinter der Schranke hängen und sonst
/// nichts mehr nach einem neuen Bild verlangt (Miniaturen, Großbild, Kacheln sind da).
fn bis_ruhig(h: &mut Harness<'_, Zustand>, s: &Schranke) {
    let start = Instant::now();
    loop {
        h.step();
        let ruhig = s.begonnen.load(Ordering::SeqCst) == 2
            && h.state()
                .app
                .as_ref()
                .is_some_and(|a| a.sitzung.is_some() && !a.ungespeichert())
            && !h.ctx.has_requested_repaint();
        if ruhig {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "Start kommt nicht zur Ruhe"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn fertiger_auftrag_weckt_das_fenster_und_wird_ohne_eingabe_gezeigt() {
    let t = Temp::neu("wecken");
    reihe(&t.0);
    let s = Arc::new(Schranke::default());
    let mut h = harness(&t.0, &s);
    bis_ruhig(&mut h, &s);
    assert_eq!(schaerfen(h.state().app()), vec![None, None]);
    assert_eq!(balken_gezeigt(&h), 0, "Schärfebalken vor dem Ergebnis");

    // Jetzt kommt nur noch das Ergebnis aus dem Thread, keine Eingabe.
    s.oeffnen();
    bis("Schärfe gemessen", || s.fertig.load(Ordering::SeqCst) == 2);
    bis("Arbeiter weckt das Fenster", || {
        h.ctx.has_requested_repaint()
    });
    // `run` zeichnet, solange ein Bild sofort verlangt wird; mehr nicht.
    let start = Instant::now();
    while schaerfen(h.state().app()).contains(&None) {
        assert!(
            h.ctx.has_requested_repaint(),
            "Ergebnis liegt im Kanal, aber niemand verlangt ein neues Bild"
        );
        h.run();
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "Ergebnis kommt nicht an"
        );
    }
    assert_eq!(schaerfen(h.state().app()), vec![Some(0.5), Some(0.5)]);
    assert_eq!(balken_gezeigt(&h), 2, "Schärfebalken angezeigt");
    // In den Bildern hat erst `ui` die Ergebnisse abgeholt, nie `logic` davor.
    assert_eq!(
        h.state().logik_abgeholt,
        0,
        "logic holt im Durchlauf mit Bild schon ab, die Arbeit liefe doppelt"
    );
}

#[test]
fn verborgenes_fenster_holt_ergebnisse_ab_und_speichert() {
    let t = Temp::neu("verborgen");
    reihe(&t.0);
    let s = Arc::new(Schranke::default());
    let mut h = harness(&t.0, &s);
    bis_ruhig(&mut h, &s);
    let gespeichert = s.gespeichert.load(Ordering::SeqCst);

    // Ab hier kein einziges Bild mehr, wie bei verborgenem Fenster: eframe ruft nur
    // `logic`, ohne Durchlauf.
    s.oeffnen();
    let ctx = h.ctx.clone();
    let zustand = h.state_mut();
    let (a, frame) = (zustand.app.as_mut().unwrap(), &mut zustand.frame);
    bis("Schärfe ohne Bild übernommen", || {
        eframe::App::logic(a, &ctx, frame);
        !schaerfen(a).contains(&None)
    });
    assert_eq!(schaerfen(a), vec![Some(0.5), Some(0.5)]);
    assert!(a.ungespeichert(), "neue Schärfe ist eine Änderung");
    // Die egui-Zeit steht ohne Bilder still; gespeichert wird trotzdem nach der
    // Entprellzeit.
    bis("Sitzung ohne Bild gespeichert", || {
        eframe::App::logic(a, &ctx, frame);
        s.gespeichert.load(Ordering::SeqCst) > gespeichert
    });
    assert!(!a.ungespeichert());
}
