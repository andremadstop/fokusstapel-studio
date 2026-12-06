//! Retusche ohne Stillstand im Zeichenthread (`egui_kittest`, ohne Bildvergleich):
//! Export und „Speichern unter“ warten auf den Schreibthread, ohne zu blockieren, und
//! enthalten danach alle Striche; scheitert das Schreiben, unterbleibt der Export.
//! Schließen während des Schreibens oder Rechnens verliert nichts. Ein Ergebniswechsel
//! sichert im Hintergrund, und das Wiederöffnen wartet darauf. Verwerfen läuft im
//! Hintergrund. Die Pinselgröße gilt am Schirm und folgt dem Zoom beim Strichbeginn.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Kurze Namen für die wiederkehrenden Testobjekte: t (Temp-Ordner), s (Sitzung),
// h (Harness), r (Retusche), e (Ergebnis).
#![allow(clippy::many_single_char_names)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen (8 Bit) berechnet.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

use egui::{Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use studio_app::{
    app::{Aktion, App, Mitte, Start},
    arbeiter::Dienste,
    retusche::{ausgabe_sperre, sperre, SCHIRM_STANDARD, SPEICHERT},
};
use studio_kern::{
    export::RETUSCHE_ERGEBNIS,
    render::Lauf,
    retusche::{Bild16, Retusche, STRICHE},
    sitzung::Sitzung,
    Methode,
};

struct Temp(PathBuf);
impl Temp {
    fn neu(name: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("retusche-fluessig-{name}-{}", std::process::id()));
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

fn rendern(s: &mut Sitzung) {
    let mut lauf = Lauf::starten(s).unwrap();
    let start = Instant::now();
    let e = loop {
        if let Some(e) = lauf.ergebnis() {
            break e.unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(300), "Rendern hängt");
        std::thread::sleep(Duration::from_millis(5));
    };
    s.ergebnisse.push(e);
}

fn sitzung(ordner: &Path, ergebnisse: usize) -> Sitzung {
    reihe(ordner);
    let mut s = Sitzung::oeffnen(ordner).unwrap();
    s.einstellungen.regler.methode = Methode::Gewichtet;
    s.einstellungen.ausrichten = false;
    for _ in 0..ergebnisse {
        rendern(&mut s);
    }
    s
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

fn warten_bis(h: &mut Harness<'_, App>, was: &str, fertig: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !fertig(h.state()) {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "wartet auf: {was}; Meldung {:?}",
            h.state().meldung.as_ref().map(|m| m.text.clone())
        );
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn pinsel_bereit(h: &mut Harness<'_, App>) {
    h.key_press(Key::B);
    h.run_steps(1);
    assert!(h.state().retusche.an);
    warten_bis(h, "Pinsel bereit", |a| sperre(a).is_none());
}

/// Strich ab `versatz` von der Mitte der Bildfläche, 30 Punkte nach rechts.
fn strich(h: &mut Harness<'_, App>, versatz: egui::Vec2) {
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

/// Bis der letzte Strich gerechnet ist und seine Anzeigekacheln oben sind. Sonst reiht
/// ein Rückgängig sich nur ein, statt im Hintergrund zu rechnen (auf langsamen Rechnern
/// sah der Test dann keinen rechnenden Schritt).
fn strich_fertig(h: &mut Harness<'_, App>) {
    warten_bis(h, "Strich gerechnet und hochgeladen", |a| {
        !a.retusche.rechnet() && sperre(a).is_none()
    });
}

/// Startet ein Rückgängig, das beim Zurückkehren noch im Hintergrund rechnet, und gibt
/// die Strichzahl danach zurück. Bei 80 × 60 Pixeln kann der Schritt schon fertig sein,
/// bevor die App nachsieht; dann ist der Versuch ohne Aussage, und nach einem weiteren
/// Strich folgt ein neuer.
fn rueckgaengig_im_hintergrund(h: &mut Harness<'_, App>) -> usize {
    for versuch in 0..20u8 {
        strich_fertig(h);
        let vorher = striche(h.state());
        studio_app::retusche::rueckgaengig(h.state_mut());
        if h.state().retusche.rechnet() {
            return vorher - 1;
        }
        strich_fertig(h);
        strich(h, egui::vec2(-60.0 + 6.0 * f32::from(versuch), 0.0));
    }
    panic!("kein Rückgängig rechnete noch, als die App nachsah");
}

fn striche(a: &App) -> usize {
    a.retusche.retusche().map_or(0, |r| r.striche().len())
}

fn gespeicherte_striche(ordner: &Path) -> usize {
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(ordner.join(STRICHE)).unwrap()).unwrap();
    json["striche"].as_array().unwrap().len()
}

fn exportieren(h: &mut Harness<'_, App>, nummer: u32, ziel: &Path) {
    let ctx = h.ctx.clone();
    h.state_mut().ausfuehren(
        Aktion::Exportieren {
            nummer,
            ziel: ziel.to_owned(),
        },
        &ctx,
    );
}

/// Ohne `sofort`: Export direkt nach dem Strich. Solange geschrieben wird, sind Pinsel
/// und „Speichern unter“ mit Grund gesperrt; die exportierte Datei trägt den Strich.
#[test]
fn export_im_hintergrund_enthaelt_den_strich() {
    let t = Temp::neu("export");
    let s = sitzung(&t.0, 1);
    let nummer = s.ergebnisse[0].nummer;
    let mut h = harness(s, false);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::Vec2::ZERO);
    let gemalt = h.state().retusche.retusche().unwrap().bild().clone();
    let ziel = t.0.join("ausgabe.tiff");
    exportieren(&mut h, nummer, &ziel);
    // Der Schreibthread kann bei 80 × 60 Pixeln schon fertig sein; falls nicht, wartet die
    // Ausgabe sichtbar.
    if ausgabe_sperre(h.state()).is_some() {
        assert_eq!(sperre(h.state()).as_deref(), Some(SPEICHERT));
        assert_eq!(
            h.state().meldung.as_ref().map(|m| m.text.as_str()),
            Some(SPEICHERT)
        );
        // Ein zweiter Export währenddessen wird nicht doppelt eingereiht.
        exportieren(&mut h, nummer, &t.0.join("zweite.tiff"));
    }
    warten_bis(&mut h, "Export", |a| {
        a.meldung
            .as_ref()
            .is_some_and(|m| m.text.starts_with("Gespeichert"))
    });
    assert!(ausgabe_sperre(h.state()).is_none());
    let e = h.state().ergebnis(nummer).unwrap().clone();
    assert!(e.retuschiert);
    assert_eq!(Bild16::laden(&ziel).unwrap(), gemalt);
    assert!(!t.0.join("zweite.tiff").exists());
}

/// Strg+S direkt nach dem Strich öffnet den Dialog erst nach dem Schreiben, ohne zu
/// blockieren; der Namensvorschlag kennt dann `retuschiert`.
#[test]
fn speichern_unter_wartet_auf_das_schreiben() {
    let t = Temp::neu("strg-s");
    let s = sitzung(&t.0, 1);
    let nummer = s.ergebnisse[0].nummer;
    let mut h = harness(s, false);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::Vec2::ZERO);
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(1);
    warten_bis(&mut h, "Dialog", |a| {
        matches!(a.mitte, Mitte::Ordnerwahl(_))
    });
    let e = h.state().ergebnis(nummer).unwrap().clone();
    assert!(e.retuschiert, "vor dem Dialog geschrieben");
    assert_eq!(gespeicherte_striche(&e.ordner), 1);
}

/// Schreiben scheitert (Ordner schreibgeschützt): Der Export wird abgebrochen, statt ein
/// Bild ohne die letzten Striche zu schreiben.
#[cfg(unix)]
#[test]
fn export_unterbleibt_wenn_das_schreiben_scheitert() {
    use std::os::unix::fs::PermissionsExt;
    let t = Temp::neu("export-fehler");
    let s = sitzung(&t.0, 1);
    let nummer = s.ergebnisse[0].nummer;
    let ordner = s.ergebnisse[0].ordner.join(studio_kern::retusche::ORDNER);
    let mut h = harness(s, true);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::Vec2::ZERO);
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o555)).unwrap();
    let ziel = t.0.join("ausgabe.tiff");
    exportieren(&mut h, nummer, &ziel);
    h.run_steps(3);
    let meldung = h.state().meldung.as_ref().map(|m| m.text.clone());
    let wartet = ausgabe_sperre(h.state()).is_some();
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        meldung
            .as_deref()
            .is_some_and(|m| m.contains("abgebrochen")),
        "{meldung:?}"
    );
    assert!(!wartet, "Export wartet nicht mehr");
    h.run_steps(3);
    assert!(!ziel.exists(), "kein Export ohne die Striche");
}

