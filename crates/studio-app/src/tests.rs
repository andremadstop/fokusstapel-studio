//! Oberflächentests mit `egui_kittest`: synthetische Fokusreihe, Schnappschüsse bei
//! 1440×900 und 960×640 unter `tests/schnappschuesse/`, Tastenkürzel, Sperren.
//!
//! Schnappschüsse werden nur mit `UPDATE_SNAPSHOTS=true` geschrieben; fehlt eine Referenz,
//! scheitert der Test.
#![expect(
    clippy::unwrap_used,
    reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab; Produktionscode nutzt Fehler-Typen"
)]
#![expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "Synthetische Testbilder unter 2^16 Pixel Kante, Farbwerte auf 0..255 begrenzt; kurze Namen für Bildkoordinaten (u, v, r) wie in der Formel"
)]

use crate::{
    app::{dateiname, dauer_text, format_fuer_ziel, kurzname, Aktion, Anzeige, App, Mitte, Start},
    arbeiter::Dienste,
    ordnerwahl::Ordnerwahl,
};
use egui::{Key, Modifiers};
use egui_kittest::{
    kittest::{NodeT, Queryable},
    Harness,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use studio_kern::{
    sitzung::{Einstellungen, Ergebnis, Format, Quellbild, Sitzung},
    vorschau::Miniatur,
    KernFehler, Methode, MethodenParameter,
};

/// wgpu-/Mesa-Geräte nacheinander erzeugen (paralleles Anlegen stürzt im Loader ab).
static GPU: Mutex<()> = Mutex::new(());

const ANZAHL: usize = 5;
const BREITE: u32 = 480;
const HOEHE: u32 = 320;
const ORDNER: &str = "/synthetisch/reihe";
const SCHAERFE: [f32; ANZAHL] = [0.18, 0.42, 0.71, 0.55, 0.27];

/// Gerenderte Fokusreihe: Tiefe wächst von links nach rechts, Bild `k` (1..=5) ist bei
/// Tiefe (k − ½)/5 scharf, sonst fehlt die feine Textur. `k = 0` ist scharf überall
/// (ein ideales Stapelergebnis). Niedriger Kontrast hält die PNG-Schnappschüsse klein.
fn fokusbild(k: usize, kante: u32) -> Miniatur {
    let massstab = (kante as f32 / BREITE.max(HOEHE) as f32).min(1.0);
    let (b, h) = (
        ((BREITE as f32 * massstab) as u32).max(1),
        ((HOEHE as f32 * massstab) as u32).max(1),
    );
    let mut rgba = Vec::with_capacity((b * h * 4) as usize);
    for y in 0..h {
        for x in 0..b {
            let (u, v) = (x as f32 / b as f32, y as f32 / h as f32);
            let fokus = (k as f32 - 0.5) / ANZAHL as f32;
            let anteil = if k == 0 {
                1.0
            } else {
                (-((u - fokus) / 0.12).powi(2)).exp()
            };
            let fein = (u * 140.0).sin() * (v * 95.0).sin() * 0.14 * anteil;
            let (dx, dy) = (u - 0.5, (v - 0.5) * 0.66);
            let r = (dx * dx + dy * dy).sqrt();
            let winkel = dy.atan2(dx);
            let bluete = r < 0.16 + 0.04 * (6.0 * winkel).cos();
            let mut farbe = if bluete {
                [0.86, 0.52 + 0.12 * (6.0 * winkel).cos(), 0.36]
            } else {
                [0.22 + 0.18 * v, 0.30 + 0.14 * u, 0.26]
            };
            for c in &mut farbe {
                *c = (*c + fein).clamp(0.0, 1.0);
            }
            rgba.extend(farbe.map(|c| (c * 255.0) as u8));
            rgba.push(255);
        }
    }
    Miniatur {
        breite: b,
        hoehe: h,
        rgba,
    }
}

/// Bildnummer aus `…/bild_00k.png`; Ergebnisse (`stapel.tiff`, `vorschau.png`) sind 0.
fn nummer(p: &Path) -> Option<usize> {
    let name = p.file_stem()?.to_str()?;
    if name == "stapel" || name == "vorschau" {
        return Some(0);
    }
    name.strip_prefix("bild_")?.parse().ok()
}

struct Zaehler {
    gespeichert: Arc<AtomicUsize>,
}

fn dienste() -> (Dienste, Zaehler) {
    let gespeichert = Arc::new(AtomicUsize::new(0));
    let g = gespeichert.clone();
    let d = Dienste {
        miniatur: Arc::new(|p, kante| {
            nummer(p)
                .map(|k| fokusbild(k, kante))
                .ok_or_else(|| KernFehler::Eingabe(format!("unbekannt: {}", p.display())))
        }),
        vollbild: Arc::new(|p| {
            nummer(p)
                .map(|k| fokusbild(k, u32::MAX))
                .ok_or_else(|| KernFehler::Eingabe(format!("unbekannt: {}", p.display())))
        }),
        schaerfe: Arc::new(|p| {
            nummer(p)
                .and_then(|k| SCHAERFE.get(k.wrapping_sub(1)).copied())
                .ok_or(KernFehler::NochNichtGebaut("Schärfemessung"))
        }),
        sitzung_speichern: Arc::new(move |_| {
            g.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
        export: Arc::new(|_, _, ziel| Ok(ziel.to_owned())),
    };
    (d, Zaehler { gespeichert })
}

fn ergebnis(nummer: u32, methode: Methode, radius: u32, glaettung: u32, dauer: f64) -> Ergebnis {
    let ordner = PathBuf::from(format!(
        "{ORDNER}/.fokusstapel-studio/ergebnisse/{nummer:03}"
    ));
    Ergebnis {
        nummer,
        einstellungen: Einstellungen {
            regler: MethodenParameter {
                methode,
                radius,
                glaettung,
            },
            ..Einstellungen::default()
        },
        quellen: (1..=ANZAHL)
            .map(|k| format!("{ORDNER}/bild_{k:03}.png").into())
            .collect(),
        bild: ordner.join("stapel.tiff"),
        vorschau: ordner.join("vorschau.png"),
        ordner,
        tiefenkarte: None,
        dauer_s: dauer,
        erstellt: 1_800_000_000,
        favorit: nummer == 1,
        retuschiert: false,
        hinweise: Vec::new(),
    }
}

/// Fünf Quellbilder, zwei Ergebnisse.
fn sitzung() -> Sitzung {
    Sitzung {
        ordner: ORDNER.into(),
        arbeitsordner: format!("{ORDNER}/.fokusstapel-studio").into(),
        quellen: (1..=ANZAHL)
            .map(|k| Quellbild {
                pfad: format!("{ORDNER}/bild_{k:03}.png").into(),
                aktiv: k != 4,
                schaerfe: None,
                zeit: None,
            })
            .collect(),
        einstellungen: Einstellungen::default(),
        ergebnisse: vec![
            ergebnis(1, Methode::Pyramide, 8, 4, 52.0),
            ergebnis(2, Methode::Gewichtet, 12, 2, 41.0),
        ],
    }
}

fn app(mit_sitzung: bool) -> (App, Zaehler) {
    let (d, z) = dienste();
    let mut a = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: None,
            dienste: d,
            vorlieben_pfad: None,
            sofort: true,
            sprache: crate::texte::Sprache::De,
        },
    );
    a.vorlieben.zuletzt = vec![
        PathBuf::from("/synthetisch/insekt-2026-11"),
        PathBuf::from("/synthetisch/muenze"),
    ];
    if mit_sitzung {
        a.sitzung_setzen(sitzung());
    }
    (a, z)
}

fn harness(a: App, breite: f32, hoehe: f32) -> Harness<'static, App> {
    Harness::builder()
        .with_size(egui::vec2(breite, hoehe))
        .with_theme(egui::Theme::Dark)
        .with_context_setup(fokus_gestaltung::stil::einrichten)
        .build_ui_state(|ui, a: &mut App| a.zeichnen(ui), a)
}

/// Läuft, bis alle Miniaturen, Schärfewerte und Kacheln da sind.
fn fertig(h: &mut Harness<'_, App>) {
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state().beschaeftigt() {
            h.run_steps(2);
            return;
        }
    }
    panic!("Hintergrundarbeit wird nicht fertig");
}

fn schnappschuss(h: &mut Harness<'_, App>, name: &str) {
    let bild = h.render().unwrap();
    let pfad = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/schnappschuesse")
        .join(format!("{name}.png"));
    if std::env::var("UPDATE_SNAPSHOTS").as_deref() == Ok("true") {
        std::fs::create_dir_all(pfad.parent().unwrap()).unwrap();
        bild.save(&pfad).unwrap();
    }
    let alt = image::open(&pfad)
        .unwrap_or_else(|e| {
            panic!(
                "Referenz {} fehlt ({e}): bewusst mit UPDATE_SNAPSHOTS=true erzeugen",
                pfad.display()
            )
        })
        .into_rgba8();
    fokus_gestaltung::vergleich::gleich_bis_auf_rundung(&bild, &alt, name);
}

