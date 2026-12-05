//! Ansicht Stapelverarbeitung ohne GPU (`egui_kittest` ohne Rendern): Menü öffnet sie,
//! Drag-and-drop füllt die Schlange statt eine Sitzung zu öffnen, Start rechnet bis
//! „fertig“, gesperrte Knöpfe sagen warum.
#![expect(
    clippy::unwrap_used,
    reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab"
)]
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "Synthetische Testbilder mit kleinen, bekannten Ganzzahlen"
)]
use egui_kittest::{
    kittest::{NodeT, Queryable},
    Harness,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use studio_app::{
    app::{Aktion, App, Start},
    arbeiter::Dienste,
    stapel::TeilenArt,
};
use studio_kern::batch::{Quelle, Status};

#[derive(Debug)]
struct Abgelegt(PathBuf);

impl egui::DroppedFile for Abgelegt {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|e| e.to_string())
    }
}

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "stapel-ui-{}-{}",
            std::process::id(),
            NAECHSTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p.canonicalize().unwrap())
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn reihe(ordner: &Path, n: u32) {
    const B: u32 = 64;
    fs::create_dir_all(ordner).unwrap();
    for k in 0..n {
        let img = image::RgbImage::from_fn(B, 48, |x, y| {
            let streu = (x / 2).wrapping_mul(73_856_093) ^ (y / 2).wrapping_mul(19_349_663);
            let t = (streu.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0;
            let v = if x * n / B == k { t } else { 0.5 };
            let g = (30.0 + 190.0 * v).round() as u8;
            image::Rgb([g, g, g])
        });
        img.save(ordner.join(format!("fokus-{}.png", k + 1)))
            .unwrap();
    }
}

fn harness() -> Harness<'static, App> {
    let a = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: None,
            dienste: Dienste::default(),
            vorlieben_pfad: None,
            sofort: true,
            sprache: studio_app::texte::Sprache::De,
        },
    );
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(|ui, a: &mut App| a.zeichnen(ui), a)
}

#[test]
fn ansicht_oeffnen_ablegen_und_rechnen() {
    let t = Temp::neu();
    reihe(&t.0.join("serie"), 4);
    let mut h = harness();
    h.run();
    h.get_by_label("Stapel").click();
    h.run();
    h.get_by_label("Stapelverarbeitung …").click();
    h.run();
    assert!(h.state().stapel.offen);
    h.get_by_label("Noch keine Reihe. Ordner hinzufügen oder hierher ziehen.");
    let start = h.get_by_label("Start · 0 Reihen");
    assert!(start.accesskit_node().is_disabled());

    // Teilen nach Bildzahl, dann Ordner ablegen: zwei Reihen, keine Sitzung geöffnet.
    h.state_mut().stapel.teilen = TeilenArt::Anzahl;
    h.state_mut().stapel.anzahl = 2;
    h.state_mut().stapel.ziel = t.0.join("ziel").to_string_lossy().into_owned();
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Abgelegt(t.0.join("serie"))));
    h.run();
    assert!(h.state().sitzung.is_none(), "Ablage geht in die Schlange");
    let reihen = &h.state().stapel.warteschlange.reihen;
    assert_eq!(reihen.len(), 2);
    assert!(matches!(&reihen[0].quelle, Quelle::Dateien(d) if d.len() == 2));
    h.get_by_label("serie-01");
    h.get_by_label("serie-02");

    h.get_by_label("Start · 2 Reihen").click();
    // Feste Schritte: Solange der Stapel läuft, fordert die Ansicht Neuzeichnen an, und
    // `run` liefe je nach Tempo in seine Schrittgrenze.
    h.run_steps(2);
    assert!(h.state().stapel.laeuft());
    let beginn = Instant::now();
    while h.state().stapel.laeuft() {
        assert!(beginn.elapsed() < Duration::from_secs(300), "hängt");
        std::thread::sleep(Duration::from_millis(20));
        h.run_steps(1);
    }
    h.run_steps(12);
    let reihen = &h.state().stapel.warteschlange.reihen;
    assert!(
        reihen
            .iter()
            .all(|r| matches!(r.status, Status::Fertig { .. })),
        "{reihen:?}"
    );
    assert!(t.0.join("ziel/serie-01_pyramide-8-4.tiff").is_file());
    assert!(t.0.join("ziel/serie-02_pyramide-8-4.tiff").is_file());
    h.get_by_label("fertig · serie-01_pyramide-8-4.tiff");
    let m = h.state().meldung.clone().unwrap();
    assert!(m.text.contains("2 von 2 fertig"), "{}", m.text);
    assert!(h
        .get_by_label("Start · 0 Reihen")
        .accesskit_node()
        .is_disabled());

    h.get_by_label("Fertige entfernen").click();
    h.run();
    assert_eq!(h.state().stapel.warteschlange.reihen.len(), 0);
    h.get_by_label("Schließen").click();
    h.run();
    assert!(!h.state().stapel.offen);
}

