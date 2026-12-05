//! Vorbereiten einer Quelle außerhalb des Zeichenthreads: [`retusche::momentaufnahme`]
//! liest und schreibt, [`Retusche::quelle_bereitlegen`] legt nur in den Speicher. Zusammen
//! verhalten sie sich wie [`Retusche::quelle_einlegen`]: Die Momentaufnahme eines anderen
//! Ergebnisses bleibt gültig, solange Striche auf sie verweisen.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used)]
// Kurze Namen wie in den übrigen Retusche-Tests (t, e, r, q, b, m, n, a).
#![allow(clippy::many_single_char_names)]
// Testmuster aus einem Zähler, auf 16 Bit begrenzt.
#![allow(clippy::cast_possible_truncation)]

use std::{fs, path::PathBuf, sync::Arc};
use studio_kern::{
    retusche::{self, Bild16, Quelle, Retusche, Strich, QUELLEN},
    sitzung::{Einstellungen, Ergebnis},
};

struct Temp(PathBuf);
impl Temp {
    fn neu(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "retusche-vorbereiten-{name}-{}",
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

fn ergebnis(t: &Temp, nummer: u32, bild: &Bild16) -> Ergebnis {
    let ordner = t.0.join(format!("ergebnisse/{nummer:03}"));
    fs::create_dir_all(&ordner).unwrap();
    let pfad = ordner.join("stapel.tiff");
    bild.speichern_tiff(&pfad).unwrap();
    Ergebnis {
        nummer,
        einstellungen: Einstellungen::default(),
        quellen: Vec::new(),
        ordner: ordner.clone(),
        bild: pfad,
        vorschau: ordner.join("vorschau.png"),
        tiefenkarte: None,
        dauer_s: 1.0,
        erstellt: 0,
        favorit: false,
        retuschiert: false,
        hinweise: Vec::new(),
    }
}

fn tupfer(q: Quelle, x: f32) -> Strich {
    Strich {
        quelle: q,
        groesse: 6.0,
        haerte: 1.0,
        punkte: vec![[x, 10.0]],
    }
}

#[test]
fn momentaufnahme_im_hintergrund_wie_quelle_einlegen() {
    let t = Temp::neu("aufnahme");
    let aktiv = ergebnis(&t, 1, &Bild16::neu(40, 30, [0; 3]));
    let anderes = ergebnis(&t, 4, &Bild16::neu(40, 30, [100; 3]));
    let mut r = Retusche::oeffnen(&aktiv).unwrap();
    let q = Quelle::Ergebnis { nummer: 4 };
    assert!(!r.quelle_benutzt(q));

    // Erster Gebrauch: Aufnahme wird abgelegt.
    let b = retusche::momentaufnahme(r.ordner(), &anderes, r.quelle_benutzt(q)).unwrap();
    let datei = aktiv.ordner.join(QUELLEN).join(q.dateiname());
    assert!(datei.is_file(), "Momentaufnahme abgelegt");
    r.quelle_bereitlegen(q, Arc::new(b)).unwrap();
    assert!(r.hat_quelle(q));
    r.strich(&tupfer(q, 10.0)).unwrap();
    assert!(r.quelle_benutzt(q));

    // Das andere Ergebnis ändert sich: Solange Striche verweisen, gilt die alte Aufnahme.
    Bild16::neu(40, 30, [200; 3])
        .speichern_tiff(&anderes.bild)
        .unwrap();
    let b = retusche::momentaufnahme(r.ordner(), &anderes, r.quelle_benutzt(q)).unwrap();
    assert_eq!(b.pixel(0, 0), [100; 3], "alte Aufnahme");
    r.quelle_bereitlegen(q, Arc::new(b)).unwrap();
    r.strich(&tupfer(q, 30.0)).unwrap();
    assert_eq!(r.bild().pixel(30, 10), [100; 3]);

    // Ohne verweisende Striche (neue Retusche) gilt das aktuelle Bild.
    let neu = Retusche::neu(&aktiv.ordner, Bild16::neu(40, 30, [0; 3]));
    let b = retusche::momentaufnahme(neu.ordner(), &anderes, neu.quelle_benutzt(q)).unwrap();
    assert_eq!(b.pixel(0, 0), [200; 3], "neue Aufnahme");
    assert_eq!(Bild16::laden(&datei).unwrap().pixel(0, 0), [200; 3]);
}

#[test]
fn bereitlegen_prueft_die_masse_und_schreibt_nichts() {
    let t = Temp::neu("masse");
    let aktiv = ergebnis(&t, 1, &Bild16::neu(40, 30, [0; 3]));
    let mut r = Retusche::oeffnen(&aktiv).unwrap();
    let q = Quelle::Ergebnis { nummer: 2 };
    let fehler = r
        .quelle_bereitlegen(q, Arc::new(Bild16::neu(41, 30, [1; 3])))
        .unwrap_err();
    assert!(fehler.to_string().contains("gesperrt"), "{fehler}");
    assert!(!r.hat_quelle(q));
    r.quelle_bereitlegen(q, Arc::new(Bild16::neu(40, 30, [1; 3])))
        .unwrap();
    assert!(r.hat_quelle(q));
    assert!(
        !aktiv.ordner.join(QUELLEN).exists(),
        "bereitlegen schreibt keine Datei"
    );
}

/// Der geteilte Speicherstand (Zweitpuffer, nur veränderte Kacheln abgeglichen) schreibt
/// dieselben Dateien wie der ganz kopierte, auch nach Rückgängig und solange ein früherer
/// Stand den Puffer noch hält.
#[test]
fn geteilter_speicherstand_gleicht_dem_kopierten() {
    let t = Temp::neu("geteilt");
    let e = ergebnis(&t, 1, &Bild16::neu(150, 100, [1000, 2000, 3000]));
    let mut r = Retusche::oeffnen(&e).unwrap();
    let q = Quelle::Ergebnis { nummer: 9 };
    let mut quelle = Bild16::neu(150, 100, [0; 3]);
    for (i, v) in quelle.rgb.iter_mut().enumerate() {
        *v = (i * 37 % 65536) as u16;
    }
    r.quelle_bereitlegen(q, Arc::new(quelle)).unwrap();
    let vergleichen = |r: &mut Retusche, wie: &str| {
        let geteilt = r.speicherstand_geteilt();
        geteilt.schreiben().unwrap();
        let a = fs::read(e.ordner.join(studio_kern::export::RETUSCHE_ERGEBNIS)).unwrap();
        let m = fs::read(e.ordner.join(retusche::MASKE)).unwrap();
        r.speicherstand().schreiben().unwrap();
        let b = fs::read(e.ordner.join(studio_kern::export::RETUSCHE_ERGEBNIS)).unwrap();
        let n = fs::read(e.ordner.join(retusche::MASKE)).unwrap();
        assert!(a == b && m == n, "{wie}: geteilt ≠ kopiert");
        geteilt
    };
    r.strich(&Strich {
        quelle: q,
        groesse: 20.0,
        haerte: 0.3,
        punkte: vec![[10.0, 10.0], [140.0, 90.0]],
    })
    .unwrap();
    drop(vergleichen(&mut r, "erster Strich"));
    r.strich(&Strich {
        quelle: q,
        groesse: 30.0,
        haerte: 0.8,
        punkte: vec![[140.0, 10.0], [70.0, 50.0]],
    })
    .unwrap();
    // Früherer Stand bleibt am Leben: der nächste muss ganz kopieren und trotzdem stimmen.
    let gehalten = vergleichen(&mut r, "zweiter Strich");
    r.rueckgaengig().unwrap();
    drop(vergleichen(&mut r, "nach Rückgängig, Puffer geteilt"));
    drop(gehalten);
    r.wiederholen().unwrap();
    drop(vergleichen(&mut r, "nach Wiederholen"));
    r.rueckgaengig().unwrap();
    drop(vergleichen(&mut r, "nach erneutem Rückgängig"));
}
