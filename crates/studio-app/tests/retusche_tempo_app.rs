//! Zeitmessung der Retusche in der Oberfläche an einem 24-MP-Ergebnis: Wie lange braucht
//! das längste Bild im Zeichenthread beim Öffnen, Malen, Speichern direkt nach dem Strich
//! (Strg+S und Export), beim ersten Rückgängig nach dem Wiederöffnen (Quellen nur auf der
//! Platte) und beim Verwerfen? Gemessen wird die Zeit in `App::zeichnen` je Bild; das
//! Hochladen der Texturen auf die GPU (eframe, nach `zeichnen`) gehört nicht dazu, außer
//! in `schritt_mit_gpu_upload_bei_24_mp` (ganzer Schritt samt Übergabe an wgpu). Dazu
//! `grosse_pinsel_unter_50_ms_bei_24_mp`: Malen mit großen Pinseln am Schirm.
//!
//! Läuft nur auf Anforderung im Release-Build:
//! `cargo test --release -p studio-app --test retusche_tempo_app -- --ignored --nocapture`
//!
//! Grundbild: synthetisch 6000 × 4000, oder ein echtes `stapel.tiff`, dessen Pfad in
//! `FOKUSSTAPEL_TEMPO_STAPEL` steht (wird nur gelesen). Die Quellen sind synthetisch und
//! liegen schon im Zwischenspeicher `retusche/quellen/`, die Engine rechnet also nicht.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Testbilder aus kleinen Zählern.
#![allow(clippy::cast_possible_truncation)]

