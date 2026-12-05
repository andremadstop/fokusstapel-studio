//! Retusche-Pinsel in der Oberfläche (`egui_kittest`, ohne Bildvergleich): echte, klein
//! gerenderte Reihe, Pinsel mit B an, ein Strich in der Bildmitte, Strg+Z, Strg+Umschalt+Z,
//! Sichern setzt „retuschiert“. Dazu: Export direkt nach dem Strich, Laden, Vorbereiten
//! und Speichern in Hintergrundthreads, gescheitertes Speichern mit neuem Versuch.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Kurze Namen für die wiederkehrenden Testobjekte: t (Temp-Ordner), s (Sitzung),
// h (Harness), r (Retusche), e (Ergebnis).
#![allow(clippy::many_single_char_names)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen (8 Bit) berechnet.
#![allow(clippy::cast_possible_truncation)]

use egui::{Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use studio_app::{
    app::{Aktion, Anzeige, App, Start},
    arbeiter::Dienste,
};
use studio_kern::{
    export::RETUSCHE_ERGEBNIS,
    render::Lauf,
    retusche::{ausgerichtete_quelle, Bild16},
    sitzung::Sitzung,
    Methode,
};

struct Temp(PathBuf);
impl Temp {
    fn neu(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("retusche-app-{name}-{}", std::process::id()));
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

/// Zwei deutlich verschiedene Bilder: links hell, rechts dunkel bzw. umgekehrt.
fn reihe(ordner: &Path) {
    for k in 0..2u32 {
        let img = image::RgbImage::from_fn(80, 60, |x, y| {
            let hell = (x < 40) == (k == 0);
            let v = if hell { 200 } else { 40 } + ((x * 7 + y * 3) % 11) as u8;
            image::Rgb([v, v / 2 + 20, 255 - v])
        });
        img.save(ordner.join(format!("bild-{}.png", k + 1)))
            .unwrap();
    }
}

fn sitzung_mit_ergebnis(ordner: &Path) -> Sitzung {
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

#[test]
fn pinsel_an_ein_strich_rueckgaengig_wiederholen() {
    let t = Temp::neu("grund");
    reihe(&t.0);
    let s = sitzung_mit_ergebnis(&t.0);
    let ergebnis = s.ergebnisse[0].clone();
    let grund = Bild16::laden(&ergebnis.bild).unwrap();

    let mut app = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: None,
            dienste: Dienste::default(),
            vorlieben_pfad: None,
            sofort: true,
            sprache: studio_app::texte::Sprache::De,
        },
    );
    app.sitzung_setzen(s);
    assert_eq!(app.aktiv, Some(ergebnis.nummer));
    assert_eq!(app.auswahl, Some(0), "Quellbild 1 ist gewählt");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(|ui, a: &mut App| a.zeichnen(ui), app);
    h.run_steps(2);
    // Großer Pinsel am Schirm: Die Bildmitte liegt sicher im harten Kern (unten geprüft).
    h.state_mut().retusche.schirm = 400.0;

    // Ohne Pinsel kein Rückgängig.
    assert!(!h.state().retusche.kann_rueckgaengig());
    h.key_press(Key::B);
    h.run_steps(3);
    assert!(h.state().retusche.an, "B schaltet den Pinsel an");
    assert_eq!(h.state().anzeige, Anzeige::Ergebnis(ergebnis.nummer));
    assert!(h.state().retusche.retusche().is_some(), "Retusche geladen");
    assert_eq!(
        studio_app::retusche::sperre(h.state()),
        None,
        "Quelle bereit"
    );
    // Das Panel zeigt den Abschnitt.
    let _ = h.get_by_label("Retusche");

    // Ein Strich durch die Mitte der eingepassten Bildfläche.
    let mitte = h.get_by_label("Bildfläche").rect().center();
    h.hover_at(mitte);
    h.run_steps(1);
    h.drag_at(mitte);
    h.run_steps(1);
    h.hover_at(mitte + egui::vec2(30.0, 0.0));
    h.run_steps(1);
    h.drop_at(mitte + egui::vec2(30.0, 0.0));
    h.run_steps(2);
    let r = h.state().retusche.retusche().unwrap();
    assert_eq!(r.striche().len(), 1, "ein Strich");
    assert!(r.striche()[0].punkte.len() >= 2);
    assert_ne!(r.bild(), &grund, "Strich verändert das Bild");
    // Die Bildmitte liegt im harten Kern des Pinsels: genau das ausgerichtete Quellbild.
    let quelle = ausgerichtete_quelle(&ergebnis.ordner, 0).unwrap();
    let (cx, cy) = (grund.breite / 2, grund.hoehe / 2);
    assert_eq!(r.bild().pixel(cx, cy), quelle.pixel(cx, cy));
    assert_ne!(
        grund.pixel(cx, cy),
        quelle.pixel(cx, cy),
        "Probe muss unterscheiden"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    let r = h.state().retusche.retusche().unwrap();
    assert_eq!(r.bild(), &grund, "Strg+Z stellt das Grundbild bitgenau her");
    assert!(r.striche().is_empty() && r.kann_wiederholen());

    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    let r = h.state().retusche.retusche().unwrap();
    assert_eq!(
        r.striche().len(),
        1,
        "Strg+Umschalt+Z stellt den Strich wieder her"
    );
    let gemalt = r.bild().clone();

    // Sichern schreibt die Ebene und setzt das Merkmal; der Export nimmt dann sie.
    studio_app::retusche::sichern(h.state_mut());
    let e = h.state().ergebnis(ergebnis.nummer).unwrap().clone();
    assert!(e.retuschiert);
    assert_eq!(
        Bild16::laden(&e.ordner.join(RETUSCHE_ERGEBNIS)).unwrap(),
        gemalt
    );
    assert_eq!(
        Bild16::laden(&e.bild).unwrap(),
        grund,
        "stapel.tiff unverändert"
    );
}

fn harness(s: Sitzung, sofort: bool) -> Harness<'static, App> {
    let mut app = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: None,
            dienste: Dienste::default(),
            vorlieben_pfad: None,
            sofort,
            sprache: studio_app::texte::Sprache::De,
        },
    );
    app.sitzung_setzen(s);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(|ui, a: &mut App| a.zeichnen(ui), app);
    h.run_steps(2);
    h
}