/// Nach dem Schließen: kein Auftrag offen, die Dateien tragen `striche` Striche, die Ebene
/// passt zu ihnen (Öffnen rechnet nichts nach).
fn geschlossen_pruefen(h: &Harness<'_, App>, nummer: u32, striche: usize) -> Bild16 {
    assert!(!h.state().retusche.beschaeftigt(), "nichts läuft mehr");
    assert!(
        h.state().retusche.retusche().is_none(),
        "Retusche geschlossen"
    );
    let e = h.state().ergebnis(nummer).unwrap().clone();
    assert!(e.retuschiert);
    assert_eq!(gespeicherte_striche(&e.ordner), striche, "letzter Stand");
    let wieder = Retusche::oeffnen(&e).unwrap();
    assert_eq!(wieder.striche().len(), striche);
    assert!(!wieder.geaendert(), "Prüfsummen passen");
    assert_eq!(
        Bild16::laden(&e.ordner.join(RETUSCHE_ERGEBNIS)).unwrap(),
        *wieder.bild()
    );
    wieder.bild().clone()
}

/// Schließen direkt nach dem Export, ohne ein weiteres Bild: Der Schreibthread wird
/// abgewartet, und der wartende Export ist mit allen Strichen geschrieben.
#[test]
fn schliessen_waehrend_des_schreibens_verliert_nichts() {
    let t = Temp::neu("schliessen");
    let s = sitzung(&t.0, 1);
    let nummer = s.ergebnisse[0].nummer;
    let mut h = harness(s, false);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::vec2(-60.0, -40.0));
    strich(&mut h, egui::vec2(60.0, 40.0));
    assert_eq!(striche(h.state()), 2);
    let ausgabe = t.0.join("ausgabe.tiff");
    exportieren(&mut h, nummer, &ausgabe);
    h.state_mut().schliessen();
    let bild = geschlossen_pruefen(&h, nummer, 2);
    assert!(
        ausgabe.is_file(),
        "Export beim Schließen zu Ende geschrieben"
    );
    assert_eq!(Bild16::laden(&ausgabe).unwrap(), bild);
}

