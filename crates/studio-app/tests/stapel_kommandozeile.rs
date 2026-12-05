//! `fokusstapel-studio stapeln …` als Prozess: Parser (gültig/ungültig), Exitcodes,
//! Ende zu Ende mit zwei synthetischen Reihen (Methode Pyramide) und einer kaputten Reihe.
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
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};
use studio_app::stapel::{befehl_lesen, Befehl};
use studio_kern::{
    batch::{Teilung, Ziel},
    sitzung::Format,
    Methode, MethodenParameter,
};

fn aufruf(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fokusstapel-studio"))
        .args(args)
        .env("XDG_DATA_HOME", std::env::temp_dir().join("stapel-kz-xdg"))
        // Deutsche Meldungen festnageln, unabhängig von der Sprache der Umgebung.
        .env("LANG", "de_DE.UTF-8")
        .env_remove("LC_ALL")
        .env_remove("LC_MESSAGES")
        .output()
        .unwrap()
}

fn lesen(args: &[&str]) -> Result<Befehl, String> {
    let v: Vec<OsString> = args.iter().map(OsString::from).collect();
    befehl_lesen(&v)
}

#[test]
fn parser_gueltige_aufrufe() {
    assert_eq!(lesen(&[]).unwrap(), Befehl::Fenster(None));
    assert_eq!(
        lesen(&["/synthetisch/reihe"]).unwrap(),
        Befehl::Fenster(Some(PathBuf::from("/synthetisch/reihe")))
    );
    for h in ["--hilfe", "--help", "-h", "hilfe"] {
        assert_eq!(lesen(&[h]).unwrap(), Befehl::Hilfe, "{h}");
    }
    assert_eq!(lesen(&["--version"]).unwrap(), Befehl::Version);
    assert_eq!(lesen(&["stapeln", "--hilfe"]).unwrap(), Befehl::Hilfe);

    let Befehl::Stapeln(a) = lesen(&["stapeln", "/s/a"]).unwrap() else {
        panic!()
    };
    assert_eq!(a.ordner, vec![PathBuf::from("/s/a")]);
    assert_eq!(a.einstellungen.regler.methode, Methode::Pyramide);
    assert_eq!(a.format, Format::Tiff16);
    assert_eq!(a.ziel, Ziel::Arbeitsordner);
    assert_eq!(a.teilung, Teilung::Keine);
    assert!(a.einstellungen.ausrichten);

    let Befehl::Stapeln(a) = lesen(&[
        "stapeln",
        "/s/a",
        "--methode",
        "Tiefenkarte",
        "--radius=12",
        "--glaettung",
        "0",
        "--ausgabe",
        "jpeg",
        "--qualitaet",
        "80",
        "--ziel",
        "/s/ziel",
        "--teilen",
        "zeit=30",
        "--belichtung",
        "-1,5",
        "--ohne-ausrichten",
        "/s/b",
        "--",
        "--seltsamer-ordner",
    ])
    .unwrap() else {
        panic!()
    };
    assert_eq!(
        a.ordner,
        ["/s/a", "/s/b", "--seltsamer-ordner"]
            .map(PathBuf::from)
            .to_vec()
    );
    assert_eq!(a.einstellungen.regler.methode, Methode::Tiefenkarte);
    assert_eq!(
        (
            a.einstellungen.regler.radius,
            a.einstellungen.regler.glaettung
        ),
        (12, 0)
    );
    assert_eq!(a.format, Format::Jpeg { qualitaet: 80 });
    assert_eq!(a.einstellungen.format, a.format);
    assert_eq!(a.ziel, Ziel::Ordner(PathBuf::from("/s/ziel")));
    assert_eq!(a.teilung, Teilung::Zeit { sekunden: 30 });
    assert!((a.einstellungen.belichtung_ev + 1.5).abs() < 1e-6);
    assert!(!a.einstellungen.ausrichten);

    let Befehl::Stapeln(a) = lesen(&[
        "stapeln",
        "/s/a",
        "--ausgabe",
        "jpg",
        "--teilen",
        "anzahl=5",
    ])
    .unwrap() else {
        panic!()
    };
    assert_eq!(a.format, Format::Jpeg { qualitaet: 92 });
    assert_eq!(a.teilung, Teilung::Anzahl { n: 5 });
}