fn gpu() -> std::sync::MutexGuard<'static, ()> {
    GPU.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn startfenster_ohne_sitzung() {
    let _g = gpu();
    for (b, h, name) in [(1440.0, 900.0, "start-1440"), (960.0, 640.0, "start-960")] {
        let mut hn = harness(app(false).0, b, h);
        fertig(&mut hn);
        hn.get_by_label("Ordner öffnen");
        hn.get_by_label("/synthetisch/muenze");
        assert!(hn.query_by_label("Rendern").is_none());
        schnappschuss(&mut hn, name);
    }
}

#[test]
fn fenster_mit_synthetischer_sitzung() {
    let _g = gpu();
    for (b, h, name) in [
        (1440.0, 900.0, "sitzung-1440"),
        (960.0, 640.0, "sitzung-960"),
    ] {
        let mut hn = harness(app(true).0, b, h);
        fertig(&mut hn);
        for k in 1..=ANZAHL {
            let name = format!("Quellbild {k:03} verwenden");
            assert!(!hn.get_by_label(&name).accesskit_node().is_disabled());
        }
        hn.get_by_label("Ergebnis 1");
        hn.get_by_label("Ergebnis 2");
        assert!(!hn.get_by_label("Rendern").accesskit_node().is_disabled());
        // Schärfe aus dem Arbeitsthread ist in der Sitzung angekommen.
        let s = hn.state().sitzung.clone().unwrap();
        let werte: Vec<f32> = s.quellen.iter().map(|q| q.schaerfe.unwrap()).collect();
        assert_eq!(werte, SCHAERFE);
        schnappschuss(&mut hn, name);
    }
    // Vorher/Nachher: aktives Ergebnis 2 links, Quelle 003 rechts.
    let mut hn = harness(app(true).0, 1440.0, 900.0);
    fertig(&mut hn);
    hn.state_mut().auswahl = Some(2);
    hn.key_press(Key::Space);
    fertig(&mut hn);
    assert!(hn.state().ansicht.vergleich);
    // Die Schilder auf dem Bild nennen beide Seiten; die Werkzeugzeile wiederholt sie nicht.
    assert!(hn
        .query_by_label("Ergebnis 2 · Gewichtet 12/2 · 41\u{202F}s  |  Quelle 003")
        .is_none());
    schnappschuss(&mut hn, "vergleich-1440");
}

#[test]
fn rendern_gesperrt_bei_einem_aktiven_bild() {
    let _g = gpu();
    let (mut a, _) = app(true);
    if let Some(s) = &mut a.sitzung {
        crate::quellen::nur_dieses(s, 1);
    }
    let mut h = harness(a, 1440.0, 900.0);
    fertig(&mut h);
    assert!(h.get_by_label("Rendern").accesskit_node().is_disabled());
    assert_eq!(
        h.state().render_sperre(),
        Some("Mindestens zwei aktive Quellbilder nötig")
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run_steps(2);
    assert!(!h.state().rendert());
    let m = h.state().meldung.clone().unwrap();
    assert!(m.text.starts_with("Rendern gesperrt"), "{}", m.text);
    schnappschuss(&mut h, "gesperrt-1440");
}

#[test]
fn tastenkuerzel_wirken_und_ruhen_im_textfeld() {
    let _g = gpu();
    let mut h = harness(app(true).0, 1440.0, 900.0);
    fertig(&mut h);
    h.key_press(Key::Num1);
    h.run_steps(2);
    assert!((h.state().ansicht.blick.zoom - 1.0).abs() < 1e-6);
    h.key_press(Key::Num0);
    h.run_steps(2);
    assert_eq!(h.state().ansicht.blick.zoom, 0.0);
    h.key_press(Key::PageDown);
    h.key_press(Key::PageDown);
    h.run_steps(2);
    assert_eq!(h.state().auswahl, Some(2));
    assert_eq!(h.state().anzeige, Anzeige::Quelle(2));
    h.key_press(Key::PageUp);
    h.run_steps(2);
    assert_eq!(h.state().auswahl, Some(1));
    for _ in 0..9 {
        h.key_press(Key::PageDown);
    }
    h.run_steps(2);
    assert_eq!(h.state().auswahl, Some(ANZAHL - 1), "bleibt am Ende stehen");
    h.key_press(Key::Space);
    h.run_steps(2);
    assert!(h.state().ansicht.vergleich);
    h.key_press(Key::Space);
    h.run_steps(2);
    assert!(!h.state().ansicht.vergleich);
    h.key_press(Key::F1);
    h.run_steps(2);
    assert!(matches!(h.state().mitte, Mitte::Hilfe));
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(matches!(h.state().mitte, Mitte::Bild));
    h.key_press_modifiers(Modifiers::COMMAND, Key::O);
    h.run_steps(2);
    assert!(matches!(h.state().mitte, Mitte::Ordnerwahl(_)));
    // Im Pfadfeld ist „1“ Text, kein Zoom.
    h.get_by_role(egui::accesskit::Role::TextInput).click();
    h.run_steps(2);
    h.key_press(Key::Num1);
    h.run_steps(2);
    assert_eq!(h.state().ansicht.blick.zoom, 0.0);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(matches!(h.state().mitte, Mitte::Bild));
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(2);
    match &h.state().mitte {
        Mitte::Ordnerwahl(w) => {
            let erwartet = dateiname(
                Path::new(ORDNER),
                h.state().ergebnis(2).unwrap(),
                Format::Tiff16,
            );
            assert_eq!(
                w.zweck,
                crate::ordnerwahl::Zweck::Speichern {
                    nummer: 2,
                    dateiname: erwartet
                }
            );
        }
        _ => panic!("Strg+S öffnet „Speichern unter“"),
    }
}

#[test]
fn haken_setzen_speichert_entprellt() {
    let _g = gpu();
    let (a, z) = app(true);
    let mut h = harness(a, 1440.0, 900.0);
    fertig(&mut h);
    // Schärfewerte sind eine Änderung: abwarten, bis sie gespeichert sind.
    h.run_steps(90);
    let vorher = z.gespeichert.load(Ordering::SeqCst);
    assert!(!h.state().ungespeichert());
    h.get_by_label("Quellbild 003 verwenden").click();
    h.run_steps(2);
    assert!(!h.state().sitzung.as_ref().unwrap().quellen[2].aktiv);
    assert!(h.state().ungespeichert());
    assert_eq!(
        z.gespeichert.load(Ordering::SeqCst),
        vorher,
        "noch entprellt"
    );
    h.run_steps(90);
    assert_eq!(z.gespeichert.load(Ordering::SeqCst), vorher + 1);
    assert!(!h.state().ungespeichert());
}

#[test]
fn ergebnis_loeschen_fragt_im_panel_nach() {
    let _g = gpu();
    let mut h = harness(app(true).0, 1440.0, 900.0);
    fertig(&mut h);
    // Echter Weg: Rechtsklick auf das Ergebnis, „Löschen …“ im Kontextmenü.
    h.get_by_label("Ergebnis 2").click_secondary();
    h.run_steps(2);
    h.get_by_label("Löschen …").click();
    h.run_steps(2);
    assert_eq!(h.state().loeschen_frage, Some(2));
    assert_eq!(
        h.state().sitzung.as_ref().unwrap().ergebnisse.len(),
        2,
        "erst nach Bestätigung"
    );
    h.get_by_label("Behalten");
    h.get_by_label("Löschen").click();
    h.run_steps(2);
    let s = h.state().sitzung.clone().unwrap();
    assert_eq!(
        s.ergebnisse.iter().map(|e| e.nummer).collect::<Vec<_>>(),
        [1]
    );
    assert_eq!(h.state().aktiv, Some(1));
    assert!(h.state().loeschen_frage.is_none());
}

#[test]
fn klick_auf_ergebnis_macht_es_aktiv() {
    let _g = gpu();
    let mut h = harness(app(true).0, 1440.0, 900.0);
    fertig(&mut h);
    h.get_by_label("Ergebnis 1").click();
    h.run_steps(2);
    assert_eq!(h.state().aktiv, Some(1));
    assert_eq!(h.state().anzeige, Anzeige::Ergebnis(1));
}

#[test]
fn ordnerwahl_liest_ordner_im_arbeitsthread() {
    let _g = gpu();
    let o = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/studio-app-ordnerwahl")
        .join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&o);
    std::fs::create_dir_all(o.join("reihe-a")).unwrap();
    std::fs::create_dir_all(o.join("reihe-b")).unwrap();
    let (mut a, _) = app(false);
    a.mitte = Mitte::Ordnerwahl(Ordnerwahl::oeffnen(o.clone(), &mut a.arbeiter));
    let mut h = harness(a, 960.0, 640.0);
    fertig(&mut h);
    h.get_by_label("⏵ reihe-a");
    assert!(h
        .get_by_label("Öffnen · 0 Bilder")
        .accesskit_node()
        .is_disabled());
    h.get_by_label("⏵ reihe-b").click();
    fertig(&mut h);
    match &h.state().mitte {
        Mitte::Ordnerwahl(w) => assert_eq!(w.pfad, o.join("reihe-b")),
        _ => panic!("Ordnerwahl bleibt offen"),
    }
    let _ = std::fs::remove_dir_all(&o);
}

