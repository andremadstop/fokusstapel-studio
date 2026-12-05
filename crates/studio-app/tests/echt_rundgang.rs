//! Rundgang mit einer echten Fokusreihe: Ordner öffnen, Miniaturen, Quellbild wählen,
//! Rendern (Pyramide), Ausgabeliste, Vorher/Nachher, 100 %, Pinsel, Speichern unter,
//! Stapelverarbeitung. Schreibt Bildschirmfotos bei 1440×900 und 960×640 und ein
//! Zeitprotokoll; prüft nur, dass jeder Schritt ankommt (kein Bildvergleich).
//!
//! Die Reihe ist nicht im Repo (Fotos des Benutzers, viele hundert MB). Aufruf:
//!
//! ```sh
//! FOKUSSTAPEL_ECHT=KOPIE_DER_REIHE FOKUSSTAPEL_ECHT_AUS=ZIELORDNER \
//!   cargo test --release -p studio-app --test echt_rundgang -- --ignored --nocapture
//! ```
//!
//! Der Kern legt `.fokusstapel-studio/` im Ordner an: nur auf einer Kopie laufen lassen.
//! Mit `FOKUSSTAPEL_ECHT_OHNE_RENDERN=1` nimmt der Rundgang die vorhandenen Ergebnisse
//! der Sitzung, statt neu zu rendern (schneller bei Wiederholungen).
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use egui::{Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use studio_app::app::{Aktion, Anzeige, App, Mitte, Start};

fn harness(ordner: &Path, breite: f32, hoehe: f32) -> Harness<'static, App> {
    let app = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: Some(ordner.to_owned()),
            dienste: studio_app::arbeiter::Dienste::default(),
            vorlieben_pfad: None,
            sofort: false,
            sprache: studio_app::texte::Sprache::De,
        },
    );
    Harness::builder()
        .with_size(egui::vec2(breite, hoehe))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(|ui, a: &mut App| a.zeichnen(ui), app)
}

