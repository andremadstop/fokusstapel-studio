#![allow(clippy::unwrap_used, clippy::expect_used)] // Grund: Test-/Beispielcode, Hilfsfunktionen außerhalb von #[test] (CONTRIBUTING.md erlaubt unwrap in Tests).
mod gemeinsam;
use gemeinsam::{delta_e, lab};

#[test]
fn ciede2000_hat_unabhaengige_referenz_und_negativkontrolle() {
    // Sharma/Wu/Dalal, veröffentlichte Zusatzdaten, Paar 1 (2005).
    assert!((delta_e([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485]) - 2.0425).abs() < 0.0001);
    assert!(delta_e(lab([0.2, 0.3, 0.4]), lab([0.8, 0.1, 0.2])) > 20.0);
    assert!(delta_e(lab([0.2, 0.3, 0.4]), lab([0.2, 0.3, 0.4])) < 1e-10);
}