#[test]
fn kurzname_und_dateiname() {
    let e = ergebnis(3, Methode::Tiefenkarte, 5, 3, 62.6);
    assert_eq!(kurzname(&e), "Tiefenkarte 5/3 · 1:03\u{202F}min");
    let e = ergebnis(1, Methode::Pyramide, 8, 4, 52.0);
    assert_eq!(kurzname(&e), "Pyramide 8/4 · 52\u{202F}s");
    let o = Path::new(ORDNER);
    // Regel aus §4 mit der Endung der eingestellten Ausgabe, nicht der beim Rendern.
    assert_eq!(
        dateiname(o, &e, Format::Jpeg { qualitaet: 90 }),
        "reihe_pyramide-8-4.jpg"
    );
    assert_eq!(dateiname(o, &e, Format::Tiff16), "reihe_pyramide-8-4.tiff");
    assert_eq!(dateiname(o, &e, Format::Png16), "reihe_pyramide-8-4.png");
    // Was die App vorschlägt, hat immer einen Namen und eine Endung, die beim Speichern
    // genau ein Format bestimmt (auch wenn der Kern den Vorschlag liefert).
    let name = dateiname(o, &e, Format::Png16);
    let (f, ziel) = format_fuer_ziel(Path::new(&name), Format::Png16);
    assert!(
        !name.is_empty() && Path::new(&name).extension().is_some(),
        "{name}"
    );
    assert_eq!(
        ziel,
        Path::new(&name),
        "Vorschlag braucht keine angehängte Endung"
    );
    assert!(matches!(
        f,
        Format::Png16 | Format::Tiff16 | Format::Jpeg { .. }
    ));
}

#[test]
fn endung_im_dateinamen_bestimmt_das_format() {
    let tiff = Format::Tiff16;
    let jpeg = Format::Jpeg { qualitaet: 70 };
    for (ziel, eingestellt, format, aus) in [
        ("/z/a.tiff", jpeg, Format::Tiff16, "/z/a.tiff"),
        ("/z/a.TIF", jpeg, Format::Tiff16, "/z/a.TIF"),
        ("/z/a.png", tiff, Format::Png16, "/z/a.png"),
        ("/z/a.jpg", jpeg, jpeg, "/z/a.jpg"),
        (
            "/z/a.jpeg",
            tiff,
            Format::Jpeg {
                qualitaet: crate::einstellungen::JPEG_STANDARD,
            },
            "/z/a.jpeg",
        ),
        ("/z/a", tiff, Format::Tiff16, "/z/a.tiff"),
        ("/z/a.v2", jpeg, jpeg, "/z/a.v2.jpg"),
    ] {
        assert_eq!(
            format_fuer_ziel(Path::new(ziel), eingestellt),
            (format, PathBuf::from(aus)),
            "{ziel}"
        );
    }
}

#[test]
fn speichern_unter_folgt_der_endung_nicht_dem_alten_vorschlag() {
    let _g = gpu();
    let (d, _) = dienste();
    let gesehen = Arc::new(Mutex::new(Vec::new()));
    let g = gesehen.clone();
    let d = Dienste {
        export: Arc::new(move |_, f, ziel| {
            g.lock().unwrap().push((f, ziel.to_owned()));
            Ok(ziel.to_owned())
        }),
        ..d
    };
    let mut a = App::mit_start(
        &egui::Context::default(),
        Start {
            ordner: None,
            dienste: d,
            vorlieben_pfad: None,
            sofort: true,
            sprache: crate::texte::Sprache::De,
        },
    );
    a.sitzung_setzen(sitzung());
    let ctx = egui::Context::default();
    // Vorschlag „….tiff“ steht im Dialog, rechts wird JPEG gewählt: Die Datei bleibt TIFF.
    a.sitzung.as_mut().unwrap().einstellungen.format = Format::Jpeg { qualitaet: 80 };
    a.ausfuehren(
        Aktion::Exportieren {
            nummer: 1,
            ziel: "/z/reihe_pyramide-8-4.tiff".into(),
        },
        &ctx,
    );
    // Name ohne Endung: das eingestellte Format mit seiner Endung.
    a.ausfuehren(
        Aktion::Exportieren {
            nummer: 1,
            ziel: "/z/ohne".into(),
        },
        &ctx,
    );
    assert_eq!(
        *gesehen.lock().unwrap(),
        [
            (Format::Tiff16, PathBuf::from("/z/reihe_pyramide-8-4.tiff")),
            (Format::Jpeg { qualitaet: 80 }, PathBuf::from("/z/ohne.jpg")),
        ]
    );
}

#[test]
fn ergebnis_einer_anderen_reihe_kommt_nicht_in_die_offene_liste() {
    let (mut a, _) = app(true);
    let fremd = ergebnis(2, Methode::Tiefenkarte, 5, 3, 10.0);
    assert!(!a.ergebnis_einlegen(Some(Path::new("/synthetisch/andere")), fremd.clone()));
    assert!(!a.ergebnis_einlegen(None, fremd));
    let s = a.sitzung.as_ref().unwrap();
    assert_eq!(s.ergebnisse.len(), 2);
    assert_eq!(
        s.ergebnisse[1].einstellungen.regler.methode,
        Methode::Gewichtet
    );
    assert_eq!(
        a.meldung.as_ref().unwrap().stufe,
        fokus_texte::Stufe::Warnung
    );
    // Dieselbe Reihe: übernommen, aktiv, gleiche Nummer ersetzt.
    let eigen = ergebnis(3, Methode::Tiefenkarte, 5, 3, 10.0);
    assert!(a.ergebnis_einlegen(Some(Path::new(ORDNER)), eigen));
    assert_eq!(a.aktiv, Some(3));
    assert_eq!(a.sitzung.as_ref().unwrap().ergebnisse.len(), 3);
    assert_eq!(
        a.meldung.as_ref().unwrap().stufe,
        fokus_texte::Stufe::Hinweis,
        "ohne Engine-Hinweise eine schlichte Fertigmeldung"
    );
}

#[test]
fn engine_hinweise_in_meldung_und_tooltip() {
    let (mut a, _) = app(true);
    let mut e = ergebnis(3, Methode::Pyramide, 8, 4, 10.0);
    assert!(!crate::ausgaben::kartentipp(&e).contains("Engine"));
    e.hinweise = vec!["Erster Hinweis".into(), "Zweiter Hinweis".into()];
    let tipp = crate::ausgaben::kartentipp(&e);
    assert!(tipp.contains("Hinweise der Engine:\n· Erster Hinweis\n· Zweiter Hinweis"));
    assert!(a.ergebnis_einlegen(Some(Path::new(ORDNER)), e));
    let m = a.meldung.as_ref().unwrap();
    assert_eq!(m.stufe, fokus_texte::Stufe::Warnung);
    assert!(
        m.text.ends_with("Engine: Erster Hinweis · Zweiter Hinweis"),
        "{}",
        m.text
    );
}

#[test]
fn sitzungswechsel_schreibt_offene_aenderung_der_alten_reihe() {
    let (mut a, z) = app(true);
    let ctx = egui::Context::default();
    a.ausfuehren(Aktion::Geaendert, &ctx);
    assert!(a.ungespeichert());
    let vorher = z.gespeichert.load(Ordering::SeqCst);
    let mut neu = sitzung();
    neu.ordner = "/synthetisch/andere".into();
    assert!(!a.sitzung_setzen(neu), "kein Lauf, nichts abgebrochen");
    assert_eq!(z.gespeichert.load(Ordering::SeqCst), vorher + 1);
    assert!(!a.ungespeichert());
}