/// Bilder laufen lassen, bis `fertig` gilt; liefert die Wartezeit.
fn warten(
    h: &mut Harness<'_, App>,
    was: &str,
    grenze_s: u64,
    fertig: impl Fn(&App) -> bool,
) -> Duration {
    let start = Instant::now();
    loop {
        h.run_steps(1);
        if fertig(h.state()) {
            h.run_steps(3);
            let d = start.elapsed();
            eprintln!("rundgang: {was}: {:.2} s", d.as_secs_f64());
            return d;
        }
        assert!(
            start.elapsed() < Duration::from_secs(grenze_s),
            "wartet zu lange auf: {was}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn aktion(h: &mut Harness<'_, App>, a: Aktion) {
    let ctx = h.ctx.clone();
    h.state_mut().ausfuehren(a, &ctx);
}

/// Mauszeiger aus dem Fenster, damit kein Knopf hervorgehoben ist.
fn maus_weg(h: &mut Harness<'_, App>) {
    h.event(egui::Event::PointerGone);
    h.run_steps(3);
}

fn ruhig(a: &App) -> bool {
    !a.beschaeftigt() && !a.retusche.beschaeftigt()
}

fn foto(h: &mut Harness<'_, App>, aus: &Path, name: &str) {
    let bild = h.render().unwrap();
    let pfad = aus.join(format!("{name}.png"));
    bild.save(&pfad).unwrap();
    eprintln!("rundgang: Bild {}", pfad.display());
}

#[test]
#[ignore = "braucht eine echte Fokusreihe (FOKUSSTAPEL_ECHT), rendert mehrere Minuten"]
fn rundgang_mit_echter_reihe() {
    let ordner =
        PathBuf::from(std::env::var_os("FOKUSSTAPEL_ECHT").expect("FOKUSSTAPEL_ECHT fehlt"));
    let aus = std::env::var_os("FOKUSSTAPEL_ECHT_AUS")
        .map_or_else(|| std::env::temp_dir().join("echt-rundgang"), PathBuf::from);
    std::fs::create_dir_all(&aus).unwrap();
    oeffnen_und_waehlen(&ordner, &aus);
    let mut h = harness(&ordner, 1440.0, 900.0);
    warten(&mut h, "Öffnen (Miniaturen aus dem Cache)", 300, ruhig);
    let nummer = if std::env::var_os("FOKUSSTAPEL_ECHT_OHNE_RENDERN").is_some() {
        let n = h
            .state()
            .sitzung
            .as_ref()
            .unwrap()
            .ergebnisse
            .first()
            .unwrap()
            .nummer;
        aktion(&mut h, Aktion::ErgebnisAktiv(n));
        h.get_by_label("Pyramide").click();
        warten(&mut h, "Ergebnis anzeigen", 120, ruhig);
        maus_weg(&mut h);
        foto(&mut h, &aus, "04-ergebnis-1440");
        n
    } else {
        rendern(&mut h, &aus)
    };
    ansehen(&mut h, &aus);
    pinsel(&mut h, &aus);
    speichern_und_stapel(&mut h, &aus);
    drop(h);
    klein(&ordner, &aus, nummer);
}

/// Beide Fenstergrößen: Öffnen bis alles geladen ist, Quellbild in der Mitte wählen.
fn oeffnen_und_waehlen(ordner: &Path, aus: &Path) {
    for (b, hoehe, name) in [(960.0, 640.0, "960"), (1440.0, 900.0, "1440")] {
        let mut h = harness(ordner, b, hoehe);
        warten(
            &mut h,
            &format!("{name}: Öffnen bis Miniaturen, Schärfe und Großbild"),
            300,
            ruhig,
        );
        let s = h.state().sitzung.clone().unwrap();
        assert!(s.quellen.len() >= 2);
        assert!(
            s.quellen.iter().all(|q| q.schaerfe.is_some()),
            "Schärfe für alle Quellbilder"
        );
        foto(&mut h, aus, &format!("01-geoeffnet-{name}"));
        let mitte = s.quellen.len() / 2;
        aktion(&mut h, Aktion::QuelleWaehlen(mitte));
        warten(&mut h, &format!("{name}: Quellbild wählen"), 120, ruhig);
        assert_eq!(h.state().anzeige, Anzeige::Quelle(mitte));
        foto(&mut h, aus, &format!("02-quelle-{name}"));
    }
}

/// Rendert Pyramide 8/4 (Strg+R), dann Gewichtet mit denselben Reglern; liefert die
/// Nummer des Pyramidenergebnisses.
fn rendern(h: &mut Harness<'_, App>, aus: &Path) -> u32 {
    let vorher = h.state().sitzung.as_ref().unwrap().ergebnisse.len();
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run_steps(2);
    assert!(h.state().rendert(), "Strg+R startet das Rendern");
    std::thread::sleep(Duration::from_secs(8));
    h.run_steps(2);
    foto(h, aus, "03-rendern-1440");
    warten(h, "Rendern Pyramide", 900, |a| !a.rendert());
    let s = h.state().sitzung.clone().unwrap();
    assert_eq!(
        s.ergebnisse.len(),
        vorher + 1,
        "Ergebnis in der Ausgabeliste; Meldung: {:?}",
        h.state().meldung.as_ref().map(|m| m.text.clone())
    );
    let nummer = s.ergebnisse.last().unwrap().nummer;
    assert_eq!(h.state().anzeige, Anzeige::Ergebnis(nummer));
    warten(
        h,
        "Pyramidenergebnis anzeigen (Vorschau und Großbild)",
        120,
        ruhig,
    );
    h.get_by_label("Gewichtet").click();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run_steps(2);
    warten(h, "Rendern Gewichtet", 900, |a| !a.rendert());
    aktion(h, Aktion::ErgebnisAktiv(nummer));
    // Regler wieder auf Pyramide, passend zum gezeigten Ergebnis.
    h.get_by_label("Pyramide").click();
    warten(h, "Pyramidenergebnis wieder anzeigen", 120, ruhig);
    maus_weg(h);
    foto(h, aus, "04-ergebnis-1440");
    nummer
}

/// Vorher/Nachher, 100 %, Zoom mit dem Mausrad (mit Zeitmessung samt GPU-Zeichnen).
fn ansehen(h: &mut Harness<'_, App>, aus: &Path) {
    aktion(h, Aktion::QuelleSchritt(-1000));
    h.key_press(Key::Space);
    warten(h, "Vorher/Nachher", 120, ruhig);
    assert!(h.state().ansicht.vergleich);
    foto(h, aus, "05-vergleich-1440");
    h.key_press(Key::Num1);
    h.run_steps(3);
    foto(h, aus, "06-hundert-1440");
    h.key_press(Key::Space);
    h.key_press(Key::Num0);
    h.run_steps(2);
    let flaeche = h.get_by_label("Bildfläche").rect().center();
    let mut zeiten = Vec::new();
    for schritt in 0..40 {
        h.hover_at(flaeche);
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, if schritt < 20 { 40.0 } else { -40.0 }),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        let t = Instant::now();
        h.run_steps(1);
        let _ = h.render().unwrap();
        zeiten.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    zeiten.sort_by(f64::total_cmp);
    eprintln!(
        "rundgang: Mausrad-Zoom, 40 Bilder samt wgpu-Zeichnen und Rücklesen: Median {:.1} ms, \
         Höchstwert {:.1} ms",
        zeiten[zeiten.len() / 2],
        zeiten[zeiten.len() - 1]
    );
    h.key_press(Key::Num0);
    h.run_steps(2);
}

/// Pinsel an, ein Strich, Bildschirmfoto mit Pinselkreis.
fn pinsel(h: &mut Harness<'_, App>, aus: &Path) {
    h.key_press(Key::B);
    warten(h, "Pinsel bereit (Quellen ausrichten)", 300, ruhig);
    assert!(h.state().retusche.an);
    let mitte = h.get_by_label("Bildfläche").rect().center();
    h.hover_at(mitte);
    h.run_steps(1);
    h.drag_at(mitte);
    for i in 1..=10u8 {
        let i = f32::from(i);
        h.hover_at(mitte + egui::vec2(i * 12.0, i * 4.0));
        h.run_steps(1);
    }
    h.drop_at(mitte + egui::vec2(120.0, 40.0));
    warten(h, "Strich", 120, ruhig);
    h.hover_at(mitte + egui::vec2(-60.0, 30.0));
    h.run_steps(2);
    foto(h, aus, "07-pinsel-1440");
    h.key_press(Key::B);
    h.run_steps(2);
}

fn speichern_und_stapel(h: &mut Harness<'_, App>, aus: &Path) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    warten(h, "Speichern unter", 60, |a| {
        matches!(a.mitte, Mitte::Ordnerwahl(_)) && ruhig(a)
    });
    foto(h, aus, "08-speichern-1440");
    h.key_press(Key::Escape);
    h.run_steps(2);
    {
        let a = h.state_mut();
        let s = a.sitzung.clone();
        a.stapel.oeffnen(s.as_ref());
    }
    h.run_steps(3);
    h.get_by_label("Offenen Ordner hinzufügen").click();
    h.run_steps(3);
    maus_weg(h);
    foto(h, aus, "09-stapel-1440");
}

/// Das kleine Fenster mit Ergebnis und Vorher/Nachher.
fn klein(ordner: &Path, aus: &Path, nummer: u32) {
    let mut h = harness(ordner, 960.0, 640.0);
    warten(&mut h, "960: Öffnen mit Ergebnis", 300, ruhig);
    aktion(&mut h, Aktion::ErgebnisAktiv(nummer));
    warten(&mut h, "960: Ergebnis", 120, ruhig);
    foto(&mut h, aus, "10-ergebnis-960");
    h.key_press(Key::Space);
    warten(&mut h, "960: Vorher/Nachher", 120, ruhig);
    foto(&mut h, aus, "11-vergleich-960");
}