/// Die zweite Spalte der Liste zeigt die Bildzahl, nicht den (gekürzten) Pfad: früher fiel
/// sie im Grid auf „/ho…“ zusammen und verriet den Anfang des Pfads. Der Pfad steht nur im
/// Tooltip.
#[test]
fn liste_zeigt_bildzahl_statt_pfad() {
    let t = Temp::neu();
    reihe(&t.0.join("beispielreihe"), 5);
    let mut h = harness();
    h.state_mut().stapel.oeffnen(None);
    let (_, text) = h.state_mut().stapel.ablegen(&[t.0.join("beispielreihe")]);
    assert_eq!(text, "1 Reihe hinzugefügt");
    h.run_steps(6);
    assert!(matches!(
        &h.state().stapel.warteschlange.reihen[0].quelle,
        Quelle::Ordner(_)
    ));
    h.get_by_label("beispielreihe");
    h.get_by_label("5 Bilder");
    // Gegenprobe: Kein sichtbares Bedienelement nennt den Ordnerpfad (der Temp-Ordner
    // liegt unter dem Projekt, also auch unter /home).
    let pfad = t.0.to_string_lossy().into_owned();
    assert!(h.query_by_label_contains(&pfad).is_none());
    // Tooltip nennt die Herkunft.
    h.get_by_label("5 Bilder").hover();
    h.run_steps(30);
    assert!(h
        .query_by_label_contains(&t.0.join("beispielreihe").to_string_lossy())
        .is_some());
}

/// Kleines Fenster (960 × 640): Knopfzeile und Zielfeld der Stapelansicht bleiben links
/// vom Einstellungspanel; Knöpfe rutschen ganz in die nächste Zeile, statt umzubrechen.
#[test]
fn stapelansicht_passt_ins_kleine_fenster() {
    let t = Temp::neu();
    reihe(&t.0.join("serie"), 3);
    let a = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: Some(t.0.join("serie")),
            dienste: Dienste::default(),
            vorlieben_pfad: None,
            sofort: true,
            sprache: studio_app::texte::Sprache::De,
        },
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(960.0, 640.0))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(|ui, a: &mut App| a.zeichnen(ui), a);
    let beginn = Instant::now();
    while h.state().sitzung.is_none() || h.state().beschaeftigt() {
        assert!(beginn.elapsed() < Duration::from_secs(60), "hängt");
        std::thread::sleep(Duration::from_millis(10));
        h.run_steps(1);
    }
    {
        let a = h.state_mut();
        let s = a.sitzung.clone();
        a.stapel.oeffnen(s.as_ref());
    }
    h.run_steps(3);
    h.get_by_label("Offenen Ordner hinzufügen").click();
    h.run_steps(6);
    let grenze = h.get_by_label("Einstellungen").rect().left();
    for name in [
        "Ordner hinzufügen …",
        "Offenen Ordner hinzufügen",
        "Einstellungen übernehmen",
        "Schließen",
    ] {
        let r = h.get_by_label(name).rect();
        assert!(
            r.right() <= grenze,
            "{name} ragt ins Panel: {r:?}, Grenze {grenze}"
        );
    }
    // Kein Knopf bricht seine Beschriftung um (vorher „Einst/ellun/gen über/nehm/en“).
    let zeile = h.get_by_label("Schließen").rect().height();
    let r = h.get_by_label("Einstellungen übernehmen").rect();
    assert!(r.height() < 1.5 * zeile, "Knopf umgebrochen: {r:?}");
    // „Ziel“ und Feld stehen in einer Zeile (vorher Feld allein in der nächsten).
    let ziel = h.get_by_role(egui::accesskit::Role::TextInput).rect();
    assert!(ziel.right() <= grenze, "Zielfeld ragt ins Panel: {ziel:?}");
    let beschriftung = h.get_by_label("Ziel").rect();
    assert!(
        (ziel.center().y - beschriftung.center().y).abs() < 4.0,
        "Ziel {beschriftung:?} und Feld {ziel:?} getrennt"
    );
    // Die Bildzahl des offenen Ordners folgt den Haken im Fenster.
    h.get_by_label("3 Bilder");
    h.state_mut().sitzung.as_mut().unwrap().quellen[0].aktiv = false;
    h.run_steps(2);
    h.get_by_label("2 Bilder");
}