#[test]
fn schliessen_schreibt_letzte_aenderung_auch_mit_arbeitsthreads() {
    let (d, z) = dienste();
    let ctx = egui::Context::default();
    let mut a = App::mit_start(
        &ctx,
        Start {
            ordner: None,
            dienste: d,
            vorlieben_pfad: None,
            sofort: false,
            sprache: crate::texte::Sprache::De,
        },
    );
    a.sitzung_setzen(sitzung());
    a.ausfuehren(Aktion::Geaendert, &ctx);
    // Weg über eframe (`on_exit`), danach fällt die App: genau ein Schreiben.
    a.schliessen();
    assert_eq!(z.gespeichert.load(Ordering::SeqCst), 1);
    drop(a);
    assert_eq!(z.gespeichert.load(Ordering::SeqCst), 1);
    // Ohne `on_exit` schreibt das Fallenlassen.
    let (d, z) = dienste();
    let mut a = App::mit_start(
        &ctx,
        Start {
            ordner: None,
            dienste: d,
            vorlieben_pfad: None,
            sofort: false,
            sprache: crate::texte::Sprache::De,
        },
    );
    a.sitzung_setzen(sitzung());
    a.ausfuehren(Aktion::Geaendert, &ctx);
    drop(a);
    assert_eq!(z.gespeichert.load(Ordering::SeqCst), 1);
}

/// Abgelegte Datei, wie sie eframe aus dem Fenstersystem meldet.
#[derive(Debug)]
struct Abgelegt(PathBuf);

impl egui::DroppedFile for Abgelegt {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn ablegen(h: &mut Harness<'_, App>, pfad: PathBuf) {
    h.input_mut().dropped_files.push(Arc::new(Abgelegt(pfad)));
}

#[test]
fn abgelegter_ordner_wird_geoeffnet() {
    let _g = gpu();
    let o = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/studio-app-ablegen")
        .join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&o);
    std::fs::create_dir_all(&o).unwrap();
    let mut h = harness(app(false).0, 960.0, 640.0);
    fertig(&mut h);
    ablegen(&mut h, o.clone());
    h.run_steps(2);
    // Der leere Ordner lässt sich nicht öffnen (bzw. der Kern ist noch nicht gebaut);
    // entscheidend ist, dass genau dieser Ordner beim Öffnen ankam.
    let m = h.state().meldung.clone().unwrap();
    assert!(m.text.contains(&o.display().to_string()), "{}", m.text);
    // Lose Dateien ohne Bild: klare Warnung statt Absturz.
    let txt = o.join("notiz.txt");
    std::fs::write(&txt, b"").unwrap();
    ablegen(&mut h, txt);
    h.run_steps(2);
    let m = h.state().meldung.clone().unwrap();
    assert_eq!(m.stufe, fokus_texte::Stufe::Warnung);
    let _ = std::fs::remove_dir_all(&o);
}

/// Zeichen aus Symbolblöcken (Pfeile, Formen, Dingbats, Emoji), die eine Schrift brauchen.
fn symbol(c: char) -> bool {
    matches!(c as u32, 0x2100..=0x2BFF | 0x1F000..=0x1FAFF)
}

#[test]
fn ds_11_jedes_symbol_der_oberflaeche_hat_eine_glyphe() {
    let ctx = egui::Context::default();
    fokus_gestaltung::stil::einrichten(&ctx);
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
    }
    let schrift = egui::FontId::proportional(17.0);
    let wurzel = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut fehlt = Vec::new();
    for e in std::fs::read_dir(&wurzel).unwrap().flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap();
        for c in text.chars().filter(|c| symbol(*c)) {
            if !ctx.fonts_mut(|f| f.has_glyph(&schrift, c)) {
                fehlt.push(format!("{c} U+{:04X} in {:?}", c as u32, e.file_name()));
            }
        }
    }
    fehlt.sort();
    fehlt.dedup();
    assert!(fehlt.is_empty(), "Tofu-Symbole:\n{}", fehlt.join("\n"));
}

/// Dauer mit Sekunden statt gerundeter Minuten: 83 s und 149 s sahen vorher beide wie
/// „2 min“ aus.
#[test]
fn dauer_mit_sekunden() {
    assert_eq!(dauer_text(52), "52\u{202F}s");
    assert_eq!(dauer_text(84), "1:24\u{202F}min");
    assert_eq!(dauer_text(149), "2:29\u{202F}min");
    assert_eq!(dauer_text(3600), "1:00\u{202F}h");
}

/// Der Pinsel ist ein sichtbarer Knopf in der Werkzeugzeile, nicht nur Menü und Taste B.
#[test]
fn pinsel_knopf_in_der_werkzeugzeile() {
    let _g = gpu();
    let mut h = harness(app(true).0, 1440.0, 900.0);
    fertig(&mut h);
    assert!(!h.state().retusche.an);
    h.get_by_label("Pinsel").click();
    h.run_steps(2);
    assert!(h.state().retusche.an, "Klick schaltet den Pinsel an");
    h.get_by_label("Pinsel").click();
    h.run_steps(2);
    assert!(!h.state().retusche.an, "zweiter Klick schaltet ihn aus");
    // Ohne Ergebnis ist der Knopf gesperrt.
    let (mut a, _) = app(true);
    a.aktiv = None;
    let mut h = harness(a, 1440.0, 900.0);
    fertig(&mut h);
    assert!(h.get_by_label("Pinsel").accesskit_node().is_disabled());
}

/// Ein Zoomknopf: eingepasst führt er auf 100 %, bei 100 % zurück zum ganzen Bild.
#[test]
fn ein_zoomknopf_schaltet_zwischen_einpassen_und_hundert() {
    let _g = gpu();
    let mut h = harness(app(true).0, 960.0, 640.0);
    fertig(&mut h);
    assert!(h.query_by_label("Einpassen").is_none());
    h.get_by_label("100 %").click();
    h.run_steps(2);
    assert!((h.state().ansicht.blick.zoom - 1.0).abs() < f32::EPSILON);
    h.get_by_label("Einpassen").click();
    h.run_steps(2);
    assert!(h.state().ansicht.blick.zoom.abs() < f32::EPSILON);
    // Bei anderem Zoom bleibt der Weg auf 100 % sichtbar.
    h.state_mut().ansicht.blick.zoom = 0.37;
    h.run_steps(2);
    h.get_by_label("100 %");
}

/// Belichtung und Format klappen ein, die Kopfzeile nennt ihren Stand; Ausrichten bleibt
/// sichtbar.
#[test]
fn belichtung_und_format_klappen_ein() {
    let _g = gpu();
    let (mut a, _) = app(true);
    if let Some(s) = &mut a.sitzung {
        s.einstellungen.belichtung_ev = 0.5;
    }
    let mut h = harness(a, 1440.0, 900.0);
    fertig(&mut h);
    h.get_by_label("Ausrichten");
    assert!(h.query_by_label("JPEG").is_none(), "Format eingeklappt");
    h.get_by_label("Mehr · TIFF · +0,5\u{202F}EV").click();
    h.run_steps(3);
    h.get_by_label("JPEG");
    h.get_by_label("Belichtung");
}

/// Ein Belichtungswert außerhalb des Reglerbereichs (die Kommandozeile
/// erlaubt −20…+20 EV, der Regler −3…+3) bleibt beim Aufklappen von „Mehr“ erhalten und
/// gilt nicht als Änderung. Vorher klemmte der Regler ihn schon beim Zeichnen auf +3.
#[test]
fn belichtung_ausserhalb_des_reglers_bleibt() {
    let _g = gpu();
    let (mut a, _) = app(true);
    if let Some(s) = &mut a.sitzung {
        s.einstellungen.belichtung_ev = 5.0;
    }
    let mut h = harness(a, 1440.0, 900.0);
    fertig(&mut h);
    h.get_by_label("Mehr · TIFF · +5,0\u{202F}EV").click();
    h.run_steps(3);
    h.get_by_label("Belichtung");
    let ev = h
        .state()
        .sitzung
        .as_ref()
        .map(|s| s.einstellungen.belichtung_ev);
    assert_eq!(ev, Some(5.0));
    assert!(!h.state().ungespeichert(), "Zeichnen ist keine Änderung");
}

