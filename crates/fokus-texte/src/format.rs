//! Formatierer für alle Zahlen, Einheiten und Zeiten der Oberfläche (TXT-09).
//!
//! Regeln: Dezimalkomma, Tausender mit schmalem geschütztem Leerzeichen (U+202F),
//! Einheit mit U+202F abgesetzt, Uhrzeiten in Ortszeit, Dauern einheitlich
//! („45 s“, „12 min“, „1:23 h“).

/// Schmales geschütztes Leerzeichen zwischen Zahl und Einheit und als Tausendertrenner.
pub const SCHMAL: char = '\u{202F}';

/// Ganze Zahl mit Tausendertrenner: `1400` → „1 400“ (U+202F).
#[must_use]
pub fn fmt_ganz(wert: i64) -> String {
    let ziffern = wert.unsigned_abs().to_string();
    let mut aus = String::with_capacity(ziffern.len() + ziffern.len() / 3 * 3 + 1);
    if wert < 0 {
        aus.push('−');
    }
    for (i, z) in ziffern.chars().enumerate() {
        if i > 0 && (ziffern.len() - i).is_multiple_of(3) {
            aus.push(SCHMAL);
        }
        aus.push(z);
    }
    aus
}

/// Kommazahl mit fester Nachkommastellenzahl: `12.5, 1` → „12,5“.
#[must_use]
pub fn fmt_zahl(wert: f64, nachkomma: usize) -> String {
    if !wert.is_finite() {
        return "–".into();
    }
    let text = format!("{:.*}", nachkomma, wert.abs());
    let (ganz, rest) = text.split_once('.').unwrap_or((text.as_str(), ""));
    let ganz: i64 = ganz.parse().unwrap_or(0);
    let mut aus = fmt_ganz(ganz);
    if wert < 0.0 && text.chars().any(|c| c != '0' && c != '.') {
        aus.insert(0, '−');
    }
    if !rest.is_empty() {
        aus.push(',');
        aus.push_str(rest);
    }
    aus
}

/// Zahl mit Einheit: `12.5, 1, "mm"` → „12,5 mm“ (U+202F).
#[must_use]
pub fn fmt_einheit(wert: f64, nachkomma: usize, einheit: &str) -> String {
    format!("{}{SCHMAL}{einheit}", fmt_zahl(wert, nachkomma))
}

/// Prozent: `0.125, 1` → „12,5 %“ (Anteil 0…1).
#[must_use]
pub fn fmt_prozent(anteil: f64, nachkomma: usize) -> String {
    fmt_einheit(anteil * 100.0, nachkomma, "%")
}

/// Winkel ohne Leerzeichen vor dem Gradzeichen: `45.0` → „45°“.
#[must_use]
pub fn fmt_winkel(grad: f64) -> String {
    let nachkomma = usize::from((grad.fract()).abs() > 1e-6);
    format!("{}°", fmt_zahl(grad, nachkomma))
}

/// Dauer einheitlich: unter 60 s „45 s“, unter 60 min „12 min“, sonst „1:23 h“.
#[must_use]
pub fn fmt_dauer(sekunden: u64) -> String {
    if sekunden < 60 {
        format!("{sekunden}{SCHMAL}s")
    } else if sekunden < 3600 {
        format!("{}{SCHMAL}min", (sekunden + 30) / 60)
    } else {
        let minuten = (sekunden + 30) / 60;
        format!("{}:{:02}{SCHMAL}h", minuten / 60, minuten % 60)
    }
}

/// Uhrzeit in Ortszeit aus Unix-Millisekunden: „23:41:05“.
#[must_use]
pub fn fmt_uhrzeit(unix_ms: u64) -> String {
    use chrono::{Local, TimeZone};
    let ms = i64::try_from(unix_ms).unwrap_or(i64::MAX);
    match Local.timestamp_millis_opt(ms).single() {
        Some(zeit) => zeit.format("%H:%M:%S").to_string(),
        None => "–".into(),
    }
}

/// Uhrzeit ohne Sekunden für Vorhersagen („Ende gegen 23:41“).
#[must_use]
pub fn fmt_uhrzeit_kurz(unix_ms: u64) -> String {
    let lang = fmt_uhrzeit(unix_ms);
    lang.get(..5).map_or(lang.clone(), str::to_owned)
}

