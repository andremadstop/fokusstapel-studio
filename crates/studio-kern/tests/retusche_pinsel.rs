//! Retusche im Kern: harter und weicher Pinsel, bitgenaues Rückgängig/Wiederholen,
//! Speichern/Laden-Rundreise samt Export, Prüfsumme gegen halb geschriebene Stände,
//! gescheitertes Speichern, gesperrte Quelle. Den Speicher über 50 Schritte misst
//! `retusche_speicher.rs`.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Kurze Namen wie in den Formeln (x, y, a, b, …); Schleifen über Stände laufen bewusst
// über den Index, weil zwei Folgen (Stand k, Schritt k) zugleich gebraucht werden.
#![allow(
    clippy::many_single_char_names,
    clippy::range_plus_one,
    clippy::needless_range_loop
)]
// Synthetische Bilder mit kleinen, bekannten Ganzzahlen.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use studio_kern::{
    export::{self, RETUSCHE_ERGEBNIS},
    retusche::{self, Bild16, Pinsel, Quelle, Retusche, Strich, MASKE, STRICHE},
    sitzung::{Einstellungen, Ergebnis, Format},
};

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = std::env::temp_dir().join(format!(
            "retusche-pinsel-{}-{}",
            std::process::id(),
            NAECHSTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Muster mit vielen verschiedenen Werten je Kanal.
fn muster(b: usize, h: usize, saat: u32) -> Bild16 {
    let mut rgb = Vec::with_capacity(b * h * 3);
    for y in 0..h {
        for x in 0..b {
            for c in 0..3u32 {
                let v = (x as u32)
                    .wrapping_mul(2_654_435_761)
                    .wrapping_add((y as u32).wrapping_mul(40_503))
                    .wrapping_add(c.wrapping_mul(97))
                    .wrapping_add(saat.wrapping_mul(7919));
                rgb.push((v >> 16) as u16);
            }
        }
    }
    Bild16 {
        breite: b,
        hoehe: h,
        rgb,
    }
}

/// Unabhängig gerechneter Abstand (f64) der Pixelmitte zum Linienzug.
fn abstand_zum_zug(x: usize, y: usize, punkte: &[[f32; 2]]) -> f64 {
    let p = [x as f64 + 0.5, y as f64 + 0.5];
    let mut d = f64::MAX;
    let paare: Vec<_> = if punkte.len() == 1 {
        vec![(punkte[0], punkte[0])]
    } else {
        punkte.windows(2).map(|w| (w[0], w[1])).collect()
    };
    for (a, b) in paare {
        let (a, b) = (a.map(f64::from), b.map(f64::from));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        d = d.min(((p[0] - a[0] - t * dx).powi(2) + (p[1] - a[1] - t * dy).powi(2)).sqrt());
    }
    d
}

const Q1: Quelle = Quelle::Ergebnis { nummer: 7 };
const Q2: Quelle = Quelle::Ergebnis { nummer: 8 };

fn mit_quellen(t: &Temp, grund: Bild16) -> Retusche {
    let (b, h) = (grund.breite, grund.hoehe);
    let mut r = Retusche::neu(&t.0, grund);
    r.quelle_einlegen(Q1, Arc::new(muster(b, h, 1))).unwrap();
    r.quelle_einlegen(Q2, Arc::new(muster(b, h, 2))).unwrap();
    r
}

#[test]
fn harter_pinsel_kopiert_genau_die_pixel_im_kreis() {
    let t = Temp::neu();
    let grund = Bild16::neu(120, 90, [1000, 2000, 3000]);
    let quelle = muster(120, 90, 1);
    let mut r = mit_quellen(&t, grund.clone());
    let punkte = vec![[30.3, 40.7], [70.1, 52.2], [75.0, 20.4]];
    let strich = Strich {
        quelle: Q1,
        groesse: 21.0,
        haerte: 1.0,
        punkte: punkte.clone(),
    };
    r.strich(&strich).unwrap();
    let (mut drin, mut draussen) = (0, 0);
    for y in 0..90 {
        for x in 0..120 {
            let d = abstand_zum_zug(x, y, &punkte);
            if (d - 10.5).abs() < 1e-3 {
                continue; // Rundung genau auf der Kante: beide Seiten zulässig.
            }
            let ist = r.bild().pixel(x, y);
            if d < 10.5 {
                assert_eq!(ist, quelle.pixel(x, y), "({x}, {y}) im Pinsel");
                assert_eq!(r.maske()[y * 120 + x], u16::MAX);
                drin += 1;
            } else {
                assert_eq!(ist, grund.pixel(x, y), "({x}, {y}) außerhalb");
                assert_eq!(r.maske()[y * 120 + x], 0);
                draussen += 1;
            }
        }
    }
    assert!(drin > 1000 && draussen > 1000, "{drin} / {draussen}");
}

#[test]
fn weicher_pinsel_mischt_zum_rand_hin() {
    let t = Temp::neu();
    let grund = Bild16::neu(101, 101, [1000, 1000, 1000]);
    let mut r = Retusche::neu(&t.0, grund);
    let q = Quelle::Ergebnis { nummer: 2 };
    r.quelle_einlegen(q, Arc::new(Bild16::neu(101, 101, [60000, 60000, 60000])))
        .unwrap();
    r.strich(&Strich {
        quelle: q,
        groesse: 60.0,
        haerte: 0.3,
        punkte: vec![[50.5, 50.5]],
    })
    .unwrap();
    // Mitte und innerer Kern (Abstand ≤ 9) voll aus der Quelle.
    assert_eq!(r.bild().pixel(50, 50), [60000; 3]);
    assert_eq!(r.bild().pixel(58, 50), [60000; 3]);
    // Entlang der Zeile nach außen: streng fallend im Übergang, außerhalb Grundbild.
    let mut vorher = 60000;
    let mut zwischen = 0;
    for x in 60..81 {
        let v = r.bild().pixel(x, 50)[0];
        assert!(v <= vorher, "x = {x}: {v} > {vorher}");
        if v > 1000 && v < 60000 {
            zwischen += 1;
        }
        vorher = v;
    }
    assert!(zwischen >= 15, "nur {zwischen} Zwischenwerte");
    assert_eq!(r.bild().pixel(81, 50), [1000; 3]);
    assert_eq!(r.bild().pixel(50, 81), [1000; 3]);
}

/// Pseudozufällige, überlappende Striche aus zwei Quellen mit wechselnder Härte.
fn striche(n: usize, b: f32, h: f32) -> Vec<Strich> {
    let mut z: u32 = 12345;
    let mut zufall = move || {
        z = z.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (z >> 8) as f32 / (1u32 << 24) as f32
    };
    (0..n)
        .map(|i| {
            let start = [zufall() * b, zufall() * h];
            let punkte = (0..1 + i % 6)
                .scan(start, |p, _| {
                    *p = [
                        p[0] + (zufall() - 0.5) * 30.0,
                        p[1] + (zufall() - 0.5) * 30.0,
                    ];
                    Some(*p)
                })
                .collect();
            Strich {
                quelle: if i % 3 == 0 { Q2 } else { Q1 },
                groesse: 4.0 + zufall() * 40.0,
                haerte: [1.0, 0.0, 0.5, 0.8][i % 4],
                punkte,
            }
        })
        .collect()
}

#[test]
fn rueckgaengig_und_wiederholen_sind_bitgenau() {
    let t = Temp::neu();
    let grund = muster(160, 120, 9);
    let mut r = mit_quellen(&t, grund.clone());
    let mut staende = vec![(r.bild().clone(), r.maske().to_vec())];
    for s in striche(30, 160.0, 120.0) {
        // Live wie mit der Maus: Beginnen, Weiter, Beenden.
        r.strich_beginnen(
            s.quelle,
            Pinsel {
                groesse: s.groesse,
                haerte: s.haerte,
            },
            s.punkte[0],
        )
        .unwrap();
        for p in &s.punkte[1..] {
            r.strich_weiter(*p);
        }
        r.strich_beenden();
        staende.push((r.bild().clone(), r.maske().to_vec()));
    }
    assert_ne!(staende[0].0, staende[30].0, "Striche müssen etwas ändern");
    for k in (0..30).rev() {
        assert!(r.rueckgaengig().unwrap().is_some());
        assert!(
            r.bild() == &staende[k].0,
            "Bild nach Rückgängig auf Stand {k}"
        );
        assert!(r.maske() == staende[k].1.as_slice(), "Maske Stand {k}");
    }
    assert!(!r.kann_rueckgaengig());
    assert_eq!(r.bild(), &grund);
    for k in 1..=30 {
        assert!(r.wiederholen().unwrap().is_some());
        assert!(
            r.bild() == &staende[k].0,
            "Bild nach Wiederholen auf Stand {k}"
        );
    }
    assert!(!r.kann_wiederholen());
    // Ein neuer Strich leert den Wiederholen-Stapel.
    r.rueckgaengig().unwrap();
    assert!(r.kann_wiederholen());
    r.strich(&striche(1, 160.0, 120.0)[0]).unwrap();
    assert!(!r.kann_wiederholen());
}

/// Zählt nur die Strichdaten selbst (`rueckgaengig_bytes`); ob wirklich keine Bildkopien
/// entstehen, misst `retusche_speicher.rs` am Prozessspeicher.
/// Große Pinsel malen auf mehreren Threads und nur in erreichbaren Kacheln. Live gemalt
/// muss trotzdem bitgleich zum Nachrechnen beim Rückgängig sein, auch an Kachel- und
/// Bildrändern.
#[test]
fn grosse_pinsel_parallel_bitgleich_zum_nachrechnen() {
    let t = Temp::neu();
    let grund = muster(700, 500, 4);
    let mut r = mit_quellen(&t, grund.clone());
    let mut staende = vec![(r.bild().clone(), r.maske().to_vec())];
    let zuege: [(f32, f32, &[[f32; 2]]); 4] = [
        (
            300.0,
            1.0,
            &[[350.0, 250.0], [380.0, 262.0], [420.0, 280.0]],
        ),
        (420.0, 0.3, &[[10.0, 10.0], [90.0, 130.0], [200.0, 140.0]]),
        (260.0, 0.0, &[[690.0, 490.0], [600.0, 400.0]]),
        (500.0, 0.8, &[[64.0, 450.0], [64.5, 450.25], [300.0, 64.0]]),
    ];
    for (i, (groesse, haerte, punkte)) in zuege.into_iter().enumerate() {
        r.strich_beginnen(
            if i % 2 == 0 { Q1 } else { Q2 },
            Pinsel { groesse, haerte },
            punkte[0],
        )
        .unwrap();
        for p in &punkte[1..] {
            r.strich_weiter(*p);
        }
        r.strich_beenden();
        staende.push((r.bild().clone(), r.maske().to_vec()));
    }
    for k in (0..zuege.len()).rev() {
        assert!(r.rueckgaengig().unwrap().is_some());
        assert!(
            r.bild() == &staende[k].0,
            "Bild nach Rückgängig auf Stand {k}"
        );
        assert!(r.maske() == staende[k].1.as_slice(), "Maske Stand {k}");
    }
    assert_eq!(r.bild(), &grund);
}

#[test]
fn fuenfzig_schritte_rueckgaengig_bis_zum_grundbild() {
    let t = Temp::neu();
    let grund = muster(1024, 1024, 3);
    let vollbild = grund.bytes();
    let mut r = mit_quellen(&t, grund.clone());
    for s in striche(50, 1024.0, 1024.0) {
        r.strich(&s).unwrap();
    }
    assert_eq!(r.striche().len(), 50);
    let bytes = r.rueckgaengig_bytes();
    println!("Strichdaten nach 50 Strichen: {bytes} Byte, ein Vollbild {vollbild} Byte");
    assert!(bytes < vollbild / 100, "{bytes} Byte");
    for _ in 0..50 {
        r.rueckgaengig().unwrap();
    }
    assert_eq!(r.bild(), &grund);
    assert!(r.maske().iter().all(|m| *m == 0));
    assert!(r.rueckgaengig_bytes() < vollbild / 100);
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

fn datei_inhalt(p: &Path) -> Vec<u8> {
    fs::read(p).unwrap()
}

#[test]
fn speichern_laden_export_und_verwerfen() {
    let t = Temp::neu();
    let grund = muster(90, 70, 4);
    let mut e = ergebnis(&t, 1, &grund);
    let anderes = ergebnis(&t, 2, &muster(90, 70, 5));
    let grund_datei = datei_inhalt(&e.bild);

    let mut r = Retusche::oeffnen(&e).unwrap();
    assert_eq!(r.bild(), &grund);
    let q = Quelle::Ergebnis { nummer: 2 };
    r.quelle_einlegen(q, Arc::new(retusche::ergebnis_bild(&anderes).unwrap()))
        .unwrap();
    for s in striche(6, 90.0, 70.0) {
        r.strich(&Strich { quelle: q, ..s }).unwrap();
    }
    assert!(r.geaendert());
    r.speichern(&mut e).unwrap();
    assert!(e.retuschiert && !r.geaendert());
    for name in [RETUSCHE_ERGEBNIS, MASKE, STRICHE] {
        assert!(e.ordner.join(name).is_file(), "{name}");
    }
    assert_eq!(datei_inhalt(&e.bild), grund_datei, "Grundbild unverändert");

    // Laden: derselbe Stand, Rückgängig geht ohne Quelle im Speicher (Momentaufnahme).
    let mut geladen = Retusche::oeffnen(&e).unwrap();
    assert_eq!(geladen.bild(), r.bild());
    assert_eq!(geladen.maske(), r.maske());
    assert_eq!(geladen.striche(), r.striche());
    assert!(!geladen.hat_quelle(q));
    // Fehlt die Maske, werden die Striche nachgerechnet: gleiches Ergebnis.
    fs::remove_file(e.ordner.join(MASKE)).unwrap();
    let nachgerechnet = Retusche::oeffnen(&e).unwrap();
    assert_eq!(nachgerechnet.bild(), r.bild());
    assert_eq!(nachgerechnet.maske(), r.maske());
    // Liegt eine Maske da, ist aber nicht lesbar (geschrieben wird atomar, also nur bei
    // Schaden von außen), meldet das Öffnen die Datei, statt still neu zu rechnen.
    fs::write(e.ordner.join(MASKE), b"keine png-datei").unwrap();
    let fehler = Retusche::oeffnen(&e).map(|_| ()).unwrap_err().to_string();
    assert!(fehler.contains("maske.png"), "{fehler}");
    assert!(fehler.contains("neu gerechnet"), "{fehler}");
    fs::remove_file(e.ordner.join(MASKE)).unwrap();

    // Export nimmt die Retuscheebene.
    let ziel = t.0.join("export");
    fs::create_dir_all(&ziel).unwrap();
    let aus = export::speichern(&e, Format::Tiff16, &ziel).unwrap();
    assert!(aus.to_string_lossy().contains("_r"), "{}", aus.display());
    assert_eq!(&Bild16::laden(&aus).unwrap(), r.bild());

    for _ in 0..6 {
        geladen.rueckgaengig().unwrap();
    }
    assert_eq!(geladen.bild(), &grund);
    // Alle Striche zurückgenommen und gespeichert: nicht mehr retuschiert.
    geladen.speichern(&mut e).unwrap();
    assert!(!e.retuschiert);
    assert!(!e.ordner.join(RETUSCHE_ERGEBNIS).exists());

    retusche::verwerfen(&mut e).unwrap();
    assert!(!e.ordner.join(retusche::ORDNER).exists());
    assert_eq!(datei_inhalt(&e.bild), grund_datei);
    assert!(anderes.bild.is_file());
}

#[test]
fn quelle_anderer_groesse_ist_gesperrt() {
    let t = Temp::neu();
    let mut r = Retusche::neu(&t.0, Bild16::neu(40, 30, [0; 3]));
    let f = r
        .quelle_einlegen(
            Quelle::Ergebnis { nummer: 3 },
            Arc::new(Bild16::neu(41, 30, [0; 3])),
        )
        .unwrap_err()
        .to_string();
    assert!(f.contains("gesperrt") && f.contains("41 × 30"), "{f}");
    let ohne = r.strich(&Strich {
        quelle: Quelle::Ergebnis { nummer: 3 },
        groesse: 5.0,
        haerte: 1.0,
        punkte: vec![[1.0, 1.0]],
    });
    assert!(ohne.is_err(), "ohne Momentaufnahme kein Strich");
    assert_eq!(r.bild(), &Bild16::neu(40, 30, [0; 3]));
}

#[test]
fn momentaufnahme_bleibt_solange_striche_darauf_verweisen() {
    let t = Temp::neu();
    let mut r = Retusche::neu(&t.0, Bild16::neu(40, 30, [0; 3]));
    let q = Quelle::Ergebnis { nummer: 4 };
    r.quelle_einlegen(q, Arc::new(Bild16::neu(40, 30, [100; 3])))
        .unwrap();
    r.strich(&Strich {
        quelle: q,
        groesse: 6.0,
        haerte: 1.0,
        punkte: vec![[10.0, 10.0]],
    })
    .unwrap();
    // Das andere Ergebnis wurde inzwischen verändert: die alte Aufnahme gilt weiter.
    r.quelle_einlegen(q, Arc::new(Bild16::neu(40, 30, [200; 3])))
        .unwrap();
    r.strich(&Strich {
        quelle: q,
        groesse: 6.0,
        haerte: 1.0,
        punkte: vec![[30.0, 10.0]],
    })
    .unwrap();
    assert_eq!(r.bild().pixel(30, 10), [100; 3]);
}

#[test]
fn speichern_legt_einen_geloeschten_ergebnisordner_nicht_wieder_an() {
    let t = Temp::neu();
    let e = ergebnis(&t, 1, &muster(30, 20, 1));
    let mut r = Retusche::oeffnen(&e).unwrap();
    let q = Quelle::Ergebnis { nummer: 9 };
    r.quelle_einlegen(q, Arc::new(muster(30, 20, 2))).unwrap();
    r.strich(&Strich {
        quelle: q,
        groesse: 8.0,
        haerte: 1.0,
        punkte: vec![[10.0, 10.0]],
    })
    .unwrap();
    let stand = r.speicherstand();
    // Ergebnis inzwischen gelöscht (Ausgabeliste „Löschen“).
    fs::remove_dir_all(&e.ordner).unwrap();
    assert!(stand.schreiben().is_err());
    assert!(!e.ordner.exists(), "gelöschter Ordner bleibt weg");
    assert!(retusche::ausgerichtete_quelle(&e.ordner, 0).is_err());
    assert!(!e.ordner.exists());
}

#[test]
fn ebene_ohne_passende_strichliste_wird_neu_gerechnet() {
    let t = Temp::neu();
    let grund = muster(80, 60, 6);
    let mut e = ergebnis(&t, 1, &grund);
    let q = Quelle::Ergebnis { nummer: 2 };
    let mut r = Retusche::oeffnen(&e).unwrap();
    r.quelle_einlegen(q, Arc::new(muster(80, 60, 7))).unwrap();
    for s in striche(4, 80.0, 60.0) {
        r.strich(&Strich { quelle: q, ..s }).unwrap();
    }
    r.speichern(&mut e).unwrap();
    let gemalt = r.bild().clone();
    // Wie ein Absturz nach dem Umbenennen einer neueren Ebene, aber vor `striche.json`:
    // gleiche Maße, anderer Inhalt.
    muster(80, 60, 99)
        .speichern_tiff(&e.ordner.join(RETUSCHE_ERGEBNIS))
        .unwrap();
    let geladen = Retusche::oeffnen(&e).unwrap();
    assert_eq!(geladen.bild(), &gemalt, "aus den Strichen nachgerechnet");
    assert!(
        geladen.geaendert(),
        "nachgerechneter Stand wird wieder geschrieben"
    );
    // Gegenprobe: passende Dateien werden ohne Nachrechnen übernommen.
    let mut geladen = geladen;
    geladen.speichern(&mut e).unwrap();
    let wieder = Retusche::oeffnen(&e).unwrap();
    assert!(!wieder.geaendert());
    assert_eq!(wieder.bild(), &gemalt);
}

#[cfg(unix)]
#[test]
fn gescheitertes_speichern_bleibt_geaendert() {
    use std::os::unix::fs::PermissionsExt;
    let t = Temp::neu();
    let mut e = ergebnis(&t, 1, &muster(40, 30, 1));
    let q = Quelle::Ergebnis { nummer: 2 };
    let mut r = Retusche::oeffnen(&e).unwrap();
    r.quelle_einlegen(q, Arc::new(muster(40, 30, 2))).unwrap();
    r.strich(&Strich {
        quelle: q,
        groesse: 8.0,
        haerte: 1.0,
        punkte: vec![[10.0, 10.0]],
    })
    .unwrap();
    let ordner = e.ordner.join(retusche::ORDNER);
    assert!(ordner.is_dir(), "Momentaufnahme hat den Ordner angelegt");
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o555)).unwrap();
    let stand = r.speicherstand();
    let fehler = stand.schreiben();
    fs::set_permissions(&ordner, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(fehler.is_err(), "schreibgeschützt");
    assert!(
        r.geaendert(),
        "gescheitertes Schreiben gilt nicht als gespeichert"
    );
    // Erfolgreiches Schreiben einer älteren Kopie: spätere Striche bleiben „geändert“.
    let alt = r.speicherstand();
    r.strich(&Strich {
        quelle: q,
        groesse: 8.0,
        haerte: 1.0,
        punkte: vec![[30.0, 10.0]],
    })
    .unwrap();
    assert!(alt.schreiben().unwrap());
    r.als_gespeichert_markieren_bis(alt.stand());
    assert!(r.geaendert());
    r.speichern(&mut e).unwrap();
    assert!(!r.geaendert() && e.retuschiert);
}

/// Retusche mit Strichen aus Ergebnis 2 in Ergebnis 1, gespeichert.
fn gespeicherte_retusche(t: &Temp) -> (Ergebnis, Bild16) {
    let mut e = ergebnis(t, 1, &muster(90, 70, 4));
    let anderes = ergebnis(t, 2, &muster(90, 70, 5));
    let mut r = Retusche::oeffnen(&e).unwrap();
    let q = Quelle::Ergebnis { nummer: 2 };
    r.quelle_einlegen(q, Arc::new(retusche::ergebnis_bild(&anderes).unwrap()))
        .unwrap();
    for s in striche(6, 90.0, 70.0) {
        r.strich(&Strich { quelle: q, ..s }).unwrap();
    }
    r.speichern(&mut e).unwrap();
    assert!(e.retuschiert);
    (e, r.bild().clone())
}

/// Verwerfen löscht `striche.json` zuerst. Bricht es danach ab (hier: die Maske lässt
/// sich nicht löschen), ist die Retusche beim nächsten Öffnen weg und kommt nicht aus
/// den Strichen zurück. Vorher wurde `striche.json` zuletzt gelöscht.
#[test]
fn abgebrochenes_verwerfen_holt_die_retusche_nicht_zurueck() {
    let t = Temp::neu();
    let (mut e, _) = gespeicherte_retusche(&t);
    let maske = e.ordner.join(MASKE);
    fs::remove_file(&maske).unwrap();
    fs::create_dir_all(maske.join("sperre")).unwrap();
    assert!(retusche::verwerfen(&mut e).is_err());
    assert!(!e.ordner.join(STRICHE).exists());
    let r = Retusche::oeffnen(&e).unwrap();
    assert!(r.striche().is_empty() && !r.geaendert());
}

/// Der Export nimmt die gespeicherte Retusche auch dann, wenn `retuschiert` in der
/// Sitzung noch nicht gesetzt ist (Absturz vor dem verzögerten Speichern der Sitzung).
#[test]
fn export_nimmt_die_retusche_auch_ohne_merkmal_der_sitzung() {
    let t = Temp::neu();
    let (mut e, bild) = gespeicherte_retusche(&t);
    e.retuschiert = false;
    let ziel = t.0.join("export");
    fs::create_dir_all(&ziel).unwrap();
    let aus = export::speichern(&e, Format::Tiff16, &ziel).unwrap();
    assert!(aus.to_string_lossy().contains("_r"), "{}", aus.display());
    assert_eq!(Bild16::laden(&aus).unwrap(), bild);
    // Ebene ohne Striche (abgebrochenes Verwerfen) zählt nicht als Retusche.
    fs::remove_file(e.ordner.join(STRICHE)).unwrap();
    let aus = export::speichern(&e, Format::Tiff16, &ziel).unwrap();
    assert!(!aus.to_string_lossy().contains("_r"), "{}", aus.display());
}