/// Esc schließt während des Renderns zuerst die offene Ansicht (Hilfe, Ansicht der
/// Stapelverarbeitung); erst danach bricht es das Rendern ab. Vorher brach Esc das Rendern
/// ab und ließ die Hilfe offen.
#[test]
fn esc_schliesst_erst_die_ansicht_dann_das_rendern() {
    let _g = gpu();
    let o = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/studio-app-esc")
        .join(std::process::id().to_string())
        .join("reihe");
    let _ = std::fs::remove_dir_all(&o);
    std::fs::create_dir_all(&o).unwrap();
    for k in 0..6u32 {
        image::RgbImage::from_fn(1600, 1200, |x, y| {
            let v = ((x * 7 + y * 13 + k * 31) % 251) as u8;
            image::Rgb([v, v / 2, 255 - v])
        })
        .save(o.join(format!("bild_{k:03}.png")))
        .unwrap();
    }
    let mut h = harness(app(false).0, 1440.0, 900.0);
    fertig(&mut h);
    ablegen(&mut h, o.clone());
    h.run_steps(2);
    fertig(&mut h);
    let ctx = h.ctx.clone();
    h.state_mut().ausfuehren(Aktion::Rendern, &ctx);
    assert!(h.state().rendert());
    // Gesperrte Regler nennen den Grund.
    h.run_steps(1);
    h.get_by_label("Ausrichten").hover();
    h.run_steps(30);
    assert!(
        h.query_by_label("Während des Renderns nicht änderbar")
            .is_some(),
        "gesperrter Regler ohne Grund"
    );
    h.state_mut()
        .ausfuehren(Aktion::MitteZeigen(crate::app::MitteArt::Hilfe), &ctx);
    h.state_mut().stapel.offen = true;
    h.state_mut().ausfuehren(Aktion::Abbrechen, &ctx);
    assert!(matches!(h.state().mitte, Mitte::Bild), "Hilfe geschlossen");
    assert!(h.state().stapel.offen);
    h.state_mut().ausfuehren(Aktion::Abbrechen, &ctx);
    assert!(!h.state().stapel.offen, "Stapelansicht geschlossen");
    let abbruch = |h: &Harness<'_, App>| {
        h.state()
            .meldung
            .as_ref()
            .is_some_and(|m| m.text == "Breche ab …")
    };
    assert!(!abbruch(&h), "Rendern läuft weiter");
    h.state_mut().ausfuehren(Aktion::Abbrechen, &ctx);
    assert!(abbruch(&h), "jetzt bricht Esc das Rendern ab");
    for _ in 0..600 {
        if !h.state().rendert() {
            break;
        }
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!h.state().rendert());
    let _ = std::fs::remove_dir_all(&o);
}

/// Kürzel heißen in der deutschen Oberfläche „Strg“ (wie in der Hilfe),
/// in der englischen „Ctrl“. Vorher stand überall egui's englisches „Ctrl+…“.
#[test]
fn kuerzel_in_der_sprache_der_oberflaeche() {
    use crate::{
        app::{kuerzel, STRG_R},
        texte::Sprache,
    };
    let ctx = egui::Context::default();
    let umschalt_z = egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(kuerzel(&ctx, Sprache::De, &STRG_R), "Strg+R");
    assert_eq!(kuerzel(&ctx, Sprache::De, &umschalt_z), "Strg+Umschalt+Z");
    assert_eq!(kuerzel(&ctx, Sprache::En, &STRG_R), "Ctrl+R");
}

/// Die Meldungszeile nennt nach dem Öffnen nur den Ordnernamen; der volle Pfad würde bei
/// 960 px die Bildzahl abschneiden.
#[test]
fn meldung_nennt_nur_den_ordnernamen() {
    let _g = gpu();
    let o = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/studio-app-ordnername")
        .join(std::process::id().to_string())
        .join("beispielreihe");
    let _ = std::fs::remove_dir_all(&o);
    std::fs::create_dir_all(&o).unwrap();
    for k in 1..=2 {
        image::RgbImage::from_pixel(8, 8, image::Rgb([k * 40, 80, 120]))
            .save(o.join(format!("bild_{k:03}.png")))
            .unwrap();
    }
    let mut h = harness(app(false).0, 960.0, 640.0);
    fertig(&mut h);
    ablegen(&mut h, o.clone());
    h.run_steps(2);
    let m = h.state().meldung.clone().unwrap();
    assert_eq!(m.text, "beispielreihe geöffnet · 2 Quellbilder");
    let _ = std::fs::remove_dir_all(o.parent().unwrap());
}

/// Gesperrte Knöpfe der Quellbildliste sagen, warum.
#[test]
fn alle_an_gesperrt_mit_grund() {
    let _g = gpu();
    let (mut a, _) = app(true);
    if let Some(s) = &mut a.sitzung {
        crate::quellen::alle(s, true);
    }
    let mut h = harness(a, 1440.0, 900.0);
    fertig(&mut h);
    assert!(h.get_by_label("Alle an").accesskit_node().is_disabled());
    h.get_by_label("Alle an").hover();
    h.run_steps(30);
    h.get_by_label("Alle Quellbilder sind schon an");
}

/// Ohne Ergebnis ist die Ausgabeliste eine Zeile hoch: Titel und Hinweis nebeneinander,
/// der Hinweis ganz sichtbar (vorher bei 960 × 640 unten abgeschnitten).
#[test]
fn leere_ausgabeliste_ist_eine_zeile() {
    let _g = gpu();
    let (mut a, _) = app(true);
    if let Some(s) = &mut a.sitzung {
        s.ergebnisse.clear();
    }
    a.aktiv = None;
    let mut h = harness(a, 960.0, 640.0);
    fertig(&mut h);
    let titel = h.get_by_label("Ausgaben").rect();
    let hinweis = h
        .get_by_label("Noch kein Ergebnis. Rendern (Strg+R) legt hier eins an.")
        .rect();
    assert!(
        (titel.center().y - hinweis.center().y).abs() < 4.0,
        "eine Zeile"
    );
    assert!(hinweis.max.y < 640.0 - crate::ausgaben::HOEHE_LEER / 2.0);
    schnappschuss(&mut h, "leer-960");
}

/// Methodenwechsel setzt Radius und Glättung auf die Werkseinstellung der Methode, bis
/// der Benutzer einen Regler selbst bewegt; danach bleiben seine Werte stehen.
#[test]
fn methodenwechsel_nimmt_werkseinstellung_bis_zum_eigenen_regler() {
    let _g = gpu();
    let (a, _) = app(true);
    let mut h = harness(a, 1440.0, 900.0);
    fertig(&mut h);
    let regler = |h: &Harness<'_, App>| {
        h.state()
            .sitzung
            .as_ref()
            .map(|s| s.einstellungen.regler)
            .unwrap()
    };
    assert_eq!(
        regler(&h),
        MethodenParameter::werkseinstellung(Methode::Pyramide)
    );
    assert!(!h.state().regler_verstellt);
    h.get_by_label("Gewichtet").click();
    h.run_steps(3);
    assert_eq!(
        regler(&h),
        MethodenParameter::werkseinstellung(Methode::Gewichtet)
    );
    h.get_by_label("Tiefenkarte").click();
    h.run_steps(3);
    assert_eq!(
        regler(&h),
        MethodenParameter::werkseinstellung(Methode::Tiefenkarte)
    );
    // Den Radius selbst verstellen (Pfeiltaste am Regler), dann zurück zu Gewichtet.
    h.query_all_by_role(egui::accesskit::Role::Slider)
        .next()
        .unwrap()
        .focus();
    h.run_steps(1);
    h.key_press(Key::ArrowRight);
    h.run_steps(3);
    let eigen = regler(&h);
    assert_eq!(eigen.methode, Methode::Tiefenkarte);
    assert_ne!(eigen.radius, 8, "Pfeiltaste verstellt den Radius");
    assert!(h.state().regler_verstellt);
    h.get_by_label("Gewichtet").click();
    h.run_steps(3);
    assert_eq!(
        regler(&h),
        MethodenParameter {
            methode: Methode::Gewichtet,
            ..eigen
        },
        "eigene Werte bleiben beim Wechsel stehen"
    );
}

/// Eine Sitzung, deren gespeicherte Regler von der Werkseinstellung ihrer Methode
/// abweichen, gilt beim Öffnen als verstellt; ebenso nach „Einstellungen übernehmen“.
#[test]
fn gespeicherte_eigene_regler_gelten_als_verstellt() {
    let (mut a, _) = app(false);
    let mut s = sitzung();
    s.einstellungen.regler = MethodenParameter {
        methode: Methode::Tiefenkarte,
        radius: 12,
        glaettung: 6,
    };
    a.sitzung_setzen(s.clone());
    assert!(a.regler_verstellt);
    s.einstellungen.regler = MethodenParameter::werkseinstellung(Methode::Gewichtet);
    a.sitzung_setzen(s);
    assert!(!a.regler_verstellt);
    // Einstellungen eines Ergebnisses übernehmen: Ergebnis 2 hat Gewichtet 12/2 (eigene Werte).
    let ctx = egui::Context::default();
    a.ausfuehren(Aktion::EinstellungenUebernehmen(2), &ctx);
    assert!(
        a.regler_verstellt,
        "übernommene eigene Werte gelten als verstellt"
    );
    a.ausfuehren(Aktion::EinstellungenUebernehmen(1), &ctx);
    assert!(
        !a.regler_verstellt,
        "Ergebnis 1 hat Pyramide 8/4 = Werkseinstellung"
    );
}

// ----------------------------- Sprache -----------------------------

