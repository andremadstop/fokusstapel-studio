//! Start: ohne Argument Fenster, mit Ordner Fenster mit Ordner, `stapeln` (Alias `stack`)
//! rechnet ohne Fenster (siehe [`studio_app::stapel::HILFE`]). Kurzhilfe, Fehler und
//! Zeilen der Kommandozeile in der Sprache aus `LC_ALL`/`LC_MESSAGES`/`LANG`.
use std::process::ExitCode;
use studio_app::{
    stapel::{self, Befehl},
    texte::T,
};

fn main() -> ExitCode {
    // Startzeit des Zeitprotokolls (nur mit FOKUSSTAPEL_PROTOKOLL).
    let _ = studio_app::protokoll::an();
    let argumente: Vec<_> = std::env::args_os().skip(1).collect();
    let sprache = fokus_texte::sprache_aus_umgebung();
    let ordner = match stapel::befehl_lesen_in(&argumente, sprache) {
        Err(e) => {
            eprintln!("fokusstapel-studio: {e}\n\n{}", stapel::hilfe(sprache));
            return ExitCode::from(2);
        }
        Ok(Befehl::Hilfe) => {
            println!("{}", stapel::hilfe(sprache));
            return ExitCode::SUCCESS;
        }
        Ok(Befehl::Version) => {
            println!("fokusstapel-studio {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Befehl::Stapeln(auftrag)) => {
            return ExitCode::from(stapel::stapeln_in(
                &auftrag,
                &mut std::io::stderr(),
                sprache,
            ));
        }
        Ok(Befehl::Fenster(ordner)) => ordner,
    };
    let optionen = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("fokusstapel-studio")
            .with_app_id("io.github.andremadstop.FokusstapelStudio")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 640.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    match eframe::run_native(
        "fokusstapel-studio",
        optionen,
        Box::new(move |cc| Ok(Box::new(studio_app::app::App::neu(cc, ordner)))),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", T::FensterNichtGestartet.f(sprache, &[("fehler", &e)]));
            ExitCode::FAILURE
        }
    }
}
