//! Kommandozeile: Hilfe und falsche Aufrufe in beiden Sprachen (aus `LANG`), englische
//! Aliase. `stapeln` prüft `stapel_kommandozeile.rs`.
#![expect(
    clippy::unwrap_used,
    reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab"
)]
use std::{ffi::OsString, path::PathBuf, process::Command};
use studio_app::{
    stapel::{befehl_lesen, befehl_lesen_in, Befehl, Stapelauftrag},
    texte::Sprache,
};
use studio_kern::{
    batch::{Teilung, Ziel},
    sitzung::Format,
    Methode,
};

/// Programm mit fester Sprache der Umgebung (`LANG`), ohne vorrangige Variablen.
fn aufruf(lang: &str, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fokusstapel-studio"))
        .args(args)
        .env("LANG", lang)
        .env_remove("LC_ALL")
        .env_remove("LC_MESSAGES")
        .output()
        .unwrap()
}

#[test]
fn hilfe_und_zu_viele_argumente() {
    let aus = aufruf("de_DE.UTF-8", &["--help"]);
    assert!(aus.status.success());
    assert!(String::from_utf8_lossy(&aus.stdout).contains("fokusstapel-studio [ORDNER]"));
    let aus = aufruf("de_DE.UTF-8", &["/a", "/b"]);
    assert_eq!(aus.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&aus.stderr).contains("Zu viele Argumente"));
}

#[test]
fn hilfe_und_fehler_englisch_aus_lang() {
    for h in ["--help", "--hilfe"] {
        let aus = aufruf("en_US.UTF-8", &[h]);
        assert!(aus.status.success());
        let text = String::from_utf8_lossy(&aus.stdout);
        assert!(
            text.contains("Usage: fokusstapel-studio [FOLDER]"),
            "{text}"
        );
        assert!(text.contains("--smoothing N"), "{text}");
    }
    let aus = aufruf("en_US.UTF-8", &["/a", "/b"]);
    assert_eq!(aus.status.code(), Some(2));
    let fehler = String::from_utf8_lossy(&aus.stderr);
    assert!(fehler.contains("Too many arguments"), "{fehler}");
    assert!(fehler.contains("Usage:"), "{fehler}");
    let aus = aufruf("fr_FR.UTF-8", &["stack", "--method", "x", "/a"]);
    assert_eq!(aus.status.code(), Some(2));
    let fehler = String::from_utf8_lossy(&aus.stderr);
    assert!(
        fehler.contains("--method accepts weighted, depthmap or pyramid, not “x”"),
        "{fehler}"
    );
    // C-Locale und Deutsch bleiben deutsch.
    for lang in ["C", "C.UTF-8", "POSIX", "de_AT.UTF-8"] {
        let aus = aufruf(lang, &["--help"]);
        let text = String::from_utf8_lossy(&aus.stdout);
        assert!(
            text.contains("Aufruf: fokusstapel-studio [ORDNER]"),
            "{lang}: {text}"
        );
    }
}

fn auftrag(args: &[&str]) -> Stapelauftrag {
    let v: Vec<OsString> = args.iter().map(OsString::from).collect();
    match befehl_lesen(&v).unwrap() {
        Befehl::Stapeln(a) => a,
        b => panic!("kein Stapelauftrag: {b:?}"),
    }
}