/// App wie [`app`], in der gewählten Sprache.
fn app_in(mit_sitzung: bool, sprache: crate::texte::Sprache) -> App {
    let (mut a, _) = app(mit_sitzung);
    a.sprache = sprache;
    a
}

/// Alle Texte im Zugänglichkeitsbaum (Beschriftungen und Werte).
fn alle_texte(h: &Harness<'_, App>) -> Vec<String> {
    h.query_all(egui_kittest::kittest::by())
        .flat_map(|n| {
            let k = n.accesskit_node();
            [k.label(), k.value()]
        })
        .flatten()
        .filter(|t| !t.is_empty())
        .collect()
}

/// Deutsche Merkmale, die in der englischen Oberfläche nicht vorkommen dürfen.
const DEUTSCH: &[&str] = &[
    "ä",
    "ö",
    "ü",
    "Ä",
    "Ö",
    "Ü",
    "ß",
    " und ",
    "Quell",
    "Ergebnis",
    "Einstellung",
    "Rendern",
    "Ordner",
    "Abbrechen",
    "Speichern",
    "Ausgaben",
    "Zuletzt",
    "Pinsel",
    "Stapel",
    "Datei",
    "Ansicht",
    "Bearbeiten",
    "Hilfe",
    "Bild ",
    "Bilder",
    "Reihe",
    "Glättung",
    "Methode",
    "Vorher",
    "Lupe",
    "Einpassen",
    "Beenden",
    "Retusche",
    "Härte",
    "Größe",
    "Schließen",
];

fn deutsch_in(texte: &[String]) -> Vec<String> {
    texte
        .iter()
        .filter(|t| DEUTSCH.iter().any(|d| t.contains(d)))
        .cloned()
        .collect()
}

/// Beschriftungen und Knöpfe, deren Fläche schmaler ist als ihr Text: abgeschnitten
/// (gekürzt mit „…“). Gemessen wird der Text ohne Umbruch. Bei Beschriftungen ist die
/// Fläche so hoch wie eine Zeile ihrer Schrift; gemessen wird deshalb in der größten
/// Schriftgröße der Oberfläche (`SCHRIFT_KLEIN`, `SCHRIFT`, `SCHRIFT_BETONT`), deren
/// Zeile in die Fläche passt. Bei Knöpfen enthält die Höhe den Innenabstand, dort gilt
/// die kleinste Schrift (`SCHRIFT_KLEIN`) als untere Grenze: Ein Knopftext in größerer
/// Schrift fällt erst auf, wenn er um mehr als den Größenunterschied gekürzt ist. Die
/// Grenze ist eine untere Schranke der wahren Breite, Fehlalarme gibt es also nicht.
/// Mehrzeilig umgebrochene Beschriftungen (höher als anderthalb Zeilen der kleinsten
/// Schrift) sind gewollt und zählen nicht; größere Schriften (Titel, Kennzahlen) fallen
/// damit ebenfalls heraus. Ausgenommen sind Kästchen, deren Name im
/// Zugänglichkeitsbaum kein sichtbarer Text ist („Quellbild 001 verwenden“, „Stern
/// Ergebnis 1“, in beiden Sprachen).
fn abgeschnitten(h: &Harness<'_, App>, ausnahmen: &[&str]) -> Vec<String> {
    let mut aus = Vec::new();
    for n in h.query_all(egui_kittest::kittest::by()) {
        let k = n.accesskit_node();
        let text = match k.role() {
            egui::accesskit::Role::Label => k.value(),
            egui::accesskit::Role::Button | egui::accesskit::Role::CheckBox => k.label(),
            _ => None,
        };
        let Some(text) = text else {
            continue;
        };
        if text.contains('\n') || ausnahmen.iter().any(|a| text.contains(a)) {
            continue;
        }
        let unsichtbar = k.role() == egui::accesskit::Role::CheckBox
            && crate::texte::Sprache::ALLE.iter().any(|s| {
                [
                    crate::texte::T::QuellbildVerwenden,
                    crate::texte::T::SternErgebnis,
                ]
                .iter()
                .any(|t| {
                    t.in_(*s)
                        .split('{')
                        .next()
                        .is_some_and(|v| text.starts_with(v))
                })
            });
        if unsichtbar {
            continue;
        }
        let messen = |groesse: f32| {
            h.ctx.fonts_mut(|f| {
                f.layout_no_wrap(
                    text.clone(),
                    egui::FontId::proportional(groesse),
                    egui::Color32::WHITE,
                )
                .size()
            })
        };
        let klein = messen(fokus_gestaltung::stil::SCHRIFT_KLEIN);
        let r = n.rect();
        let beschriftung = k.role() == egui::accesskit::Role::Label;
        let umgebrochen = beschriftung && r.height() > klein.y * 1.5;
        let breite = if beschriftung {
            [
                fokus_gestaltung::stil::SCHRIFT,
                fokus_gestaltung::stil::SCHRIFT_BETONT,
            ]
            .into_iter()
            .map(messen)
            .filter(|g| g.y <= r.height() + 0.5)
            .fold(klein.x, |a, g| a.max(g.x))
        } else {
            klein.x
        };
        if !umgebrochen && r.width() + 1.0 < breite * 0.95 {
            aus.push(format!(
                "„{text}“: {:.0} pt Platz, Text {:.0} pt",
                r.width(),
                breite
            ));
        }
    }
    aus
}

/// (b) Fenster in Englisch zeigt englische Menüs; der Wechsel über Ansicht, Sprache
/// wirkt sofort (nächstes Bild), wird gemerkt und in der neuen Sprache bestätigt.
#[test]
fn englisch_menues_und_wechsel_wirkt_sofort() {
    use crate::texte::Sprache;
    let _g = gpu();
    let mut h = harness(app_in(true, Sprache::En), 1440.0, 900.0);
    fertig(&mut h);
    for t in [
        "File", "Edit", "View", "Stack", "Help", "Render", "Outputs", "Settings",
    ] {
        h.get_by_label(t);
    }
    h.get_by_label("Source images");
    h.get_by_label("Result 1");
    h.get_by_label("Use source image 001");
    for t in ["Datei", "Ansicht", "Rendern", "Ausgaben", "Einstellungen"] {
        assert!(
            h.query_by_label(t).is_none(),
            "{t} in englischer Oberfläche"
        );
    }
    // Ansicht, Sprache, Deutsch.
    h.get_by_label("View").click();
    h.run_steps(2);
    h.get_by_label("Language").hover();
    h.run_steps(4);
    h.get_by_label("Language").click();
    h.run_steps(2);
    h.get_by_label("Deutsch").click();
    h.run_steps(2);
    assert_eq!(h.state().sprache, Sprache::De);
    assert_eq!(h.state().vorlieben.sprache, Some(Sprache::De));
    assert_eq!(h.state().meldung.as_ref().unwrap().text, "Sprache: Deutsch");
    for t in ["Datei", "Ansicht", "Rendern", "Ausgaben", "Einstellungen"] {
        h.get_by_label(t);
    }
    assert!(h.query_by_label("File").is_none());
    // Und zurück: ohne Neustart, gleiche Sitzung.
    h.get_by_label("Ansicht").click();
    h.run_steps(2);
    h.get_by_label("Sprache").hover();
    h.run_steps(4);
    h.get_by_label("Sprache").click();
    h.run_steps(2);
    h.get_by_label("English").click();
    h.run_steps(2);
    assert_eq!(h.state().sprache, Sprache::En);
    h.get_by_label("Render");
    assert_eq!(
        h.state().meldung.as_ref().unwrap().text,
        "Language: English"
    );
    assert!(h.state().sitzung.is_some(), "Sitzung bleibt offen");
}

/// Die gespeicherte Wahl geht der Umgebung vor; ohne Wahl gilt die Startsprache.
#[test]
fn gespeicherte_sprache_geht_vor() {
    use crate::texte::Sprache;
    let ordner = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/studio-app-sprache")
        .join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&ordner);
    let datei = ordner.join("einstellungen.json");
    let start = |sprache| Start {
        ordner: None,
        dienste: dienste().0,
        vorlieben_pfad: Some(datei.clone()),
        sofort: true,
        sprache,
    };
    let ctx = egui::Context::default();
    // Noch keine Datei: Startsprache aus der Umgebung gilt.
    let mut a = App::mit_start(&ctx, start(Sprache::En));
    assert_eq!(a.sprache, Sprache::En);
    a.sprache_setzen(Sprache::De);
    drop(a);
    // Gewählt und gespeichert: gilt auch bei englischer Umgebung.
    let a = App::mit_start(&ctx, start(Sprache::En));
    assert_eq!(a.sprache, Sprache::De);
    let _ = std::fs::remove_dir_all(&ordner);
}

