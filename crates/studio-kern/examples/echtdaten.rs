//! Rechnet eine Reihe über den Kern wie die Oberfläche und misst das Ergebnis.
//!
//! `cargo run --release -p studio-kern --example echtdaten -- ORDNER [gewichtet|tiefenkarte|pyramide …]`
//!
//! Achtung: Der Kern legt `.fokusstapel-studio/` im Quellordner an. Für fremde Reihen
//! vorher eine Kopie anlegen und diese angeben.
//!
//! Ausgabe je Methode: Laufzeit, Maße des Ergebnisses, ob eine Tiefenkarte vorliegt, und
//! die Helligkeit: mittlere lineare Helligkeit der Ergebnisvorschau gegenüber der
//! Miniatur des mittleren Quellbilds (bei RAW die eingebettete Kameravorschau), als EV.
use std::{path::Path, process::ExitCode, time::Instant};
use studio_kern::{render::Lauf, sitzung::Sitzung, vorschau, KernFehler, Methode};

fn main() -> ExitCode {
    let mut argumente = std::env::args_os().skip(1);
    let Some(ordner) = argumente.next() else {
        eprintln!("echtdaten ORDNER [gewichtet|tiefenkarte|pyramide …]");
        return ExitCode::from(2);
    };
    let methoden: Vec<Methode> = argumente
        .filter_map(|a| match a.to_str() {
            Some("gewichtet") => Some(Methode::Gewichtet),
            Some("tiefenkarte") => Some(Methode::Tiefenkarte),
            Some("pyramide") => Some(Methode::Pyramide),
            _ => None,
        })
        .collect();
    let methoden = if methoden.is_empty() {
        vec![Methode::Pyramide]
    } else {
        methoden
    };
    match rechnen(Path::new(&ordner), &methoden) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Fehler: {e}");
            ExitCode::FAILURE
        }
    }
}

fn rechnen(ordner: &Path, methoden: &[Methode]) -> Result<(), KernFehler> {
    let mut s = Sitzung::oeffnen(ordner)?;
    let aktive = s.aktive();
    println!(
        "Reihe: {} Bilder, Grundbelichtung {:+.1} EV",
        aktive.len(),
        studio_kern::render::grundbelichtung_ev(&aktive)
    );
    let mitte = &aktive[aktive.len() / 2];
    let quelle = mittel_linear(&vorschau::miniatur(mitte, 1024)?);
    println!("Quelle (mittleres Bild, Vorschau): mittlere lineare Helligkeit {quelle:.4}");
    for &m in methoden {
        s.einstellungen.regler.methode = m;
        let start = Instant::now();
        let mut lauf = Lauf::starten(&s)?;
        let e = loop {
            if let Some(e) = lauf.ergebnis() {
                break e?;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        let dauer = start.elapsed().as_secs_f64();
        let bild = image::open(&e.bild)
            .map_err(|f| KernFehler::Eingabe(format!("Ergebnis nicht lesbar: {f}")))?;
        let ergebnis = mittel_linear(&vorschau::miniatur(&e.vorschau, 1024)?);
        println!(
            "Methode {m:?}: {dauer:.1} s, {}×{} px, Tiefenkarte {}, Helligkeit {ergebnis:.4} ({:+.2} EV gegenüber Quelle), Hinweise {:?}, Ordner {}",
            bild.width(),
            bild.height(),
            if e.tiefenkarte.is_some() { "ja" } else { "nein" },
            (ergebnis / quelle).log2(),
            e.hinweise,
            e.ordner.display()
        );
        s.ergebnisse.push(e);
    }
    s.speichern()
}

/// Mittlere lineare Helligkeit (Rec. 709) einer 8-Bit-sRGB-Miniatur.
fn mittel_linear(m: &vorschau::Miniatur) -> f64 {
    let linear = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut summe = 0.0;
    let mut n = 0.0;
    for p in m.rgba.as_chunks::<4>().0 {
        summe += 0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]);
        n += 1.0;
    }
    if n > 0.0 {
        summe / n
    } else {
        0.0
    }
}
