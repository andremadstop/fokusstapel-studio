//! Laufzeit der drei Methoden über `methoden_parameter::optionen` und `stapeln`.
//!
//! `cargo run --release -p fokus-stapler --example methoden_laufzeit -- [BREITE HOEHE N]`
//! Standard: 8 Bilder zu 1500×1000, synthetische Fokusreihe, Ausrichten an,
//! Werkseinstellung Radius 8, Glättung 4. Arbeitsdateien unter `$TMPDIR`.
#[path = "../tests/fokusreihe/mod.rs"]
mod fokusreihe;

use fokus_stapler::{
    methoden_parameter::{self, Methode, MethodenParameter},
    stapeln, Ausgabe, Optionen, Tonwert,
};
use std::{sync::atomic::AtomicBool, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse())
        .collect::<Result<_, _>>()?;
    let (breite, hoehe, n) = match args[..] {
        [b, h, n] => (b, h, n),
        _ => (1500, 1000, 8),
    };
    let ordner = std::env::temp_dir().join(format!("methoden-laufzeit-{}", std::process::id()));
    std::fs::create_dir(&ordner)?;
    let szene = fokusreihe::Szene::neu(breite, hoehe, n);
    let start = Instant::now();
    let reihe = szene.schreiben(&ordner, 1);
    println!(
        "Reihe {n}×({breite}×{hoehe}) erzeugt in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    let basis = Optionen {
        eingabe_linear: true,
        ausgabe: Ausgabe {
            tonwert: Tonwert::Linear16,
            belichtung_ev: 0.0,
        },
        ..Optionen::default()
    };
    println!(
        "Threads {}, Speicher {} MiB",
        basis.threads, basis.speicher_mb
    );
    for methode in [Methode::Gewichtet, Methode::Tiefenkarte, Methode::Pyramide] {
        let o = methoden_parameter::optionen(
            &basis,
            &MethodenParameter {
                methode,
                ..MethodenParameter::default()
            },
        )?;
        let ziel = ordner.join(format!("{methode:?}"));
        let start = Instant::now();
        let e = stapeln(&reihe, &o, &mut AtomicBool::new(false), &ziel)?;
        println!(
            "Methode {methode:?}: {:.2} s gesamt (Ergebnis {}×{})",
            start.elapsed().as_secs_f64(),
            e.rahmen.breite,
            e.rahmen.hoehe
        );
    }
    std::fs::remove_dir_all(&ordner)?;
    Ok(())
}