/// Englische Oberfläche ohne deutschen Text: Startseite, Sitzung, alle Menüs, Hilfe,
/// Über, Ordnerdialog, Stapelansicht, Pinsel mit Retusche-Panel, Löschen-Nachfrage.
/// Fängt vergessene Texte, die der Katalogtest nicht sehen kann.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "ein Rundgang durch alle Ansichten, Schritt für Schritt lesbar"
)]
fn englische_oberflaeche_ohne_deutschen_text() {
    use crate::texte::Sprache;
    let _g = gpu();
    let mut gefunden = Vec::new();
    // Jeder Schritt nennt einen Text, der dort zu sehen sein muss: Sonst prüfte der
    // Test eine Ansicht, die gar nicht offen ist.
    let mut pruefen = |h: &Harness<'_, App>, wo: &str, erwartet: &str| {
        let texte = alle_texte(h);
        assert!(
            texte.iter().any(|t| t.starts_with(erwartet)),
            "{wo}: „{erwartet}“ fehlt in {texte:?}"
        );
        for t in deutsch_in(&texte) {
            gefunden.push(format!("{wo}: „{t}“"));
        }
    };
    // Negativkontrolle: Dieselbe Sitzung auf Deutsch hat deutsche Texte, die Prüfung
    // findet sie also.
    let mut de = harness(app_in(true, Sprache::De), 1440.0, 900.0);
    fertig(&mut de);
    assert!(
        deutsch_in(&alle_texte(&de)).len() > 10,
        "Prüfung findet kein Deutsch"
    );
    drop(de);
    // Startseite.
    let mut h = harness(app_in(false, Sprache::En), 1440.0, 900.0);
    fertig(&mut h);
    pruefen(&h, "Start", "Open folder");
    // Sitzung mit allen Menüs.
    let mut h = harness(app_in(true, Sprache::En), 1440.0, 900.0);
    fertig(&mut h);
    pruefen(&h, "Sitzung", "Render");
    for (menue, eintrag) in [
        ("File", "Quit"),
        ("Edit", "Undo"),
        ("View", "Language"),
        ("Stack", "Batch processing …"),
        ("Help", "About"),
    ] {
        h.get_by_label(menue).click();
        h.run_steps(3);
        pruefen(&h, menue, eintrag);
        h.key_press(Key::Escape);
        h.run_steps(2);
    }
    // Untermenüs Zuletzt geöffnet und Sprache.
    h.get_by_label("File").click();
    h.run_steps(2);
    h.get_by_label("Open recent").hover();
    h.run_steps(4);
    pruefen(&h, "Open recent", "/synthetisch/muenze");
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Hilfe und Über.
    let ctx = h.ctx.clone();
    h.state_mut()
        .ausfuehren(Aktion::MitteZeigen(crate::app::MitteArt::Hilfe), &ctx);
    h.run_steps(3);
    pruefen(&h, "Hilfe", "Keyboard shortcuts");
    h.state_mut()
        .ausfuehren(Aktion::MitteZeigen(crate::app::MitteArt::Ueber), &ctx);
    h.run_steps(3);
    pruefen(&h, "Über", "Back to image");
    // Ordnerdialog (Öffnen) und Speichern unter.
    h.state_mut().ausfuehren(Aktion::OrdnerwahlZeigen, &ctx);
    fertig(&mut h);
    pruefen(&h, "Ordnerdialog", "Up");
    h.state_mut()
        .ausfuehren(Aktion::SpeichernUnter(Some(1)), &ctx);
    fertig(&mut h);
    pruefen(&h, "Speichern unter", "Save result 1 as");
    h.state_mut().ausfuehren(Aktion::Abbrechen, &ctx);
    h.run_steps(2);
    // Rechtsklickmenüs einer Ergebniskarte und eines Quellbilds.
    h.get_by_label("Result 2").click_secondary();
    h.run_steps(3);
    pruefen(&h, "Kontextmenü Ergebnis", "Apply settings");
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Löschen-Nachfrage im Ausgabe-Panel.
    h.state_mut().loeschen_frage = Some(2);
    h.run_steps(2);
    pruefen(&h, "Löschen?", "Delete result 2?");
    h.state_mut().loeschen_frage = None;
    // Gesperrter Zustand: ein aktives Bild, Sperrgrund englisch (Tooltip und Meldung).
    let (frei, grund) = {
        if let Some(s) = &mut h.state_mut().sitzung {
            crate::quellen::nur_dieses(s, 1);
        }
        h.run_steps(2);
        (h.state().render_sperre(), h.state().vergleich_frei())
    };
    assert_eq!(frei, Some("At least two active source images needed"));
    let mut direkt = deutsch_in(&[grund.1.to_owned()]);
    h.get_by_label("Render").hover();
    h.run_steps(4);
    pruefen(&h, "gesperrt", "At least two active source images needed");
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run_steps(2);
    pruefen(&h, "gesperrt Meldung", "Render");
    if let Some(m) = &h.state().meldung {
        direkt.extend(deutsch_in(std::slice::from_ref(&m.text)));
    }
    if let Some(s) = &mut h.state_mut().sitzung {
        for q in &mut s.quellen {
            q.aktiv = true;
        }
    }
    h.run_steps(2);
    // Pinsel an: Retusche-Panel.
    crate::retusche::umschalten(h.state_mut());
    fertig(&mut h);
    pruefen(&h, "Retusche", "Hardness");
    crate::retusche::umschalten(h.state_mut());
    // Stapelansicht leer, mit Reihe, mit Teilen nach Zeit.
    let offen = h.state().sitzung.as_ref().map(|s| s.ordner.clone());
    h.state_mut().stapel.oeffnen(None);
    h.run_steps(3);
    pruefen(&h, "Stapel leer", "Batch processing");
    if let Some(o) = offen {
        use studio_kern::batch::{Quelle, Reihe, Status};
        let reihen = &mut h.state_mut().stapel.warteschlange.reihen;
        reihen.push(Reihe {
            name: "reihe".into(),
            quelle: Quelle::Ordner(o.clone()),
            status: Status::Wartet,
        });
        reihen.push(Reihe {
            name: "auswahl".into(),
            quelle: Quelle::Dateien(vec![o.join("bild_001.png"), o.join("bild_002.png")]),
            status: Status::Fehler("Abgebrochen".into()),
        });
        reihen.push(Reihe {
            name: "dritte".into(),
            quelle: Quelle::Dateien(vec![o.join("bild_003.png")]),
            status: Status::Abgebrochen,
        });
    }
    h.state_mut().stapel.teilen = crate::stapel::TeilenArt::Anzahl;
    h.run_steps(3);
    pruefen(&h, "Stapel mit Reihe", "Error: Cancelled");
    gefunden.extend(direkt.into_iter().map(|t| format!("Sperre/Meldung: „{t}“")));
    assert!(
        gefunden.is_empty(),
        "Deutsch in englischer Oberfläche:\n{}",
        gefunden.join("\n")
    );
}

/// (c) Schnappschuss je Sprache bei 1440 × 900, und nirgends ist ein Text abgeschnitten
/// (beide Sprachen, auch die Meldungszeile: Sie kürzt zu lange Meldungen bewusst, die
/// hier erzeugten Meldungen müssen aber ganz passen).
#[test]
fn schnappschuss_je_sprache_ohne_abgeschnittene_texte() {
    use crate::texte::Sprache;
    let _g = gpu();
    let mut fehler = Vec::new();
    for (sprache, kuerzel) in [(Sprache::De, "de"), (Sprache::En, "en")] {
        for (sitzung, name) in [(false, "start"), (true, "sitzung")] {
            let mut h = harness(app_in(sitzung, sprache), 1440.0, 900.0);
            fertig(&mut h);
            if sprache == Sprache::En {
                // Deutsch hat seine Referenzen schon (start-1440, sitzung-1440). Vor dem
                // Messen: `abgeschnitten` legt Glyphen außerhalb eines Bildes in den
                // Schriftatlas, ein Schnappschuss danach zeigte verstümmelte Schrift.
                schnappschuss(&mut h, &format!("en-{name}-1440"));
            }
            for f in abgeschnitten(&h, &[]) {
                fehler.push(format!("{kuerzel} {name}: {f}"));
            }
        }
        // Leere Ausgabeliste: Ihr Hinweis ist die einzige Zeile, die kürzen darf (sie
        // kürzt statt das Panel zu sprengen); bei 960 × 640 muss er trotzdem ganz passen.
        let mut a = app_in(true, sprache);
        if let Some(s) = &mut a.sitzung {
            s.ergebnisse.clear();
        }
        a.aktiv = None;
        let mut h = harness(a, 960.0, 640.0);
        fertig(&mut h);
        let hinweis = crate::texte::T::NochKeinErgebnis
            .in_(sprache)
            .split('.')
            .next()
            .unwrap_or_default()
            .to_owned();
        assert!(
            alle_texte(&h).iter().any(|t| t.starts_with(&hinweis)),
            "{kuerzel}: Hinweis der leeren Ausgabeliste fehlt"
        );
        for f in abgeschnitten(&h, &[]) {
            fehler.push(format!("{kuerzel} leer 960: {f}"));
        }
        // Kleinstes Fenster (960 × 640) ebenfalls ohne Kürzen.
        let mut h = harness(app_in(true, sprache), 960.0, 640.0);
        fertig(&mut h);
        for f in abgeschnitten(&h, &[]) {
            fehler.push(format!("{kuerzel} sitzung 960: {f}"));
        }
        // Stapelansicht und Retusche-Panel ebenfalls auf Kürzen prüfen.
        let mut h = harness(app_in(true, sprache), 1440.0, 900.0);
        fertig(&mut h);
        crate::retusche::umschalten(h.state_mut());
        fertig(&mut h);
        for f in abgeschnitten(&h, &[]) {
            fehler.push(format!("{kuerzel} retusche: {f}"));
        }
        h.state_mut().stapel.oeffnen(None);
        h.run_steps(3);
        for f in abgeschnitten(&h, &[]) {
            fehler.push(format!("{kuerzel} stapel: {f}"));
        }
    }
    assert!(fehler.is_empty(), "Abgeschnitten:\n{}", fehler.join("\n"));
}