#[test]
fn fehler_einer_reihe_steht_in_der_liste() {
    let t = Temp::neu();
    let kaputt = t.0.join("kaputt");
    fs::create_dir_all(&kaputt).unwrap();
    fs::write(kaputt.join("a.png"), b"kein PNG").unwrap();
    fs::write(kaputt.join("b.png"), b"kein PNG").unwrap();
    let mut h = harness();
    h.state_mut().stapel.oeffnen(None);
    let (_, text) = h.state_mut().stapel.ablegen(&[kaputt]);
    assert_eq!(text, "1 Reihe hinzugefügt");
    h.run();
    h.get_by_label("Start · 1 Reihe").click();
    let beginn = Instant::now();
    loop {
        h.run_steps(1);
        if !h.state().stapel.laeuft() {
            break;
        }
        assert!(beginn.elapsed() < Duration::from_secs(120), "hängt");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Das Grid misst neue Spaltenbreiten über mehrere Bilder; feste Schrittzahl statt `run`.
    h.run_steps(12);
    let st = h.state().stapel.warteschlange.reihen[0].status.clone();
    assert!(matches!(st, Status::Fehler(_)), "{st:?}");
    let m = h.state().meldung.clone().unwrap();
    assert!(m.text.contains("1 mit Fehler"), "{}", m.text);
    // Gescheiterte Reihen bleiben offen und lassen sich neu starten.
    assert!(!h
        .get_by_label("Start · 1 Reihe")
        .accesskit_node()
        .is_disabled());
}

#[test]
fn hilfe_und_ordnerwahl_liegen_ueber_der_ansicht() {
    let mut h = harness();
    h.state_mut().stapel.oeffnen(None);
    h.run();
    h.get_by_label("Stapelverarbeitung");
    h.key_press(egui::Key::F1);
    h.run();
    assert!(
        h.query_by_label("Stapelverarbeitung").is_none(),
        "Hilfe sichtbar"
    );
    assert!(h.state().stapel.offen);
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("Stapelverarbeitung");
}

#[test]
fn ende_wird_auch_bei_geschlossener_ansicht_gemeldet() {
    let t = Temp::neu();
    reihe(&t.0.join("serie"), 3);
    let mut h = harness();
    h.state_mut().stapel.oeffnen(None);
    h.state_mut().stapel.ziel = t.0.join("ziel").to_string_lossy().into_owned();
    h.state_mut().stapel.ablegen(&[t.0.join("serie")]);
    h.state_mut().stapel.starten().unwrap();
    h.state_mut().stapel.offen = false;
    let beginn = Instant::now();
    while h.state().stapel.laeuft() {
        assert!(beginn.elapsed() < Duration::from_secs(300), "hängt");
        std::thread::sleep(Duration::from_millis(20));
        h.run_steps(1);
    }
    let m = h.state().meldung.clone().unwrap();
    assert!(m.text.contains("1 von 1 fertig"), "{}", m.text);
    assert!(t.0.join("ziel/serie_pyramide-8-4.tiff").is_file());
}

/// Der Stapel rechnet den offenen Ordner: Sein Ergebnis kommt in die offene Sitzung des
/// Fensters (sonst überschriebe das Fenster es mit seiner älteren Kopie). Teilreihen
/// desselben Ordners haben eigene Sitzungen; ihre Ergebnisse bleiben draußen. Solange
/// der Stapel läuft, ist Rendern im Fenster gesperrt.
#[test]
fn ergebnis_des_offenen_ordners_kommt_ins_fenster() {
    let t = Temp::neu();
    let serie = t.0.join("serie");
    reihe(&serie, 4);
    let mut h = harness();
    h.state_mut()
        .sitzung_setzen(studio_kern::sitzung::Sitzung::oeffnen(&serie).unwrap());
    h.state_mut().stapel.oeffnen(None);
    h.state_mut().stapel.ziel = t.0.join("ziel").to_string_lossy().into_owned();
    h.state_mut().stapel.ablegen(std::slice::from_ref(&serie));
    h.state_mut().stapel.teilen = TeilenArt::Anzahl;
    h.state_mut().stapel.anzahl = 2;
    h.state_mut().stapel.ablegen(std::slice::from_ref(&serie));
    assert_eq!(h.state().stapel.warteschlange.reihen.len(), 3);
    h.run();
    h.state_mut().stapel.starten().unwrap();
    assert_eq!(
        h.state().render_sperre(),
        Some("Stapelverarbeitung läuft"),
        "nie zwei Läufe gleichzeitig"
    );
    h.run_steps(1);
    let beginn = Instant::now();
    while h.state().stapel.laeuft() {
        assert!(beginn.elapsed() < Duration::from_secs(300), "hängt");
        std::thread::sleep(Duration::from_millis(20));
        h.run_steps(1);
    }
    h.run_steps(2);
    let reihen = &h.state().stapel.warteschlange.reihen;
    assert!(
        reihen
            .iter()
            .all(|r| matches!(r.status, Status::Fertig { .. })),
        "{reihen:?}"
    );
    let s = h.state().sitzung.clone().unwrap();
    assert_eq!(s.ergebnisse.len(), 1, "nur das Ergebnis der Ordnerreihe");
    assert_eq!(s.ergebnisse[0].quellen.len(), 4);
    let platte = studio_kern::sitzung::Sitzung::oeffnen(&serie).unwrap();
    assert_eq!(platte.ergebnisse, s.ergebnisse);
    assert!(h.state().render_sperre().is_none());
}

/// Gegenrichtung der Sperre: Rendert das Fenster, startet der Stapel nicht.
#[test]
fn start_gesperrt_solange_das_fenster_rendert() {
    let t = Temp::neu();
    let serie = t.0.join("serie");
    reihe(&serie, 4);
    let mut h = harness();
    h.state_mut()
        .sitzung_setzen(studio_kern::sitzung::Sitzung::oeffnen(&serie).unwrap());
    h.state_mut().stapel.oeffnen(None);
    h.state_mut().stapel.ziel = t.0.join("ziel").to_string_lossy().into_owned();
    h.state_mut().stapel.ablegen(std::slice::from_ref(&serie));
    let ctx = h.ctx.clone();
    h.state_mut().ausfuehren(Aktion::Rendern, &ctx);
    assert!(h.state().rendert());
    h.run_steps(2);
    if h.state().rendert() {
        let start = h.get_by_label("Start · 1 Reihe");
        assert!(start.accesskit_node().is_disabled());
    }
    let beginn = Instant::now();
    while h.state().rendert() {
        assert!(beginn.elapsed() < Duration::from_secs(300), "hängt");
        std::thread::sleep(Duration::from_millis(20));
        h.run_steps(1);
    }
    h.run_steps(2);
    assert!(!h
        .get_by_label("Start · 1 Reihe")
        .accesskit_node()
        .is_disabled());
}
