//! Reicht das Speicherbudget nicht, sieht der Benutzer eine verständliche Meldung: wie viel
//! nötig, wie viel eingeplant, wie viel frei, was tun. Geprüft über die Kommandozeile mit
//! `FOKUSSTAPEL_SPEICHER_MB=1` (erzwingt ein zu kleines Budget); die Gegenprobe ohne die
//! Variable rechnet dieselbe Reihe mit dem aus dem freien Speicher abgeleiteten Budget.
#![expect(
    clippy::unwrap_used,
    reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab"
)]
#![expect(
    clippy::cast_possible_truncation,
    reason = "Synthetische Testbilder mit kleinen, bekannten Ganzzahlen"
)]
use std::{fs, path::Path, process::Command};

fn reihe(ordner: &Path) {
    fs::create_dir_all(ordner).unwrap();
    for k in 0..3_u32 {
        let img = image::RgbImage::from_fn(96, 72, |x, y| {
            let scharf = x * 3 / 96 == k;
            let v = if scharf {
                ((x ^ y) % 2) * 160 + 40
            } else {
                120
            };
            image::Rgb([v as u8; 3])
        });
        img.save(ordner.join(format!("f{k}.png"))).unwrap();
    }
}

fn stapeln(wurzel: &Path, methode: &str, budget: Option<&str>) -> (Option<i32>, String) {
    let mut befehl = Command::new(env!("CARGO_BIN_EXE_fokusstapel-studio"));
    befehl
        .args(["stapeln", &wurzel.join("reihe").to_string_lossy()])
        .args(["--methode", methode, "--ausgabe", "png", "--ziel"])
        .arg(wurzel.join(format!("ziel-{methode}")))
        .env("XDG_DATA_HOME", wurzel.join("xdg"))
        // Deutsche Meldungen festnageln, unabhängig von der Sprache der Umgebung.
        .env("LANG", "de_DE.UTF-8")
        .env_remove("LC_ALL")
        .env_remove("LC_MESSAGES")
        .env_remove("FOKUSSTAPEL_SPEICHER_MB");
    if let Some(b) = budget {
        befehl.env("FOKUSSTAPEL_SPEICHER_MB", b);
    }
    let aus = befehl.output().unwrap();
    (
        aus.status.code(),
        String::from_utf8_lossy(&aus.stderr).into_owned(),
    )
}

#[test]
fn zu_kleines_budget_gibt_verstaendliche_meldung() {
    let wurzel = std::env::temp_dir().join(format!("gross-speicher-{}", std::process::id()));
    reihe(&wurzel.join("reihe"));
    for methode in ["gewichtet", "tiefenkarte", "pyramide"] {
        let (code, text) = stapeln(&wurzel, methode, Some("1"));
        assert_eq!(code, Some(1), "{methode}: {text}");
        assert!(text.contains("Fehler: Speicherbudget prüfen:"), "{text}");
        assert!(
            text.contains("3 Aufnahmen mit 96 × 72 px braucht etwa"),
            "{text}"
        );
        assert!(text.contains("eingeplant sind 1 MiB"), "{text}");
        assert!(text.contains("Was tun:"), "{text}");
        // Genug frei: konkreter Wert für die Umgebungsvariable; sonst Programme schließen.
        assert!(
            text.contains("FOKUSSTAPEL_SPEICHER_MB=") || text.contains("Programme schließen"),
            "{text}"
        );
        // Gegenprobe: ohne die Variable reicht das abgeleitete Budget.
        let (code, text) = stapeln(&wurzel, methode, None);
        assert_eq!(code, Some(0), "{methode} ohne Budgetvorgabe: {text}");
    }
    let _ = fs::remove_dir_all(&wurzel);
}