/// Bilder laufen lassen, bis `fertig` gilt (Hintergrundthreads brauchen echte Zeit).
fn warten_bis(h: &mut Harness<'_, App>, was: &str, fertig: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !fertig(h.state()) {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "wartet auf: {was}"
        );
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn strich_malen(h: &mut Harness<'_, App>) {
    let mitte = h.get_by_label("Bildfläche").rect().center();
    h.hover_at(mitte);
    h.run_steps(1);
    h.drag_at(mitte);
    h.run_steps(1);
    h.hover_at(mitte + egui::vec2(30.0, 0.0));
    h.run_steps(1);
    h.drop_at(mitte + egui::vec2(30.0, 0.0));
    h.run_steps(1);
}

fn geaendert(app: &App) -> bool {
    app.retusche
        .retusche()
        .is_some_and(studio_kern::retusche::Retusche::geaendert)
}

/// Export direkt nach dem Strich, ohne die 1,5 s Ruhe abzuwarten und ohne `sichern` von
/// Hand: Merkmal und Retuscheebene sind gesetzt, bevor der Export sie liest.
#[test]
fn export_direkt_nach_dem_strich_enthaelt_ihn() {
    let t = Temp::neu("export");
    reihe(&t.0);
    let s = sitzung_mit_ergebnis(&t.0);
    let nummer = s.ergebnisse[0].nummer;
    let mut h = harness(s, true);
    h.key_press(Key::B);
    h.run_steps(3);
    assert_eq!(studio_app::retusche::sperre(h.state()), None);
    strich_malen(&mut h);
    let gemalt = h.state().retusche.retusche().unwrap().bild().clone();
    assert!(geaendert(h.state()), "noch nicht gespeichert");
    assert!(!h.state().ergebnis(nummer).unwrap().retuschiert);

    let ziel = t.0.join("ausgabe.tiff");
    let ctx = h.ctx.clone();
    h.state_mut().ausfuehren(
        Aktion::Exportieren {
            nummer,
            ziel: ziel.clone(),
        },
        &ctx,
    );
    let e = h.state().ergebnis(nummer).unwrap().clone();
    assert!(e.retuschiert, "vor dem Export geschrieben");
    assert_eq!(
        Bild16::laden(&e.ordner.join(RETUSCHE_ERGEBNIS)).unwrap(),
        gemalt
    );
    // Die exportierte Datei trägt die Retusche.
    warten_bis(&mut h, "Export", |a| {
        a.meldung
            .as_ref()
            .is_some_and(|m| m.text.starts_with("Gespeichert"))
    });
    assert_eq!(Bild16::laden(&ziel).unwrap(), gemalt);
}