/// Schließen, während ein Export auf ein scheiterndes Schreiben wartet: Der Export
/// unterbleibt auch beim Schließen.
#[cfg(unix)]
#[test]
fn schliessen_ohne_gespeicherte_retusche_exportiert_nicht() {
    use std::os::unix::fs::PermissionsExt;
    let t = Temp::neu("schliessen-fehler");
    let s = sitzung(&t.0, 1);
    let nummer = s.ergebnisse[0].nummer;
    let ordner = s.ergebnisse[0].ordner.join(studio_kern::retusche::ORDNER);
    let mut h = harness(s, false);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::Vec2::ZERO);
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o555)).unwrap();
    let ausgabe = t.0.join("ausgabe.tiff");
    exportieren(&mut h, nummer, &ausgabe);
    h.state_mut().schliessen();
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!ausgabe.exists(), "kein Export ohne die Striche");
    assert!(ausgabe_sperre(h.state()).is_none());
}

/// Schließen, während ein Rückgängig im Hintergrund rechnet: Gewartet wird auf den
/// Schritt, geschrieben der Stand danach.
#[test]
fn schliessen_waehrend_rueckgaengig_verliert_nichts() {
    let t = Temp::neu("schliessen-schritt");
    let s = sitzung(&t.0, 1);
    let nummer = s.ergebnisse[0].nummer;
    let mut h = harness(s, false);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::vec2(-60.0, -40.0));
    strich(&mut h, egui::vec2(60.0, 40.0));
    let danach = rueckgaengig_im_hintergrund(&mut h);
    h.state_mut().schliessen();
    geschlossen_pruefen(&h, nummer, danach);
}

