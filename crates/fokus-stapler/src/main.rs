#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used)]

mod geometrie_cli;
mod stapeln_cli;

use fokus_stapler::{
    atomar::bereinigen, ausgabe::schreiben_mit_json, befund, entwickeln, Ausgabe, StaplerFehler,
    Tonwert,
};
use std::{collections::HashSet, ffi::OsString, fs, io, path::PathBuf, time::Instant};

fn main() -> std::process::ExitCode {
    match run(std::env::args_os().skip(1).collect()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::from(match &e {
                StaplerFehler::Abgebrochen => 4,
                StaplerFehler::Speicher(_) => 5,
                StaplerFehler::Datei(e) if matches!(e.raw_os_error(), Some(28 | 12)) => 5,
                _ => 3,
            })
        }
    }
}
fn run(args: Vec<OsString>) -> Result<(), StaplerFehler> {
    let Some(command) = args.first().and_then(|s| s.to_str()) else {
        return Err(hilfe());
    };
    if matches!(command, "--help" | "-h") {
        println!("{}", hilfe());
        return Ok(());
    }
    if command == "stapeln" {
        return stapeln_cli::run(&args);
    }
    if matches!(command, "profil-punktraster" | "ausrichten") {
        return geometrie_cli::run(&args);
    }
    if command == "befund" && args.len() == 2 {
        serde_json::to_writer_pretty(io::stdout().lock(), &befund(&PathBuf::from(&args[1]))?)?;
        println!();
        return Ok(());
    }
    if command != "entwickeln" {
        return Err(hilfe());
    }
    let mut sources = Vec::new();
    let mut folder = None;
    let mut options = Ausgabe::default();
    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        match arg.to_str() {
            Some("--aus" | "--tonwert" | "--belichtung") => {
                index += 1;
                let value = args.get(index).ok_or_else(hilfe)?;
                match arg.to_str() {
                    Some("--aus") => folder = Some(PathBuf::from(value)),
                    Some("--tonwert") => {
                        options.tonwert = match value.to_str() {
                            Some("srgb16") => Tonwert::Srgb16,
                            Some("linear16") => Tonwert::Linear16,
                            _ => return Err(hilfe()),
                        }
                    }
                    _ => {
                        options.belichtung_ev = value
                            .to_str()
                            .and_then(|s| s.parse().ok())
                            .ok_or_else(hilfe)?
                    }
                }
            }
            Some(s) if s.starts_with('-') => return Err(hilfe()),
            _ => sources.push(PathBuf::from(arg)),
        }
        index += 1;
    }
    options.pruefen()?;
    let folder = folder.ok_or_else(hilfe)?;
    if sources.is_empty() {
        return Err(hilfe());
    }
    // Vor der Entwicklung Kollisionen prüfen und bekannte Abbruchreste entfernen.
    let mut names = HashSet::new();
    let mut jobs = Vec::new();
    for source in sources {
        if !source.is_file() {
            return Err(StaplerFehler::Eingabe(format!(
                "Quelldatei fehlt: {}",
                source.display()
            )));
        }
        let stem = source.file_stem().ok_or_else(hilfe)?;
        let mut name = stem.to_os_string();
        name.push(".tiff");
        let target = folder.join(name);
        let sidecar = target.with_extension("json");
        if !names.insert(target.clone()) {
            return Err(StaplerFehler::Eingabe(format!(
                "Doppelter Ausgabename: {}",
                target.display()
            )));
        }
        bereinigen(&target)?;
        bereinigen(&sidecar)?;
        if target.symlink_metadata().is_ok() || sidecar.symlink_metadata().is_ok() {
            return Err(StaplerFehler::Eingabe(format!(
                "Ausgabename bereits belegt: {}",
                target.display()
            )));
        }
        jobs.push((source, target));
    }
    ausfuehren(folder, jobs, options)
}

fn ausfuehren(
    folder: PathBuf,
    jobs: Vec<(PathBuf, PathBuf)>,
    options: Ausgabe,
) -> Result<(), StaplerFehler> {
    fs::create_dir_all(&folder)?;
    for (source, target) in jobs {
        let start = Instant::now();
        eprintln!("Entwickeln: {}", source.display());
        let (image, report) = entwickeln(&source)?;
        schreiben_mit_json(&target, &image, &report.exif, &options, || {
            serde_json::json!({"version": env!("CARGO_PKG_VERSION"),
            "ausgabe": options, "breite": image.breite, "hoehe": image.hoehe,
            "laufzeit_sekunden": start.elapsed().as_secs_f64(), "befund": report})
        })?;
        let elapsed = start.elapsed().as_secs_f64();
        println!(
            "{}",
            serde_json::json!({"bild": target.to_string_lossy(), "laufzeit_sekunden": elapsed})
        );
    }
    Ok(())
}
fn hilfe() -> StaplerFehler {
    StaplerFehler::Eingabe("fokus-stapler entwickeln <cr3…> --aus <ordner> [--tonwert srgb16|linear16] [--belichtung <EV>]\nfokus-stapler befund <cr3>\nfokus-stapler profil-punktraster <Reihe> --aus profil.json --start N --inkrement I\nfokus-stapler ausrichten <Reihe> --aus befund.json [--profil profil.json --start N --inkrement I]\nfokus-stapler stapeln <Reihe> --ziel <Ordner> --verfahren pyramide|gewichtet|tiefenkarte|tiefe|kombination|pyramide,tiefe|pyramide,kombination|tiefe,kombination|pyramide,tiefe,kombination [--radius N --glaettung N] [--ohne-ausrichten] [--eingabe-rec709] [--tonwert wie-eingabe|srgb16|linear16 --belichtung EV --speicher-mb N]\nPyramide, gewichtet (Mischung nach lokalem Kontrast) und tiefenkarte liefern ihr eigenes Bild. tiefe und kombination sind experimentelle Diagnosen: das reguläre Bild kommt aus der Pyramide, die zusätzlichen Bilder dienen nur dem Vergleich.\nStandard: srgb16, +2 EV; mit --eingabe-rec709: wie-eingabe, 0 EV, ohne Knie. Keine automatische Aufhellung.".into())
}
