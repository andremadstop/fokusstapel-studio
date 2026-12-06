//! Quelltext-Prüftore (Kanon „RG“) als Tests: TXT-09, TXT-11, DS-01/03/05/11/16.
//!
//! Durchsucht `src/**/*.rs` ohne die mit `#[cfg(test)]` markierten Elemente; Testcode
//! darf Rohformate benutzen. Ausnahmen stehen mit Grund in `AUSNAHMEN`.
use std::path::{Path, PathBuf};

/// (Datei-Endung, Zeilenstück, Grund) – bewusst kurz halten.
const AUSNAHMEN: &[(&str, &str, &str)] = &[(
    "bild.rs",
    "MESSUNG",
    "Maschinenlesbare Messzeile im Protokoll, keine Oberfläche",
)];

fn dateien(wurzel: &Path, aus: &mut Vec<PathBuf>) {
    let Ok(eintraege) = std::fs::read_dir(wurzel) else {
        return;
    };
    for e in eintraege.flatten() {
        let p = e.path();
        if p.is_dir() {
            dateien(&p, aus);
        } else if p.extension().is_some_and(|x| x == "rs") {
            aus.push(p);
        }
    }
}

/// Alle Nicht-Test-Zeilen als (Datei, Nummer, Text).
pub(crate) fn quelltext() -> Vec<(String, usize, String)> {
    let wurzel = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut liste = Vec::new();
    dateien(&wurzel, &mut liste);
    liste.sort();
    let mut zeilen = Vec::new();
    for p in liste {
        let name = p
            .strip_prefix(&wurzel)
            .unwrap_or(&p)
            .to_string_lossy()
            .into_owned();
        if name.ends_with("ferntests.rs") || name.ends_with("tore.rs") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        // `#[cfg(test)]` überspringt das folgende Element bis zur schließenden Klammer;
        // Klammern in Zeichenketten gleichen sich in diesem Bestand aus.
        let mut test_tiefe: Option<i32> = None;
        for (n, z) in text.lines().enumerate() {
            if z.trim_start().starts_with("#[cfg(test)]") {
                test_tiefe = Some(0);
                continue;
            }
            if let Some(t) = test_tiefe.as_mut() {
                *t += z.matches('{').count() as i32 - z.matches('}').count() as i32;
                if *t <= 0 && (z.contains('}') || z.trim_end().ends_with(';')) {
                    test_tiefe = None;
                }
                continue;
            }
            let ausnahme = AUSNAHMEN
                .iter()
                .any(|(datei, stueck, _)| name.ends_with(datei) && z.contains(stueck));
            if !ausnahme && !z.trim_start().starts_with("//") {
                zeilen.push((name.clone(), n + 1, z.to_owned()));
            }
        }
    }
    zeilen
}

/// Findet `{…:.N}` (feste Nachkommastellen ohne Formatierer).
fn kommaformat(z: &str) -> bool {
    let b = z.as_bytes();
    (0..b.len().saturating_sub(3))
        .any(|i| b[i] == b':' && b[i + 1] == b'.' && b[i + 2].is_ascii_digit() && b[i + 3] == b'}')
}