use egui::{Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use studio_app::{
    app::{Aktion, App, Mitte, Start},
    arbeiter::Dienste,
};
use studio_kern::{
    export::RETUSCHE_ERGEBNIS,
    retusche::{Bild16, Quelle, QUELLEN},
    sitzung::{Ergebnis, Sitzung},
};

const BREITE: usize = 6000;
const HOEHE: usize = 4000;
/// Zusage: kein Bild im Zeichenthread länger.
const GRENZE_MS: f64 = 50.0;

struct Temp(PathBuf);
impl Temp {
    fn neu(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("retusche-tempo-{name}-{}", std::process::id()));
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

/// Bild mit Verlauf, je Quelle anders getönt.
fn verlauf(breite: usize, hoehe: usize, ton: usize) -> Bild16 {
    let mut rgb = Vec::with_capacity(breite * hoehe * 3);
    for y in 0..hoehe {
        for x in 0..breite {
            let v = ((x * 65535) / breite) as u16;
            let w = ((y * 65535) / hoehe) as u16;
            let t = (ton * 20000) as u16;
            rgb.extend_from_slice(&[v, w, t]);
        }
    }
    Bild16 { breite, hoehe, rgb }
}

/// Sitzung mit drei Quellbildern (klein, nur für die Liste) und einem Ergebnis in
/// Ergebnisgröße, dessen ausgerichtete Quellen schon im Zwischenspeicher liegen.
fn sitzung(t: &Path) -> Sitzung {
    let quellordner = t.join("reihe");
    fs::create_dir_all(&quellordner).unwrap();
    for k in 0..3u8 {
        image::RgbImage::from_pixel(16, 12, image::Rgb([k * 60, 80, 120]))
            .save(quellordner.join(format!("bild-{}.png", k + 1)))
            .unwrap();
    }
    let mut s = Sitzung::oeffnen(&quellordner).unwrap();
    let ordner = s.arbeitsordner.join("ergebnisse").join("001");
    fs::create_dir_all(ordner.join(QUELLEN)).unwrap();
    let bild = if let Some(p) = std::env::var_os("FOKUSSTAPEL_TEMPO_STAPEL") {
        PathBuf::from(p)
    } else {
        let p = ordner.join("stapel.tiff");
        verlauf(BREITE, HOEHE, 0).speichern_tiff(&p).unwrap();
        p
    };
    let grund = Bild16::laden(&bild).unwrap();
    println!("Grundbild {} × {}", grund.breite, grund.hoehe);
    for index in 0..3 {
        verlauf(grund.breite, grund.hoehe, index + 1)
            .speichern_tiff(
                &ordner
                    .join(QUELLEN)
                    .join(Quelle::Quellbild { index }.dateiname()),
            )
            .unwrap();
    }
    let e = Ergebnis {
        nummer: 1,
        einstellungen: s.einstellungen.clone(),
        quellen: s.quellen.iter().map(|q| q.pfad.clone()).collect(),
        vorschau: ordner.join("vorschau.png"),
        ordner,
        bild,
        tiefenkarte: None,
        dauer_s: 1.0,
        erstellt: 0,
        favorit: false,
        retuschiert: false,
        hinweise: Vec::new(),
    };
    s.ergebnisse.push(e);
    s
}

/// Längstes Bild je Abschnitt.
#[derive(Default)]
struct Uhr {
    abschnitt: String,
    laengstes: f64,
    bilder: usize,
}

type GeteilteUhr = Arc<Mutex<Uhr>>;

fn harness(s: Sitzung, uhr: &GeteilteUhr) -> Harness<'static, App> {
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
    let uhr = Arc::clone(uhr);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(
            move |ui, a: &mut App| {
                let t = Instant::now();
                a.zeichnen(ui);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let mut u = uhr.lock().unwrap();
                u.bilder += 1;
                u.laengstes = u.laengstes.max(ms);
            },
            app,
        );
    h.run_steps(2);
    h
}

fn abschnitt(uhr: &GeteilteUhr, name: &str) {
    let mut u = uhr.lock().unwrap();
    *u = Uhr {
        abschnitt: name.into(),
        ..Uhr::default()
    };
}

/// Beendet den Abschnitt und liefert das längste Bild in ms.
fn ende(uhr: &GeteilteUhr, ergebnisse: &mut Vec<(String, f64)>) {
    let u = uhr.lock().unwrap();
    println!(
        "{:<44} längstes Bild {:7.1} ms ({} Bilder)",
        u.abschnitt, u.laengstes, u.bilder
    );
    ergebnisse.push((u.abschnitt.clone(), u.laengstes));
}

/// Ruft `f` außerhalb eines Bildes auf (wie es ein Knopf oder der Dateidialog innerhalb
/// eines Bildes täte) und zählt die Dauer zur Uhr.
fn extern_messen(uhr: &GeteilteUhr, f: impl FnOnce()) {
    let t0 = Instant::now();
    f();
    let mut u = uhr.lock().unwrap();
    u.laengstes = u.laengstes.max(t0.elapsed().as_secs_f64() * 1000.0);
}

fn warten_bis(h: &mut Harness<'_, App>, was: &str, fertig: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !fertig(h.state()) {
        assert!(
            start.elapsed() < Duration::from_secs(300),
            "wartet auf: {was}; Meldung {:?}, beschäftigt {}",
            h.state().meldung.as_ref().map(|m| m.text.clone()),
            h.state().retusche.beschaeftigt()
        );
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn strich(h: &mut Harness<'_, App>, versatz: egui::Vec2) {
    let mitte = h.get_by_label("Bildfläche").rect().center() + versatz;
    h.hover_at(mitte);
    h.run_steps(1);
    h.drag_at(mitte);
    h.run_steps(1);
    for i in 1..=10u8 {
        h.hover_at(mitte + egui::vec2(f32::from(i) * 20.0, f32::from(i) * 8.0));
        h.run_steps(1);
    }
    h.drop_at(mitte + egui::vec2(200.0, 80.0));
    h.run_steps(1);
}

fn bereit(a: &App) -> bool {
    studio_app::retusche::sperre(a).is_none()
}

fn striche(a: &App) -> usize {
    a.retusche.retusche().map_or(0, |r| r.striche().len())
}

/// Malen, während das entprellte Speichern schreibt, dann sofort Strg+S: Der neue
/// Speicherstand darf den Zweitpuffer nicht ganz kopieren, solange der alte ihn hält.
fn strich_waehrend_des_speicherns(
    h: &mut Harness<'_, App>,
    uhr: &GeteilteUhr,
    ergebnisse: &mut Vec<(String, f64)>,
) {
    abschnitt(uhr, "Strich während des Speicherns, dann Strg+S");
    strich(h, egui::vec2(-200.0, 60.0));
    warten_bis(h, "entprelltes Speichern", |a| a.retusche.speichert());
    strich(h, egui::vec2(-220.0, 80.0));
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(1);
    warten_bis(h, "Speichern-Dialog", |a| {
        matches!(a.mitte, Mitte::Ordnerwahl(_)) && !a.retusche.beschaeftigt()
    });
    ende(uhr, ergebnisse);
    h.state_mut().mitte = Mitte::Bild;
    h.run_steps(1);
}

#[test]
#[ignore = "Zeitmessung an 24 MP, nur im Release-Build sinnvoll (siehe Modulkopf)"]
fn kein_bild_ueber_50_ms_bei_24_mp() {
    let t = Temp::neu("24mp");
    let s = sitzung(&t.0);
    let nummer = s.ergebnisse[0].nummer;
    let uhr = GeteilteUhr::default();
    let mut ergebnisse = Vec::new();
    let mut h = harness(s, &uhr);

    abschnitt(&uhr, "Pinsel an, Laden und Quelle 1");
    h.key_press(Key::B);
    h.run_steps(1);
    warten_bis(&mut h, "Quelle 1 bereit", bereit);
    ende(&uhr, &mut ergebnisse);

    abschnitt(&uhr, "Strich aus Quelle 1");
    strich(&mut h, egui::vec2(-150.0, -60.0));
    assert_eq!(striche(h.state()), 1);
    ende(&uhr, &mut ergebnisse);

    abschnitt(&uhr, "Strg+S direkt nach dem Strich");
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(1);
    warten_bis(&mut h, "Speichern-Dialog", |a| {
        matches!(a.mitte, Mitte::Ordnerwahl(_)) && !a.retusche.beschaeftigt()
    });
    ende(&uhr, &mut ergebnisse);
    h.state_mut().mitte = Mitte::Bild;
    h.run_steps(1);

    strich_waehrend_des_speicherns(&mut h, &uhr, &mut ergebnisse);

    abschnitt(&uhr, "Quelle 2 wählen und vorbereiten");
    h.state_mut().auswahl = Some(1);
    h.run_steps(1);
    warten_bis(&mut h, "Quelle 2 bereit", bereit);
    ende(&uhr, &mut ergebnisse);

    abschnitt(&uhr, "Strich aus Quelle 2, überlappend");
    strich(&mut h, egui::vec2(-120.0, -40.0));
    assert_eq!(striche(h.state()), 4);
    ende(&uhr, &mut ergebnisse);

    abschnitt(&uhr, "Export direkt nach dem Strich");
    let ziel = t.0.join("ausgabe.tiff");
    let ctx = h.ctx.clone();
    extern_messen(&uhr, || {
        h.state_mut().ausfuehren(
            Aktion::Exportieren {
                nummer,
                ziel: ziel.clone(),
            },
            &ctx,
        );
    });
    h.run_steps(1);
    warten_bis(&mut h, "Export", |a| {
        a.meldung
            .as_ref()
            .is_some_and(|m| m.text.starts_with("Gespeichert"))
    });
    ende(&uhr, &mut ergebnisse);
    let gemalt = h.state().retusche.retusche().unwrap().bild().clone();
    assert!(
        Bild16::laden(&ziel).unwrap() == gemalt,
        "Export trägt alle Striche"
    );
    let _ = fs::remove_file(&ziel);

    // Wiederöffnen: neue App über dieselbe Sitzung, Quelle 3 gewählt. Das erste
    // Rückgängig braucht dann Quelle 1 (überlappender Strich) von der Platte.
    studio_app::retusche::sichern(h.state_mut());
    let s = h.state().sitzung.clone().unwrap();
    assert!(s.ergebnisse[0].retuschiert);
    drop(h);
    let mut h = harness(s, &uhr);
    h.state_mut().auswahl = Some(2);
    abschnitt(&uhr, "Wiederöffnen, Quelle 3");
    h.key_press(Key::B);
    h.run_steps(1);
    warten_bis(&mut h, "Quelle 3 bereit", bereit);
    ende(&uhr, &mut ergebnisse);
    assert_eq!(striche(h.state()), 4);

    abschnitt(&uhr, "Erstes Rückgängig (Quellen auf der Platte)");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(1);
    warten_bis(&mut h, "Rückgängig", |a| striche(a) == 3);
    ende(&uhr, &mut ergebnisse);

    abschnitt(&uhr, "Wiederholen");
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(1);
    warten_bis(&mut h, "Wiederholen", |a| striche(a) == 4);
    ende(&uhr, &mut ergebnisse);

    abschnitt(&uhr, "Retusche verwerfen");
    // Wie der Knopf „Verwerfen“ im Panel.
    extern_messen(&uhr, || studio_app::retusche::verwerfen(h.state_mut()));
    h.run_steps(1);
    warten_bis(&mut h, "Verwerfen", |a| {
        !a.retusche.beschaeftigt() && a.ergebnis(nummer).is_some_and(|e| !e.retuschiert)
    });
    ende(&uhr, &mut ergebnisse);
    let e = h.state().ergebnis(nummer).unwrap().clone();
    assert!(!e.ordner.join(RETUSCHE_ERGEBNIS).exists());

    let zu_lang: Vec<_> = ergebnisse
        .iter()
        .filter(|(_, ms)| *ms > GRENZE_MS)
        .collect();
    assert!(
        zu_lang.is_empty(),
        "Bilder über {GRENZE_MS} ms: {zu_lang:?}"
    );
}

/// Große Pinsel am Schirm: Eingepasst wächst die Fläche in Bildpixeln mit 1/Zoom². Gemalt
/// wird im Zeichenthread; auch beim größten Pinsel (Ende von `SCHIRM`) bleibt jedes Bild
/// des Strichs unter der Grenze.
#[test]
#[ignore = "Zeitmessung an 24 MP, nur im Release-Build sinnvoll (siehe Modulkopf)"]
fn grosse_pinsel_unter_50_ms_bei_24_mp() {
    let t = Temp::neu("pinsel");
    let s = sitzung(&t.0);
    let uhr = GeteilteUhr::default();
    let mut ergebnisse = Vec::new();
    let mut h = harness(s, &uhr);
    h.key_press(Key::B);
    h.run_steps(1);
    warten_bis(&mut h, "Quelle 1 bereit", bereit);
    let groessen = [
        studio_app::retusche::SCHIRM_STANDARD,
        100.0,
        200.0,
        400.0,
        *studio_app::retusche::SCHIRM.end(),
    ];
    for (i, schirm) in groessen.into_iter().enumerate() {
        h.state_mut().retusche.schirm = schirm;
        h.run_steps(1);
        abschnitt(&uhr, &format!("Strich mit {schirm:.0} pt am Schirm"));
        strich(&mut h, egui::vec2(-150.0, -60.0));
        ende(&uhr, &mut ergebnisse);
        assert_eq!(striche(h.state()), i + 1);
        println!(
            "  {schirm:.0} pt = {:.0} Bildpixel",
            h.state().retusche.pinsel.groesse
        );
    }
    // Nicht auf das entprellte Speichern warten lassen: Speichern abwarten, dann Ende.
    studio_app::retusche::sichern(h.state_mut());
    let zu_lang: Vec<_> = ergebnisse
        .iter()
        .filter(|(_, ms)| *ms > GRENZE_MS)
        .collect();
    assert!(
        zu_lang.is_empty(),
        "Bilder über {GRENZE_MS} ms: {zu_lang:?}"
    );
}

/// Ganzer Schritt samt Übergabe der Texturen an die GPU (wgpu-Renderer des Harness, nach
/// einem ersten `render` eingerichtet): Wie lange dauert der längste Schritt beim Öffnen
/// (Kacheln über mehrere Bilder verteilt, dazu die Kacheln des Ergebnisbilds), beim Malen
/// und nach Rückgängig? Annäherung an das echte
/// Fenster: `queue.write_texture` kopiert dort wie hier in einen Zwischenpuffer, die
/// eigentliche Übertragung läuft danach auf der GPU.
#[test]
#[ignore = "Zeitmessung an 24 MP, nur im Release-Build sinnvoll (siehe Modulkopf)"]
fn schritt_mit_gpu_upload_bei_24_mp() {
    let t = Temp::neu("gpu");
    let s = sitzung(&t.0);
    let uhr = GeteilteUhr::default();
    let mut h = harness(s, &uhr);
    // Renderer einrichten; ab jetzt lädt jeder Schritt seine Texturen gleich hoch.
    h.render().unwrap();
    let schritt = |h: &mut Harness<'_, App>, laengster: &mut f64| {
        uhr.lock().unwrap().laengstes = 0.0;
        let t0 = Instant::now();
        h.run_steps(1);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if ms > 20.0 {
            println!(
                "  Schritt {ms:.1} ms, davon App::zeichnen {:.1} ms",
                uhr.lock().unwrap().laengstes
            );
        }
        *laengster = laengster.max(ms);
    };
    let mut ergebnisse: Vec<(&str, f64)> = Vec::new();
    let mut laengster = 0.0;
    h.key_press(Key::B);
    let start = Instant::now();
    while !bereit(h.state()) {
        assert!(start.elapsed() < Duration::from_secs(300), "Laden hängt");
        schritt(&mut h, &mut laengster);
        std::thread::sleep(Duration::from_millis(5));
    }
    ergebnisse.push(("Öffnen", laengster));
    let mut laengster = 0.0;
    let mitte = h.get_by_label("Bildfläche").rect().center();
    h.hover_at(mitte);
    schritt(&mut h, &mut laengster);
    h.drag_at(mitte);
    schritt(&mut h, &mut laengster);
    for i in 1..=10u8 {
        h.hover_at(mitte + egui::vec2(f32::from(i) * 20.0, f32::from(i) * 8.0));
        schritt(&mut h, &mut laengster);
    }
    h.drop_at(mitte + egui::vec2(200.0, 80.0));
    schritt(&mut h, &mut laengster);
    ergebnisse.push(("Strich mit 40 pt", laengster));
    let mut laengster = 0.0;
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    let start = Instant::now();
    while striche(h.state()) != 0 || h.state().retusche.rechnet() {
        assert!(
            start.elapsed() < Duration::from_secs(300),
            "Rückgängig hängt"
        );
        schritt(&mut h, &mut laengster);
        std::thread::sleep(Duration::from_millis(5));
    }
    schritt(&mut h, &mut laengster);
    ergebnisse.push(("Rückgängig", laengster));
    studio_app::retusche::sichern(h.state_mut());
    for (name, ms) in &ergebnisse {
        println!("{name:<44} längster Schritt mit Upload {ms:7.1} ms");
    }
    let zu_lang: Vec<_> = ergebnisse
        .iter()
        .filter(|(_, ms)| *ms > GRENZE_MS)
        .collect();
    assert!(
        zu_lang.is_empty(),
        "Schritte über {GRENZE_MS} ms: {zu_lang:?}"
    );
}