/// Negativkontrolle zur Prüfung auf abgeschnittene Texte: Eine Meldung, die länger ist
/// als die Meldungszeile, wird dort gekürzt, und die Prüfung meldet sie.
#[test]
fn abgeschnitten_meldet_gekuerzten_text() {
    use crate::texte::Sprache;
    let _g = gpu();
    let (mut a, _) = app(true);
    a.sprache = Sprache::De;
    if let Some(s) = &mut a.sitzung {
        s.ergebnisse.clear();
    }
    a.aktiv = None;
    let mut h = harness(a, 960.0, 640.0);
    fertig(&mut h);
    // Einen Text zu kürzen, der nicht kürzen soll, lässt sich im Test nicht erzwingen;
    // stattdessen eine überlange Meldung in die Meldungszeile legen, die bewusst kürzt.
    h.state_mut()
        .melden(fokus_texte::Stufe::Hinweis, "x".repeat(400));
    h.run_steps(2);
    let f = abgeschnitten(&h, &[]);
    assert!(f.iter().any(|t| t.contains("xxxx")), "{f:?}");
}

/// Ansicht je Doku-Bild: Fenster, Retusche, Vorher/Nachher, Stapelverarbeitung.
#[derive(PartialEq)]
enum DokuAnsicht {
    Fenster,
    Pinsel,
    Vergleich,
    Stapel,
}

/// Synthetische Fokusreihe für [`doku_bilder`]: fünf Aufnahmen, je ein Streifen scharf.
fn doku_reihe(o: &Path) {
    let (b, hh) = (1500u32, 1000u32);
    let scharf = image::RgbImage::from_fn(b, hh, |x, y| {
        let (dx, dy) = (x as f32 - b as f32 / 2.0, y as f32 - hh as f32 / 2.0);
        let r = (dx * dx + dy * dy).sqrt();
        let w = dy.atan2(dx);
        let blatt = 260.0 + 140.0 * (6.0 * w).cos();
        if r < blatt {
            // Ringe als feines Motiv; Grün höchstens 200 + 40, kein Überlauf.
            let streifen = if ((r / 12.0) as u32).is_multiple_of(2) {
                40
            } else {
                0
            };
            image::Rgb([
                230,
                (110.0 + r / 5.0).min(200.0) as u8 + streifen,
                60 + streifen,
            ])
        } else {
            let k = ((x / 24 + y / 24) % 2) as u8;
            image::Rgb([30 + 20 * k, 70 + 50 * k + (y / 20) as u8, 40 + 20 * k])
        }
    });
    let weich = image::imageops::blur(&scharf, 6.0);
    for k in 0..5u32 {
        let (von, bis) = (k * b / 5, (k + 1) * b / 5);
        image::RgbImage::from_fn(b, hh, |x, y| {
            if (von..bis).contains(&x) {
                *scharf.get_pixel(x, y)
            } else {
                *weich.get_pixel(x, y)
            }
        })
        .save(o.join(format!("blume_{:03}.png", k + 1)))
        .unwrap();
    }
}

/// Bilder für README und Bedienung (`docs/bilder/`) bei 1440 × 900: eine synthetische
/// Fokusreihe (je Aufnahme ein anderer Streifen scharf), echt gerendert mit Pyramide 8/4 und
/// Gewichtet 16/10; Fenster, Retusche, Vorher/Nachher und Stapelverarbeitung auf
/// Englisch und Deutsch. Schreibt PNG nach `target/doku-bilder/`;
/// daraus JPEG ohne Metadaten (`magick … -strip -quality 85`). Kein Prüftest, daher
/// ignoriert.
#[test]
#[ignore = "erzeugt nur Doku-Bilder"]
fn doku_bilder() {
    use crate::texte::Sprache;
    let _g = gpu();
    let wurzel = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let ziel = wurzel.join("doku-bilder");
    let o = wurzel.join("tmp/doku-bilder/blume");
    let _ = std::fs::remove_dir_all(&o);
    std::fs::create_dir_all(&o).unwrap();
    std::fs::create_dir_all(&ziel).unwrap();
    doku_reihe(&o);
    for (sprache, ansicht, name) in [
        (Sprache::En, DokuAnsicht::Fenster, "fenster-en"),
        (Sprache::En, DokuAnsicht::Pinsel, "retusche-en"),
        (Sprache::En, DokuAnsicht::Vergleich, "vergleich-en"),
        (Sprache::En, DokuAnsicht::Stapel, "stapel-en"),
        (Sprache::De, DokuAnsicht::Fenster, "fenster"),
        (Sprache::De, DokuAnsicht::Pinsel, "retusche"),
        (Sprache::De, DokuAnsicht::Vergleich, "vergleich"),
        (Sprache::De, DokuAnsicht::Stapel, "stapel"),
    ] {
        let _ = std::fs::remove_dir_all(o.join(".fokusstapel-studio"));
        // Echte Dienste (Bildleser, Schärfe), nicht die Attrappen der übrigen Tests.
        let a = App::mit_start(
            &egui::Context::default(),
            Start {
                ordner: None,
                dienste: Dienste::default(),
                vorlieben_pfad: None,
                sofort: true,
                sprache,
            },
        );
        let mut h = harness(a, 1440.0, 900.0);
        fertig(&mut h);
        ablegen(&mut h, o.clone());
        h.run_steps(2);
        fertig(&mut h);
        // Zwei Ergebnisse in der Ausgabeliste: Pyramide 8/4, dann Gewichtet 16/10.
        let gewichtet = if sprache == Sprache::De {
            "Gewichtet"
        } else {
            "Weighted"
        };
        for runde in 0..2 {
            if runde == 1 {
                h.get_by_label(gewichtet).click();
                h.run_steps(2);
            }
            let ctx = h.ctx.clone();
            h.state_mut().ausfuehren(Aktion::Rendern, &ctx);
            for _ in 0..12_000 {
                if !h.state().rendert() {
                    break;
                }
                h.run_steps(1);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(!h.state().rendert(), "Rendern wird nicht fertig");
            fertig(&mut h);
        }
        let ctx = h.ctx.clone();
        match ansicht {
            DokuAnsicht::Fenster => {}
            DokuAnsicht::Pinsel => crate::retusche::umschalten(h.state_mut()),
            DokuAnsicht::Vergleich => {
                h.state_mut().ausfuehren(Aktion::ErgebnisAktiv(1), &ctx);
                h.state_mut().ausfuehren(Aktion::VergleichUmschalten, &ctx);
            }
            DokuAnsicht::Stapel => {
                let app = h.state_mut();
                app.stapel.oeffnen(app.sitzung.as_ref());
                let (stufe, text) = app.stapel.ablegen_in(std::slice::from_ref(&o), sprache);
                app.melden(stufe, text);
            }
        }
        for _ in 0..100 {
            fertig(&mut h);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if ansicht == DokuAnsicht::Pinsel {
            // Das Panel scrollt; „Retusche verwerfen …“ soll im Bild sein.
            let verwerfen = if sprache == Sprache::De {
                "Retusche verwerfen …"
            } else {
                "Discard retouch …"
            };
            h.get_by_label(verwerfen).scroll_to_me();
            h.run_steps(5);
        }
        h.render()
            .unwrap()
            .save(ziel.join(format!("{name}.png")))
            .unwrap();
    }
}