fn bericht(treffer: &[(String, usize, String)]) -> String {
    treffer
        .iter()
        .map(|(d, n, z)| format!("{d}:{n}: {}", z.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn txt_09_kommazahlen_nur_ueber_formatierer() {
    let treffer: Vec<_> = quelltext()
        .into_iter()
        .filter(|(_, _, z)| kommaformat(z))
        .collect();
    assert!(
        treffer.is_empty(),
        "Dezimalpunkt in der Oberfläche; fokus_texte::fmt_zahl/fmt_einheit nutzen:\n{}",
        bericht(&treffer)
    );
}

/// Kommazahl-Literal wie `0.5` (Ziffer, Punkt, Ziffer).
fn kommaliteral(z: &str) -> bool {
    let b = z.as_bytes();
    (1..b.len().saturating_sub(1))
        .any(|i| b[i] == b'.' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit())
}

/// egui formatiert Zahlen in `Slider`/`DragValue` selbst mit Dezimalpunkt. Ein Regler oder
/// Feld mit Kommazahl-Bereich braucht deshalb `komma_regler`/`komma_feld` oder ganze Zahlen.
#[test]
fn txt_09_zahlwidgets_mit_komma() {
    let zeilen = quelltext();
    let mut treffer = Vec::new();
    for (i, (datei, n, z)) in zeilen.iter().enumerate() {
        if !(z.contains("Slider::new(") || z.contains("DragValue::new(")) {
            continue;
        }
        // Ausdruck: Vorzeile (Hülle) bis zum Ende der Anweisung, höchstens 8 Zeilen.
        let mut fenster = String::new();
        if i > 0 && zeilen[i - 1].0 == *datei {
            fenster.push_str(&zeilen[i - 1].2);
        }
        for (d, _, folge) in zeilen[i..].iter().take(8) {
            if d != datei {
                break;
            }
            fenster.push_str(folge);
            if folge.contains(';') || folge.contains(".changed()") {
                break;
            }
        }
        let ganz = fenster.contains("fixed_decimals(0)");
        let komma = fenster.contains("komma_regler(") || fenster.contains("komma_feld(");
        if kommaliteral(&fenster) && !ganz && !komma {
            treffer.push((datei.clone(), *n, z.clone()));
        }
    }
    assert!(
        treffer.is_empty(),
        "Zahl-Widget mit Dezimalpunkt; komponenten::komma_regler/komma_feld nutzen:\n{}",
        bericht(&treffer)
    );
}

#[test]
fn txt_09_uhrzeiten_in_ortszeit() {
    let treffer: Vec<_> = quelltext()
        .into_iter()
        .filter(|(_, _, z)| z.contains("UTC"))
        .collect();
    assert!(
        treffer.is_empty(),
        "UTC in der Oberfläche:\n{}",
        bericht(&treffer)
    );
}

#[test]
fn txt_11_keine_systemsprache_in_beschriftungen() {
    let widgets = [
        "label(",
        "heading(",
        "button(",
        "small_button(",
        "on_hover_text(",
        "weak(",
    ];
    let roh = ["{:?}", "{e}", "{err}", ":?}"];
    let treffer: Vec<_> = quelltext()
        .into_iter()
        .filter(|(_, _, z)| {
            widgets.iter().any(|w| z.contains(w)) && roh.iter().any(|r| z.contains(r))
        })
        .collect();
    assert!(
        treffer.is_empty(),
        "Rohfehler oder Debug-Format in Beschriftungen:\n{}",
        bericht(&treffer)
    );
}

#[test]
fn kommaformat_erkennt_muster() {
    assert!(kommaformat(r#"format!("{:.1} s", x)"#));
    assert!(kommaformat(r#"format!("{wert:.2}")"#));
    assert!(!kommaformat(r#"format!("{}", fmt_zahl(x, 1))"#));
}

/// Zeichen aus Symbolblöcken (Pfeile, Formen, Dingbats, Emoji), die eine Schrift brauchen.
fn symbol(c: char) -> bool {
    matches!(c as u32, 0x2100..=0x2BFF | 0x1F000..=0x1FAFF)
}

#[test]
fn ds_11_jedes_symbol_hat_eine_glyphe() {
    let ctx = egui::Context::default();
    crate::stil::einrichten(&ctx);
    for _ in 0..2 {
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
    }
    let schrift = egui::FontId::proportional(17.0);
    let mut fehlt = std::collections::BTreeMap::<char, String>::new();
    let stufen = [
        fokus_texte::Stufe::Hinweis,
        fokus_texte::Stufe::Warnung,
        fokus_texte::Stufe::Halt,
    ]
    .map(|s| ("fokus-texte Stufe".to_owned(), 0, s.symbol().to_owned()));
    for (datei, n, z) in quelltext().into_iter().chain(stufen) {
        for c in z.chars().filter(|c| symbol(*c)) {
            if !ctx.fonts_mut(|f| f.has_glyph(&schrift, c)) {
                fehlt.entry(c).or_insert(format!("{datei}:{n}"));
            }
        }
    }
    let bericht: Vec<_> = fehlt
        .iter()
        .map(|(c, ort)| format!("{c} U+{:04X} ({ort})", *c as u32))
        .collect();
    assert!(bericht.is_empty(), "Tofu-Symbole:\n{}", bericht.join("\n"));
}

/// Zeilen außerhalb von `stil.rs`, in denen `muster` auf eine Ziffer trifft.
fn literal_nach(muster: &[&str]) -> Vec<(String, usize, String)> {
    quelltext()
        .into_iter()
        .filter(|(d, _, _)| !d.ends_with("stil.rs"))
        .filter(|(_, _, z)| {
            muster.iter().any(|m| {
                z.match_indices(m)
                    .any(|(i, _)| z[i + m.len()..].starts_with(|c: char| c.is_ascii_digit()))
            })
        })
        .collect()
}

#[test]
fn ds_01_farben_nur_aus_stil() {
    let treffer: Vec<_> = quelltext()
        .into_iter()
        .filter(|(d, _, _)| !d.ends_with("stil.rs"))
        .filter(|(_, _, z)| {
            z.contains("Color32::from_")
                || z.match_indices("Color32::")
                    .any(|(i, m)| z[i + m.len()..].starts_with(|c: char| c.is_ascii_uppercase()))
        })
        .collect();
    assert!(
        treffer.is_empty(),
        "Farbliteral außerhalb von stil.rs (Rolle anlegen):\n{}",
        bericht(&treffer)
    );
}

#[test]
fn ds_03_abstaende_und_radien_aus_der_skala() {
    let treffer = literal_nach(&[
        "add_space(",
        "Margin::same(",
        "Margin::symmetric(",
        "inner_margin(",
        "outer_margin(",
        "CornerRadius::same(",
    ]);
    assert!(
        treffer.is_empty(),
        "Abstand oder Radius als Literal; stil::abstand / RADIUS_* nutzen:\n{}",
        bericht(&treffer)
    );
}

#[test]
fn ds_05_schriftgroessen_aus_der_typoskala() {
    let treffer = literal_nach(&[
        "zahl(",
        "FontId::new(",
        "FontId::proportional(",
        "FontId::monospace(",
        ".size(",
    ]);
    assert!(
        treffer.is_empty(),
        "Schriftgröße als Literal; stil::SCHRIFT_* nutzen:\n{}",
        bericht(&treffer)
    );
}

#[test]
fn ds_16_leitfaden_nennt_jedes_token() {
    let wurzel = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stil =
        std::fs::read_to_string(wurzel.join("../fokus-gestaltung/src/stil.rs")).unwrap_or_default();
    let doku = std::fs::read_to_string(wurzel.join("../../docs/style.md")).unwrap_or_default();
    let mut fehlt = Vec::new();
    for z in stil.lines() {
        let z = z.trim_start();
        let Some(rest) = z.strip_prefix("pub const ") else {
            continue;
        };
        if rest.starts_with("fn ") {
            continue;
        }
        let name = rest.split(':').next().unwrap_or("").trim();
        if !doku.contains(&format!("`{name}`")) {
            fehlt.push(name.to_owned());
        }
    }
    assert!(
        fehlt.is_empty(),
        "docs/style.md nennt diese Token nicht: {fehlt:?}"
    );
}