/// Ergebniswechsel sichert im Hintergrund; sofort zurück lädt erst nach dem Schreiben
/// und findet den Strich.
#[test]
fn ergebniswechsel_sichert_im_hintergrund() {
    let t = Temp::neu("wechsel");
    let s = sitzung(&t.0, 2);
    let (eins, zwei) = (s.ergebnisse[0].nummer, s.ergebnisse[1].nummer);
    let mut h = harness(s, false);
    let ctx = h.ctx.clone();
    h.state_mut().ausfuehren(Aktion::ErgebnisAktiv(eins), &ctx);
    h.run_steps(1);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::Vec2::ZERO);
    let gemalt = h.state().retusche.retusche().unwrap().bild().clone();
    h.state_mut().ausfuehren(Aktion::ErgebnisAktiv(zwei), &ctx);
    h.run_steps(1);
    assert_ne!(h.state().retusche.offen_nummer(), Some(eins));
    h.state_mut().ausfuehren(Aktion::ErgebnisAktiv(eins), &ctx);
    h.run_steps(1);
    warten_bis(&mut h, "wieder geladen", |a| {
        a.retusche.offen_nummer() == Some(eins) && sperre(a).is_none()
    });
    let r = h.state().retusche.retusche().unwrap();
    assert_eq!(r.striche().len(), 1, "Strich nach dem Wechsel erhalten");
    assert_eq!(r.bild(), &gemalt);
    assert!(h.state().ergebnis(eins).unwrap().retuschiert);
}

/// Ergebniswechsel, während ein Rückgängig rechnet: Gesichert wird erst nach dem Schritt,
/// und das neue Ergebnis lädt erst danach; der zurückgenommene Stand liegt auf der Platte.
#[test]
fn wechsel_waehrend_rueckgaengig_verliert_nichts() {
    let t = Temp::neu("wechsel-schritt");
    let s = sitzung(&t.0, 2);
    let (eins, zwei) = (s.ergebnisse[0].nummer, s.ergebnisse[1].nummer);
    let ordner = s.ergebnisse[0].ordner.clone();
    let mut h = harness(s, false);
    let ctx = h.ctx.clone();
    h.state_mut().ausfuehren(Aktion::ErgebnisAktiv(eins), &ctx);
    h.run_steps(1);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::vec2(-60.0, -40.0));
    strich(&mut h, egui::vec2(60.0, 40.0));
    assert_eq!(striche(h.state()), 2);
    // Rückgängig startet im Hintergrund, der Wechsel folgt sofort (wie ein Klick in die
    // Ausgabeliste im selben Bild).
    let danach = rueckgaengig_im_hintergrund(&mut h);
    h.state_mut().ausfuehren(Aktion::ErgebnisAktiv(zwei), &ctx);
    h.run_steps(1);
    warten_bis(&mut h, "zweites Ergebnis geladen", |a| {
        a.retusche.offen_nummer() == Some(zwei) && !a.retusche.beschaeftigt()
    });
    assert_eq!(
        gespeicherte_striche(&ordner),
        danach,
        "Stand nach Rückgängig gesichert"
    );
    h.state_mut().ausfuehren(Aktion::ErgebnisAktiv(eins), &ctx);
    h.run_steps(1);
    warten_bis(&mut h, "erstes wieder geladen", |a| {
        a.retusche.offen_nummer() == Some(eins) && sperre(a).is_none()
    });
    assert_eq!(striche(h.state()), danach);
}

