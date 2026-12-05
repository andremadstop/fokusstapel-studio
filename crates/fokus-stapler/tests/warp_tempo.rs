#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Messcode (CONTRIBUTING.md erlaubt unwrap in Tests).
//! Zeitmessung des Lanczos-Warps an einem Bild in Kameragröße (24 Mpx), ein Thread.
//! Nicht im normalen Testlauf; aufrufen mit
//! `cargo test --release -p fokus-stapler --test warp_tempo -- --ignored --nocapture`.
//! Mit `WARP_AUSGABE=<datei>` werden die f32-Pixel roh gespeichert, um zwei Stände
//! Pixel für Pixel zu vergleichen.
use fokus_stapler::{
    geometrie::{rahmen, warp, Aehnlichkeit},
    Bild,
};
use std::time::Instant;

#[test]
#[ignore = "Zeitmessung, nur auf Anfrage"]
fn warp_24_mpx_ein_thread() {
    let (w, h) = (6000_usize, 4000_usize);
    let rgb = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let v =
                0.5 + 0.2 * (x * 0.013).sin() * (y * 0.007).cos() + 0.1 * ((x + y) * 0.31).sin();
            [v, v * 0.9, v * 0.8]
        })
        .collect();
    let b = Bild {
        breite: w,
        hoehe: h,
        rgb,
    };
    // Typischer Fokusstapel: leichte Vergrößerung, kleine Drehung, Subpixel-Versatz.
    let t = Aehnlichkeit {
        a: 1.0021,
        b: 0.0004,
        tx: 2.37,
        ty: -1.61,
    };
    let r = rahmen([w, h], &[Aehnlichkeit::default(), t]).unwrap();
    let start = Instant::now();
    let out = warp(&b, t, r).unwrap();
    let dauer = start.elapsed();
    println!(
        "warp {}x{} → {}x{}: {:.2} s",
        w,
        h,
        out.breite,
        out.hoehe,
        dauer.as_secs_f64()
    );
    if let Ok(pfad) = std::env::var("WARP_AUSGABE") {
        let bytes: Vec<u8> = out
            .rgb
            .iter()
            .flat_map(|p| p.iter().flat_map(|v| v.to_le_bytes()))
            .collect();
        std::fs::write(pfad, bytes).unwrap();
    }
}