/// Ohne --radius/--glaettung gilt die Werkseinstellung der gewählten Methode; eine
/// einzelne Angabe ersetzt nur ihren Wert. Die Reihenfolge der Optionen spielt keine Rolle.
#[test]
fn parser_werkseinstellung_je_methode() {
    let regler = |args: &[&str]| {
        let Befehl::Stapeln(a) = lesen(args).unwrap() else {
            panic!()
        };
        let r = a.einstellungen.regler;
        (r.methode, r.radius, r.glaettung)
    };
    assert_eq!(regler(&["stapeln", "/s"]), (Methode::Pyramide, 8, 4));
    for (m, deutsch, englisch) in [
        (Methode::Gewichtet, "gewichtet", "weighted"),
        (Methode::Tiefenkarte, "tiefenkarte", "depthmap"),
        (Methode::Pyramide, "pyramide", "pyramid"),
    ] {
        let w = MethodenParameter::werkseinstellung(m);
        for (option, wert) in [("--methode", deutsch), ("--method", englisch)] {
            assert_eq!(
                regler(&["stapeln", "/s", option, wert]),
                (m, w.radius, w.glaettung)
            );
        }
    }
    assert_eq!(
        regler(&["stapeln", "/s", "--methode", "gewichtet"]),
        (Methode::Gewichtet, 16, 10)
    );
    assert_eq!(
        regler(&["stapeln", "/s", "--radius", "5", "--methode", "gewichtet"]),
        (Methode::Gewichtet, 5, 10)
    );
    assert_eq!(
        regler(&["stapeln", "/s", "--methode=gewichtet", "--glaettung=2"]),
        (Methode::Gewichtet, 16, 2)
    );
}

#[test]
fn parser_ungueltige_aufrufe() {
    for args in [
        &["stapeln"][..],
        &["stapeln", "--methode", "gewichtet"],
        &["stapeln", "/s", "--methode", "d"],
        // Einzelne Buchstaben sind keine gültigen Methoden.
        &["stapeln", "/s", "--methode", "a"],
        &["stapeln", "/s", "--methode", "b"],
        &["stapeln", "/s", "--methode", "c"],
        &["stapeln", "/s", "--radius", "0"],
        &["stapeln", "/s", "--radius", "65"],
        &["stapeln", "/s", "--radius", "acht"],
        &["stapeln", "/s", "--glaettung", "21"],
        &["stapeln", "/s", "--ausgabe", "gif"],
        &["stapeln", "/s", "--qualitaet", "80"],
        &["stapeln", "/s", "--ausgabe", "jpeg", "--qualitaet", "0"],
        &["stapeln", "/s", "--ausgabe", "jpeg", "--qualitaet", "101"],
        &["stapeln", "/s", "--teilen", "zeit"],
        &["stapeln", "/s", "--teilen", "zeit=-1"],
        &["stapeln", "/s", "--teilen", "anzahl=1"],
        &["stapeln", "/s", "--teilen", "menge=3"],
        &["stapeln", "/s", "--belichtung", "21"],
        &["stapeln", "/s", "--belichtung", "NaN"],
        &["stapeln", "/s", "--ziel"],
        &["stapeln", "/s", "--unbekannt"],
        &["stapeln", "/s", "--ohne-ausrichten=ja"],
        &["--unbekannt"],
        &["/a", "/b"],
    ] {
        assert!(lesen(args).is_err(), "{args:?} müsste scheitern");
    }
}

#[test]
fn exitcodes_hilfe_version_aufruf_falsch() {
    let aus = aufruf(&["--hilfe"]);
    assert_eq!(aus.status.code(), Some(0));
    let text = String::from_utf8_lossy(&aus.stdout);
    assert!(
        text.contains("stapeln ORDNER…") && text.contains("--teilen"),
        "{text}"
    );

    let aus = aufruf(&["--version"]);
    assert_eq!(aus.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&aus.stdout).starts_with("fokusstapel-studio 0."));

    for args in [
        &["stapeln"][..],
        &["stapeln", "/s", "--radius", "99"],
        &["--gibt-es-nicht"],
    ] {
        let aus = aufruf(args);
        assert_eq!(aus.status.code(), Some(2), "{args:?}");
        assert_eq!(aus.stdout, b"");
        assert!(String::from_utf8_lossy(&aus.stderr).contains("Aufruf:"));
    }
}

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "stapel-kz-{}-{}",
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