/// Jede englische Option ergibt denselben Auftrag wie die deutsche, als `--name wert`
/// und als `--name=wert`; `stack` ist `stapeln`.
#[test]
fn englische_aliase_gleich_deutschen_optionen() {
    let deutsch = auftrag(&[
        "stapeln",
        "/s/a",
        "--methode",
        "gewichtet",
        "--radius",
        "12",
        "--glaettung",
        "3",
        "--ausgabe",
        "jpeg",
        "--qualitaet",
        "80",
        "--belichtung",
        "0,5",
        "--ohne-ausrichten",
        "--ziel",
        "/ziel",
        "--teilen",
        "zeit=30",
    ]);
    let englisch = auftrag(&[
        "stack",
        "/s/a",
        "--method",
        "weighted",
        "--radius",
        "12",
        "--smoothing",
        "3",
        "--output",
        "jpeg",
        "--quality",
        "80",
        "--exposure",
        "0.5",
        "--no-align",
        "--target",
        "/ziel",
        "--split",
        "time=30",
    ]);
    let gleich = auftrag(&[
        "stack",
        "--method=weighted",
        "--radius=12",
        "--smoothing=3",
        "--output=jpeg",
        "--quality=80",
        "--exposure=0.5",
        "--no-align",
        "--target=/ziel",
        "--split=time=30",
        "/s/a",
    ]);
    assert_eq!(englisch, deutsch);
    assert_eq!(gleich, deutsch);
    assert_eq!(deutsch.ordner, vec![PathBuf::from("/s/a")]);
    assert_eq!(deutsch.einstellungen.regler.methode, Methode::Gewichtet);
    assert_eq!(deutsch.einstellungen.regler.radius, 12);
    assert_eq!(deutsch.einstellungen.regler.glaettung, 3);
    assert_eq!(deutsch.format, Format::Jpeg { qualitaet: 80 });
    assert!(!deutsch.einstellungen.ausrichten);
    assert!((deutsch.einstellungen.belichtung_ev - 0.5).abs() < 1e-6);
    assert_eq!(deutsch.ziel, Ziel::Ordner(PathBuf::from("/ziel")));
    assert_eq!(deutsch.teilung, Teilung::Zeit { sekunden: 30 });
    // Teilen nach Anzahl: count= wie anzahl=.
    assert_eq!(
        auftrag(&["stack", "/s/a", "--split", "count=5"]).teilung,
        auftrag(&["stapeln", "/s/a", "--teilen", "anzahl=5"]).teilung
    );
    assert_eq!(
        auftrag(&["stack", "/s/a", "--split", "count=5"]).teilung,
        Teilung::Anzahl { n: 5 }
    );
    // Gemischt deutsch und englisch geht auch.
    let gemischt = |a: &[&str]| auftrag(a).einstellungen.regler;
    assert_eq!(
        gemischt(&["stapeln", "/s/a", "--method=depthmap", "--glaettung=6"]),
        gemischt(&["stack", "/s/a", "--methode=tiefenkarte", "--smoothing=6"])
    );
    for h in ["--help", "--hilfe", "help"] {
        let v = vec![OsString::from(h)];
        assert_eq!(befehl_lesen(&v).unwrap(), Befehl::Hilfe, "{h}");
    }
    let v = vec![OsString::from("stack"), OsString::from("--help")];
    assert_eq!(befehl_lesen(&v).unwrap(), Befehl::Hilfe);
}

/// Fehlermeldungen nennen die Option so, wie sie geschrieben wurde, in der Sprache.
#[test]
fn fehler_in_beiden_sprachen() {
    let lesen = |s: Sprache, args: &[&str]| {
        let v: Vec<OsString> = args.iter().map(OsString::from).collect();
        befehl_lesen_in(&v, s).unwrap_err()
    };
    assert_eq!(
        lesen(Sprache::En, &["stack", "/a", "--radius", "99"]),
        "--radius must be between 1 and 64, not 99"
    );
    assert_eq!(
        lesen(Sprache::De, &["stapeln", "/a", "--radius", "99"]),
        "--radius muss zwischen 1 und 64 liegen, nicht 99"
    );
    assert_eq!(
        lesen(Sprache::En, &["stack", "/a", "--quality", "80"]),
        "--quality only applies with --output jpeg"
    );
    assert_eq!(
        lesen(Sprache::De, &["stapeln", "/a", "--qualitaet", "80"]),
        "--qualitaet gilt nur mit --ausgabe jpeg"
    );
    assert_eq!(
        lesen(Sprache::En, &["stack"]),
        "stack needs at least one FOLDER"
    );
    assert_eq!(
        lesen(Sprache::De, &["stapeln"]),
        "stapeln braucht mindestens einen ORDNER"
    );
    assert_eq!(
        lesen(Sprache::En, &["stack", "/a", "--split", "count=1"]),
        "--split count=N needs N of at least 2 (a series has at least two images)"
    );
    // Option und Wertname so, wie sie geschrieben wurden, auch quer zur Sprache.
    assert_eq!(
        lesen(Sprache::De, &["stapeln", "/a", "--split", "count=1"]),
        "--split count=N braucht N ab 2 (eine Reihe hat mindestens zwei Bilder)"
    );
    assert_eq!(
        lesen(Sprache::En, &["stack", "/a", "--teilen", "anzahl=1"]),
        "--teilen anzahl=N needs N of at least 2 (a series has at least two images)"
    );
    assert_eq!(lesen(Sprache::En, &["--foo"]), "Unknown option --foo");
}