/// Bereich mit Halbgeviertstrich: „3–12“.
#[must_use]
pub fn fmt_bereich(von: i64, bis: i64) -> String {
    format!("{}–{}", fmt_ganz(von), fmt_ganz(bis))
}

/// Anteil „1 180 von 1 400“ (Sollband-Texte, DS-13).
#[must_use]
pub fn fmt_von(ist: i64, soll: i64) -> String {
    format!("{} von {}", fmt_ganz(ist), fmt_ganz(soll))
}

/// Liest eine Zahl aus der Eingabe zurück: Komma oder Punkt, U+202F/Leerzeichen
/// als Tausendertrenner, „−“ als Minus; Einheit am Ende wird ignoriert.
#[must_use]
pub fn lies_zahl(text: &str) -> Option<f64> {
    let rein: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != SCHMAL)
        .map(|c| match c {
            ',' => '.',
            '−' => '-',
            c => c,
        })
        .collect();
    let ende = rein
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(rein.len());
    rein[..ende].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_09_ganz_mit_schmalem_leerzeichen() {
        assert_eq!(fmt_ganz(0), "0");
        assert_eq!(fmt_ganz(999), "999");
        assert_eq!(fmt_ganz(1400), "1\u{202F}400");
        assert_eq!(fmt_ganz(1_234_567), "1\u{202F}234\u{202F}567");
        assert_eq!(fmt_ganz(-2500), "−2\u{202F}500");
    }

    #[test]
    fn txt_09_dezimalkomma_und_einheit() {
        assert_eq!(fmt_zahl(12.5, 1), "12,5");
        assert_eq!(fmt_zahl(0.0, 2), "0,00");
        assert_eq!(fmt_zahl(1234.56, 1), "1\u{202F}234,6");
        assert_eq!(fmt_zahl(-0.25, 2), "−0,25");
        assert_eq!(fmt_zahl(f64::NAN, 1), "–");
        assert_eq!(fmt_einheit(12.5, 1, "mm"), "12,5\u{202F}mm");
        assert_eq!(fmt_prozent(0.125, 1), "12,5\u{202F}%");
        assert_eq!(fmt_winkel(45.0), "45°");
        assert_eq!(fmt_winkel(22.5), "22,5°");
    }

    #[test]
    fn txt_09_dauer_einheitlich() {
        assert_eq!(fmt_dauer(45), "45\u{202F}s");
        assert_eq!(fmt_dauer(60), "1\u{202F}min");
        assert_eq!(fmt_dauer(12 * 60 + 10), "12\u{202F}min");
        assert_eq!(fmt_dauer(83 * 60), "1:23\u{202F}h");
    }

    #[test]
    fn txt_09_uhrzeit_ist_ortszeit_im_format_hh_mm_ss() {
        let t = fmt_uhrzeit(1_793_140_177_283);
        assert_eq!(t.len(), 8, "{t}");
        assert_eq!(t.as_bytes()[2], b':');
        assert!(!t.contains("UTC"));
        assert_eq!(fmt_uhrzeit_kurz(1_793_140_177_283).len(), 5);
    }

    #[test]
    fn pl_16_bereich_und_von() {
        assert_eq!(fmt_bereich(3, 12), "3–12");
        assert_eq!(fmt_von(1180, 1400), "1\u{202F}180 von 1\u{202F}400");
    }

    #[test]
    fn txt_09_lies_zahl_nimmt_komma_und_punkt() {
        assert_eq!(lies_zahl("0,6"), Some(0.6));
        assert_eq!(lies_zahl("0.6"), Some(0.6));
        assert_eq!(lies_zahl("1\u{202F}400,5"), Some(1400.5));
        assert_eq!(lies_zahl("−2,5"), Some(-2.5));
        assert_eq!(lies_zahl("12,5\u{202F}mm"), Some(12.5));
        assert_eq!(lies_zahl(fmt_zahl(1234.25, 2).as_str()), Some(1234.25));
        assert_eq!(lies_zahl("abc"), None);
    }
}