/// Verwerfen im Hintergrund: Danach sind Dateien und Merkmal weg, und die neu geladene
/// Retusche ist leer (kein verspätetes Laden setzt alte Striche wieder ein).
#[test]
fn verwerfen_im_hintergrund() {
    let t = Temp::neu("verwerfen");
    let s = sitzung(&t.0, 1);
    let nummer = s.ergebnisse[0].nummer;
    let ordner = s.ergebnisse[0].ordner.clone();
    let mut h = harness(s, false);
    pinsel_bereit(&mut h);
    strich(&mut h, egui::Vec2::ZERO);
    warten_bis(&mut h, "gespeichert", |a| {
        a.ergebnis(nummer).is_some_and(|e| e.retuschiert) && !a.retusche.beschaeftigt()
    });
    studio_app::retusche::verwerfen(h.state_mut());
    warten_bis(&mut h, "verworfen", |a| {
        a.ergebnis(nummer).is_some_and(|e| !e.retuschiert)
            && !a.retusche.beschaeftigt()
            && sperre(a).is_none()
    });
    assert!(!ordner.join(RETUSCHE_ERGEBNIS).exists());
    assert!(!ordner.join(STRICHE).exists());
    assert_eq!(striche(h.state()), 0, "neu geladen ohne Striche");
    assert!(h
        .state()
        .meldung
        .as_ref()
        .is_some_and(|m| m.text.contains("verworfen")));
}

/// Gleiche Größe am Schirm, zwei Zoomstufen: Die Größe in Bildpixeln steht im Verhältnis
/// der Zoomstufen. Standard 40 px am Schirm.
#[test]
fn pinselgroesse_gilt_am_schirm() {
    let t = Temp::neu("groesse");
    let s = sitzung(&t.0, 1);
    let mut h = harness(s, true);
    assert!((h.state().retusche.schirm - SCHIRM_STANDARD).abs() < f32::EPSILON);
    assert!((SCHIRM_STANDARD - 40.0).abs() < f32::EPSILON);
    pinsel_bereit(&mut h);
    let flaeche = h.get_by_label("Bildfläche").rect();
    let (b, hh) = {
        let r = h.state().retusche.retusche().unwrap();
        (r.bild().breite as f32, r.bild().hoehe as f32)
    };
    let fit = (flaeche.width() / b).min(flaeche.height() / hh);
    strich(&mut h, egui::Vec2::ZERO);
    let eingepasst = h.state().retusche.retusche().unwrap().striche()[0].groesse;
    assert!(
        (eingepasst - 40.0 / fit).abs() < 0.01,
        "eingepasst {eingepasst} Bildpixel, erwartet {}",
        40.0 / fit
    );
    // 100 %: ein Bildpixel je physischem Pixel; hier ein Punkt je Pixel.
    h.key_press(Key::Num1);
    h.run_steps(2);
    strich(&mut h, egui::Vec2::ZERO);
    let hundert = h.state().retusche.retusche().unwrap().striche()[1].groesse;
    assert!((hundert - 40.0).abs() < 0.01, "100 %: {hundert}");
    assert!(((eingepasst / hundert) - 1.0 / fit).abs() < 0.001);
    // `]` vergrößert am Schirm.
    h.event(egui::Event::Text("]".into()));
    h.run_steps(1);
    assert!((h.state().retusche.schirm - 48.0).abs() < 0.01);
}