fn textur(x: u32, y: u32) -> f32 {
    let h = (x / 2).wrapping_mul(73_856_093) ^ (y / 2).wrapping_mul(19_349_663);
    (h.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0
}

/// Fokusreihe als PNG: Bild k hat den k-ten Spaltenstreifen scharf, Rest flau.
fn reihe(ordner: &Path, n: u32) -> Vec<PathBuf> {
    const B: u32 = 96;
    fs::create_dir_all(ordner).unwrap();
    (0..n)
        .map(|k| {
            let img = image::RgbImage::from_fn(B, 72, |x, y| {
                let v = if x * n / B == k { textur(x, y) } else { 0.5 };
                let g = (30.0 + 190.0 * v).round() as u8;
                image::Rgb([g, g, g])
            });
            let p = ordner.join(format!("fokus-{}.png", k + 1));
            img.save(&p).unwrap();
            p
        })
        .collect()
}

#[test]
fn ende_zu_ende_zwei_reihen_und_eine_kaputte() {
    let t = Temp::neu();
    let eins = reihe(&t.0.join("eins"), 4);
    let zwei = reihe(&t.0.join("zwei"), 3);
    let kaputt = t.0.join("kaputt");
    fs::create_dir_all(&kaputt).unwrap();
    for k in 1..=2 {
        fs::write(kaputt.join(format!("k{k}.png")), b"kein PNG").unwrap();
    }
    let vorher: Vec<Vec<u8>> = eins
        .iter()
        .chain(&zwei)
        .map(|p| fs::read(p).unwrap())
        .collect();
    let ziel = t.0.join("ziel");
    let pfad = |o: &str| t.0.join(o).to_string_lossy().into_owned();

    let aus = aufruf(&[
        "stapeln",
        &pfad("eins"),
        &pfad("kaputt"),
        &pfad("zwei"),
        "--methode",
        "pyramide",
        "--ausgabe",
        "png",
        "--ziel",
        &ziel.to_string_lossy(),
    ]);
    let fehler = String::from_utf8_lossy(&aus.stderr);
    assert_eq!(aus.status.code(), Some(1), "{fehler}");
    let zeilen: Vec<&str> = fehler.lines().collect();
    assert_eq!(zeilen.len(), 3, "eine Zeile je Reihe: {fehler}");
    assert!(zeilen[0].starts_with("[1/3] eins: fertig"), "{}", zeilen[0]);
    assert!(
        zeilen[1].starts_with("[2/3] kaputt: Fehler:"),
        "{}",
        zeilen[1]
    );
    assert!(zeilen[2].starts_with("[3/3] zwei: fertig"), "{}", zeilen[2]);
    for name in ["eins_pyramide-8-4.png", "zwei_pyramide-8-4.png"] {
        let b = image::open(ziel.join(name)).unwrap();
        assert!(matches!(b, image::DynamicImage::ImageRgb16(_)), "{name}");
    }
    assert_eq!(fs::read_dir(&ziel).unwrap().count(), 2);
    let nachher: Vec<Vec<u8>> = eins
        .iter()
        .chain(&zwei)
        .map(|p| fs::read(p).unwrap())
        .collect();
    assert_eq!(vorher, nachher, "Quellbilder unverändert");

    // Nur gute Reihen, geteilt nach Bildzahl, Standardziel: Exitcode 0.
    let aus = aufruf(&[
        "stapeln",
        &pfad("eins"),
        "--teilen",
        "anzahl=2",
        "--ausgabe",
        "png",
    ]);
    let fehler = String::from_utf8_lossy(&aus.stderr);
    assert_eq!(aus.status.code(), Some(0), "{fehler}");
    assert_eq!(fehler.lines().count(), 2, "{fehler}");
    assert!(fehler.contains("eins-01: fertig") && fehler.contains("eins-02: fertig"));

    // Fehlender Ordner ist ein Fehler der Reihe (1), kein falscher Aufruf (2).
    let aus = aufruf(&["stapeln", &pfad("gibt-es-nicht")]);
    assert_eq!(aus.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&aus.stderr).contains("[1/1] gibt-es-nicht: Fehler:"));
}

fn zeit_setzen(p: &Path, sekunden: u64) {
    let f = fs::File::options().write(true).open(p).unwrap();
    f.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(sekunden))
        .unwrap();
}

/// Teilen erzeugt keine Reihe aus einem Bild: Rest von einem Bild kommt zur vorigen
/// Reihe, eine allein stehende Aufnahme wird übersprungen und gemeldet. Exitcode 0.
#[test]
fn teilen_ohne_einzelbild_reihen() {
    let t = Temp::neu();
    reihe(&t.0.join("drei"), 3);
    let ziel = t.0.join("ziel");
    let pfad = |o: &str| t.0.join(o).to_string_lossy().into_owned();
    let ziel_text = ziel.to_string_lossy().into_owned();
    let aus = aufruf(&[
        "stapeln",
        &pfad("drei"),
        "--teilen",
        "anzahl=2",
        "--ausgabe",
        "png",
        "--ziel",
        &ziel_text,
    ]);
    let fehler = String::from_utf8_lossy(&aus.stderr);
    assert_eq!(aus.status.code(), Some(0), "{fehler}");
    assert_eq!(fehler.lines().count(), 1, "{fehler}");
    assert!(fehler.starts_with("[1/1] drei: fertig"), "{fehler}");

    // Serie mit Testbild eine Stunde später.
    let serie = reihe(&t.0.join("serie"), 3);
    for (k, p) in serie.iter().enumerate() {
        zeit_setzen(p, 1_000_000 + k as u64);
    }
    let test = t.0.join("serie/zz-test.png");
    fs::copy(&serie[0], &test).unwrap();
    zeit_setzen(&test, 1_003_600);
    let aus = aufruf(&[
        "stapeln",
        &pfad("serie"),
        "--teilen",
        "zeit=10",
        "--ausgabe",
        "png",
        "--ziel",
        &ziel_text,
    ]);
    let fehler = String::from_utf8_lossy(&aus.stderr);
    assert_eq!(aus.status.code(), Some(0), "{fehler}");
    let zeilen: Vec<&str> = fehler.lines().collect();
    assert_eq!(zeilen.len(), 2, "{fehler}");
    assert!(
        zeilen[0].starts_with("Hinweis: einzelne Aufnahme ohne Reihe übersprungen:")
            && zeilen[0].ends_with("zz-test.png"),
        "{}",
        zeilen[0]
    );
    assert!(
        zeilen[1].starts_with("[1/1] serie: fertig"),
        "{}",
        zeilen[1]
    );
}