/// Ohne `sofort`: Laden, Vorbereiten der Quelle und entprelltes Speichern laufen in
/// eigenen Threads.
#[test]
fn hintergrund_laden_vorbereiten_und_speichern() {
    let t = Temp::neu("faden");
    reihe(&t.0);
    let s = sitzung_mit_ergebnis(&t.0);
    let nummer = s.ergebnisse[0].nummer;
    let mut h = harness(s, false);
    h.key_press(Key::B);
    h.run_steps(1);
    assert!(h.state().retusche.an);
    warten_bis(&mut h, "Quelle bereit", |a| {
        studio_app::retusche::sperre(a).is_none()
    });
    strich_malen(&mut h);
    let r = h.state().retusche.retusche().unwrap();
    assert_eq!(r.striche().len(), 1);
    // Rückgängig und Wiederholen rechnen im Hintergrund; die zweite Taste wird eingereiht,
    // falls die erste noch rechnet.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(1);
    warten_bis(&mut h, "Schritte", |a| !a.retusche.rechnet());
    let gemalt = h.state().retusche.retusche().unwrap().bild().clone();
    assert_eq!(h.state().retusche.retusche().unwrap().striche().len(), 1);
    // Entprellt gespeichert, ohne `sichern`.
    warten_bis(&mut h, "Speichern", |a| {
        !geaendert(a) && !a.retusche.beschaeftigt()
    });
    let e = h.state().ergebnis(nummer).unwrap().clone();
    assert!(e.retuschiert);
    assert_eq!(
        Bild16::laden(&e.ordner.join(RETUSCHE_ERGEBNIS)).unwrap(),
        gemalt
    );
}

/// Speichern scheitert (Ordner schreibgeschützt): Der Stand bleibt „geändert“, nach der
/// Pause folgt ein neuer Versuch, der dann gelingt.
#[cfg(unix)]
#[test]
fn gescheitertes_speichern_wird_wiederholt() {
    use std::os::unix::fs::PermissionsExt;
    let t = Temp::neu("schreibschutz");
    reihe(&t.0);
    let s = sitzung_mit_ergebnis(&t.0);
    let nummer = s.ergebnisse[0].nummer;
    let ordner = s.ergebnisse[0].ordner.join(studio_kern::retusche::ORDNER);
    let mut h = harness(s, true);
    h.key_press(Key::B);
    h.run_steps(3);
    assert!(ordner.is_dir(), "Vorbereiten der Quelle legt den Ordner an");
    strich_malen(&mut h);
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o555)).unwrap();
    // Schrittweite 0,25 s: nach 2 s ist die Ruhezeit von 1,5 s sicher vorbei.
    h.run_steps(8);
    let meldung = h.state().meldung.as_ref().map(|m| m.text.clone());
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        meldung
            .as_deref()
            .is_some_and(|m| m.contains("nicht gespeichert")),
        "{meldung:?}"
    );
    assert!(geaendert(h.state()), "gilt nicht als gespeichert");
    assert!(!h.state().ergebnis(nummer).unwrap().retuschiert);
    // Neuer Versuch nach der Pause (10 s + Ruhezeit = 46 Schritte zu 0,25 s).
    h.run_steps(50);
    assert!(!geaendert(h.state()), "neuer Versuch gelungen");
    assert!(h.state().ergebnis(nummer).unwrap().retuschiert);
}

/// Ein Ladefehler hängt an der Ergebnisnummer: Nach einem Sitzungswechsel darf er das
/// gleich nummerierte Ergebnis der neuen Sitzung nicht sperren.
#[test]
fn ladefehler_gilt_nicht_in_der_naechsten_sitzung() {
    let a = Temp::neu("sitzung-a");
    let b = Temp::neu("sitzung-b");
    reihe(&a.0);
    reihe(&b.0);
    let sa = sitzung_mit_ergebnis(&a.0);
    let sb = sitzung_mit_ergebnis(&b.0);
    assert_eq!(sa.ergebnisse[0].nummer, sb.ergebnisse[0].nummer);
    let ordner = sa.ergebnisse[0].ordner.join(studio_kern::retusche::ORDNER);
    fs::create_dir_all(&ordner).unwrap();
    fs::write(ordner.join("striche.json"), b"kein json").unwrap();
    let mut h = harness(sa, true);
    h.key_press(Key::B);
    h.run_steps(3);
    let gesperrt = studio_app::retusche::sperre(h.state());
    assert!(
        gesperrt
            .as_deref()
            .is_some_and(|g| g.contains("nicht ladbar")),
        "{gesperrt:?}"
    );
    h.state_mut().sitzung_setzen(sb);
    h.run_steps(1);
    h.key_press(Key::B);
    h.run_steps(3);
    assert_eq!(
        studio_app::retusche::sperre(h.state()),
        None,
        "neue Sitzung lädt"
    );
}
