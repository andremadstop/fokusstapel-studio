//! Nach dem Sichern einer Retusche zeigt `vorschau.png` die Retusche, nach dem Verwerfen
//! wieder das Grundbild; die lange Kante bleibt bei 1024 Pixeln.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]

use std::{fs, path::PathBuf, sync::Arc};
use studio_kern::{
    render::{VORSCHAU, VORSCHAU_KANTE},
    retusche::{self, Bild16, Quelle, Retusche, Strich},
    sitzung::{Einstellungen, Ergebnis},
};

struct Temp(PathBuf);
impl Temp {
    fn neu(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kern-retusche-vorschau-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ergebnis(t: &Temp, grund: &Bild16) -> Ergebnis {
    let ordner = t.0.join("ergebnisse/001");
    fs::create_dir_all(&ordner).unwrap();
    let bild = ordner.join("stapel.tiff");
    grund.speichern_tiff(&bild).unwrap();
    Ergebnis {
        nummer: 1,
        einstellungen: Einstellungen::default(),
        quellen: Vec::new(),
        ordner: ordner.clone(),
        bild,
        vorschau: ordner.join(VORSCHAU),
        tiefenkarte: None,
        dauer_s: 1.0,
        erstellt: 0,
        favorit: false,
        retuschiert: false,
        hinweise: Vec::new(),
    }
}

fn pixel(e: &Ergebnis, x: u32, y: u32) -> [u8; 3] {
    image::open(&e.vorschau)
        .unwrap()
        .into_rgb8()
        .get_pixel(x, y)
        .0
}

#[test]
fn vorschau_folgt_retusche_und_verwerfen() {
    let temp = Temp::neu("folgt");
    // Grundbild dunkel, Quelle hell; ein harter Tupfer links oben.
    let grund = Bild16::neu(64, 48, [1000, 1000, 1000]);
    let mut e = ergebnis(&temp, &grund);
    let mut r = Retusche::oeffnen(&e).unwrap();
    let q = Quelle::Ergebnis { nummer: 2 };
    r.quelle_einlegen(q, Arc::new(Bild16::neu(64, 48, [65535, 0, 0])))
        .unwrap();
    r.strich(&Strich {
        quelle: q,
        groesse: 10.0,
        haerte: 1.0,
        punkte: vec![[10.0, 10.0]],
    })
    .unwrap();
    assert!(!e.vorschau.exists(), "Ausgangslage: noch keine Vorschau");
    r.speichern(&mut e).unwrap();
    assert!(e.retuschiert);
    assert_eq!(pixel(&e, 10, 10), [255, 0, 0], "Retusche in der Vorschau");
    assert_eq!(pixel(&e, 50, 40), [4, 4, 4], "außerhalb das Grundbild");

    retusche::verwerfen(&mut e).unwrap();
    assert!(!e.retuschiert);
    assert_eq!(
        pixel(&e, 10, 10),
        [4, 4, 4],
        "nach Verwerfen wieder das Grundbild"
    );
}

#[test]
fn vorschau_der_retusche_hat_lange_kante_1024() {
    let temp = Temp::neu("kante");
    let grund = Bild16::neu(2000, 1000, [30000, 30000, 30000]);
    let mut e = ergebnis(&temp, &grund);
    let mut r = Retusche::oeffnen(&e).unwrap();
    let q = Quelle::Ergebnis { nummer: 2 };
    r.quelle_einlegen(q, Arc::new(Bild16::neu(2000, 1000, [0, 65535, 0])))
        .unwrap();
    r.strich(&Strich {
        quelle: q,
        groesse: 400.0,
        haerte: 1.0,
        punkte: vec![[1000.0, 500.0]],
    })
    .unwrap();
    r.speichern(&mut e).unwrap();
    let vorschau = image::open(&e.vorschau).unwrap().into_rgb8();
    assert_eq!(vorschau.dimensions(), (VORSCHAU_KANTE, VORSCHAU_KANTE / 2));
    assert_eq!(vorschau.get_pixel(512, 256).0, [0, 255, 0]);
}
