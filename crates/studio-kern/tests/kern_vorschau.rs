//! Vorschau: Miniaturen (8 Bit, Größe, Cache, RAW-Vorschau) und Schärfewert mit Negativkontrolle.
//!
//! Ein Test je Prozessaufgabe: Die Datei setzt `XDG_CACHE_HOME` auf einen Testordner, damit
//! der echte Cache des Benutzers sauber bleibt. Deshalb läuft der reguläre Teil als ein
//! einziger Test (kein paralleles Lesen der Umgebung während des Setzens).
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen berechnet.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Once,
};
use studio_kern::vorschau::{cache_ordner, miniatur, schaerfe, schaerfe_bild};

fn wurzel() -> PathBuf {
    std::env::temp_dir().join(format!("kern-vorschau-{}", std::process::id()))
}

fn umgebung() {
    static EINMAL: Once = Once::new();
    EINMAL.call_once(|| {
        fs::create_dir_all(wurzel().join("cache")).unwrap();
        // Vor allen Bildzugriffen gesetzt; siehe Dateikopf.
        std::env::set_var("XDG_CACHE_HOME", wurzel().join("cache"));
    });
}

struct Aufraeumen;
impl Drop for Aufraeumen {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(wurzel());
    }
}

/// Rauschtextur 0..1 in 2×2-Blöcken (übersteht die Verkleinerung auf 512 px).
fn textur(x: u32, y: u32) -> f32 {
    let (bx, by) = (x / 2, y / 2);
    let h = bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663);
    let h = h.wrapping_mul(2_654_435_761) >> 24;
    h as f32 / 255.0
}

/// Kastenweichzeichner mit Radius `r` (separabel), Ränder geklemmt.
fn weich(feld: &[f32], b: usize, h: usize, r: usize) -> Vec<f32> {
    let mut zwischen = vec![0.0; feld.len()];
    for y in 0..h {
        for x in 0..b {
            let (von, bis) = (x.saturating_sub(r), (x + r).min(b - 1));
            let s: f32 = feld[y * b + von..=y * b + bis].iter().sum();
            zwischen[y * b + x] = s / (bis - von + 1) as f32;
        }
    }
    let mut aus = vec![0.0; feld.len()];
    for y in 0..h {
        for x in 0..b {
            let (von, bis) = (y.saturating_sub(r), (y + r).min(h - 1));
            let s: f32 = (von..=bis).map(|yy| zwischen[yy * b + x]).sum();
            aus[y * b + x] = s / (bis - von + 1) as f32;
        }
    }
    aus
}

/// Bild einer synthetischen Fokusreihe: Spalten in `scharf` (Anteil der Breite) scharf,
/// alles andere weichgezeichnet.
fn fokusbild(pfad: &Path, scharf: std::ops::Range<f32>) {
    let (breite, hoehe) = (640usize, 480usize);
    let roh: Vec<f32> = (0..breite * hoehe)
        .map(|i| textur((i % breite) as u32, (i / breite) as u32))
        .collect();
    let unscharf = weich(&roh, breite, hoehe, 6);
    let img = image::RgbImage::from_fn(breite as u32, hoehe as u32, |x, y| {
        let i = y as usize * breite + x as usize;
        let rel = x as f32 / breite as f32;
        let v = if scharf.contains(&rel) {
            roh[i]
        } else {
            unscharf[i]
        };
        let g = (40.0 + 180.0 * v).round() as u8;
        image::Rgb([g, g, g])
    });
    img.save(pfad).unwrap();
}

fn schaerfe_pruefen(o: &Path) {
    let viertel: Vec<f32> = (0..4)
        .map(|k| {
            let p = o.join(format!("reihe-{k}.png"));
            let start = k as f32 * 0.25;
            fokusbild(&p, start..start + 0.25);
            schaerfe(&p).unwrap()
        })
        .collect();
    let halb = o.join("halb.png");
    fokusbild(&halb, 0.0..0.5);
    let halb = schaerfe(&halb).unwrap();
    let ganz_unscharf = o.join("unscharf.png");
    fokusbild(&ganz_unscharf, 0.0..0.0);
    let ganz_unscharf = schaerfe(&ganz_unscharf).unwrap();
    let grau = o.join("grau.png");
    image::RgbImage::from_pixel(300, 200, image::Rgb([128, 128, 128]))
        .save(&grau)
        .unwrap();
    let grau = schaerfe(&grau).unwrap();
    eprintln!("Schärfe: Viertel {viertel:?}, Hälfte {halb}, unscharf {ganz_unscharf}, grau {grau}");
    for v in &viertel {
        assert!((0.15..=0.35).contains(v), "Viertel scharf: {v}");
    }
    // Negativkontrolle: dieselbe Textur ganz unscharf und eine Fläche ohne Struktur.
    assert!(ganz_unscharf < 0.03, "ganz unscharf: {ganz_unscharf}");
    assert!(grau.abs() < f32::EPSILON, "grau: {grau}");
    assert!(halb > viertel.iter().copied().fold(0.0, f32::max) + 0.15);
}

fn groesse_und_bittiefe_pruefen(o: &Path) {
    let p = o.join("gross.png");
    fokusbild(&p, 0.0..1.0);
    let m = miniatur(&p, 160).unwrap();
    assert_eq!((m.breite, m.hoehe), (160, 120));
    assert_eq!(m.rgba.len(), 160 * 120 * 4);
    let m = miniatur(&p, 1000).unwrap();
    assert_eq!((m.breite, m.hoehe), (640, 480), "nie vergrößern");
    assert!(miniatur(&p, 0).is_err());

    // 16 Bit sRGB → 8 Bit: 65535 → 255, 32896 (= 128·257) → 128, 0 → 0.
    let b16 = image::ImageBuffer::<image::Rgb<u16>, _>::from_fn(4, 2, |_, _| {
        image::Rgb([65535u16, 32896, 0])
    });
    for name in ["tief16.png", "tief16.tiff"] {
        let q = o.join(name);
        b16.save(&q).unwrap();
        let m = miniatur(&q, 64).unwrap();
        assert_eq!(&m.rgba[..4], &[255, 128, 0, 255], "{name}");
    }
    fs::write(o.join("kaputt.jpg"), b"kein JPEG").unwrap();
    assert!(miniatur(&o.join("kaputt.jpg"), 64).is_err());
}

fn cache_pruefen(o: &Path) {
    let cache = cache_ordner().unwrap();
    assert_eq!(cache, wurzel().join("cache/fokusstapel-studio/miniaturen"));
    let p = o.join("wechsel.png");
    image::RgbImage::from_pixel(50, 40, image::Rgb([255, 255, 255]))
        .save(&p)
        .unwrap();
    let anzahl = || fs::read_dir(&cache).map_or(0, Iterator::count);
    let vorher = anzahl();
    assert_eq!(miniatur(&p, 20).unwrap().rgba[0], 255);
    assert_eq!(anzahl(), vorher + 1, "Miniatur im Cache abgelegt");
    miniatur(&p, 20).unwrap();
    assert_eq!(anzahl(), vorher + 1, "zweiter Aufruf aus dem Cache");
    miniatur(&p, 30).unwrap();
    assert_eq!(anzahl(), vorher + 2, "andere Kante, eigener Eintrag");
    // Inhalt ändert sich (neue Größe und Zeit): kein veraltetes Bild aus dem Cache.
    image::RgbImage::from_pixel(60, 40, image::Rgb([0, 0, 0]))
        .save(&p)
        .unwrap();
    fs::File::options()
        .write(true)
        .open(&p)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
        .unwrap();
    assert_eq!(miniatur(&p, 20).unwrap().rgba[0], 0);
    assert!(fs::read_dir(&cache).unwrap().all(|e| !e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .ends_with(".tmp")));
}

fn jpeg(b: u32, h: u32, farbe: [u8; 3]) -> Vec<u8> {
    let mut v = Vec::new();
    image::RgbImage::from_pixel(b, h, image::Rgb(farbe))
        .write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Jpeg)
        .unwrap();
    v
}

fn roh_vorschau_pruefen(o: &Path) {
    // Künstliche „RAW“-Datei: Fülldaten mit falschen Markern, kleines rotes Vorschaubild,
    // größeres blaues Vorschaubild. Für Kante 100 muss das blaue (kleinste ≥ 100) kommen.
    let mut datei = b"FUJIFILMCCD-RAW 0201".to_vec();
    datei.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0x00, 0x12, 0x34]);
    datei.extend(jpeg(80, 60, [255, 0, 0]));
    datei.extend((0..5000u32).map(|i| (i * 7 % 251) as u8));
    datei.extend(jpeg(200, 150, [0, 0, 255]));
    datei.extend((0..5000u32).map(|i| (i * 13 % 251) as u8));
    let p = o.join("aufnahme.raf");
    fs::write(&p, &datei).unwrap();
    let m = miniatur(&p, 100).unwrap();
    assert_eq!((m.breite, m.hoehe), (100, 75));
    assert!(m.rgba[2] > 200 && m.rgba[0] < 50, "blaue Vorschau erwartet");
    let m = miniatur(&p, 50).unwrap();
    assert_eq!((m.breite, m.hoehe), (50, 38));
    assert!(
        m.rgba[0] > 200 && m.rgba[2] < 50,
        "rote Vorschau erwartet: {:?}",
        &m.rgba[..4]
    );
    // Ohne eingebettete Vorschau entwickelt die Engine, und Unlesbares ist ein Fehler.
    fs::write(o.join("leer.cr3"), b"ftypcrx kein Inhalt").unwrap();
    assert!(miniatur(&o.join("leer.cr3"), 64).is_err());
}

/// Rauschtextur 0..1 in Blöcken von `block` px.
fn textur_block(x: usize, y: usize, block: usize) -> f32 {
    textur((x / block * 2) as u32, (y / block * 2) as u32)
}

/// Kastenweichzeichner mit laufender Summe (O(n) unabhängig vom Radius), Ränder geklemmt.
fn weich_schnell(feld: &[f32], b: usize, h: usize, r: usize) -> Vec<f32> {
    if r == 0 {
        return feld.to_vec();
    }
    let zeile = |hole: &dyn Fn(usize) -> f32, n: usize, aus: &mut dyn FnMut(usize, f32)| {
        let klemm = |i: isize| hole(i.clamp(0, n as isize - 1) as usize);
        let breite = (2 * r + 1) as f32;
        let mut summe: f32 = (-(r as isize)..=r as isize).map(klemm).sum();
        for i in 0..n {
            aus(i, summe / breite);
            summe += klemm(i as isize + r as isize + 1) - klemm(i as isize - r as isize);
        }
    };
    let mut zw = vec![0.0; feld.len()];
    for y in 0..h {
        zeile(&|x| feld[y * b + x], b, &mut |x, v| zw[y * b + x] = v);
    }
    let mut aus = vec![0.0; feld.len()];
    for x in 0..b {
        zeile(&|y| zw[y * b + x], h, &mut |y, v| aus[y * b + x] = v);
    }
    aus
}

/// Fokus statt Strukturgröße: Bei 4096 × 3072 (Raster-Schritt 8, wie ein 24-MP-Bild
/// gegenüber einer 512-px-Miniatur) muss der Wert für jede Strukturgröße mit dem
/// Weichzeichnen deutlich fallen, und das scharfe Bild muss deutlich über 0 liegen.
#[test]
fn schaerfe_bei_hoher_aufloesung_folgt_dem_fokus() {
    let (b, h) = (4096usize, 3072usize);
    let mut tabelle = Vec::new();
    for block in [1usize, 2, 4, 8] {
        let roh: Vec<f32> = (0..b * h)
            .map(|i| textur_block(i % b, i / b, block))
            .collect();
        let werte: Vec<f32> = [0usize, 3, 6]
            .iter()
            .map(|&r| {
                let feld = weich_schnell(&roh, b, h, r);
                let grau = image::GrayImage::from_fn(b as u32, h as u32, |x, y| {
                    image::Luma([(40.0 + 180.0 * feld[y as usize * b + x as usize]).round() as u8])
                });
                schaerfe_bild(&image::DynamicImage::ImageLuma8(grau))
            })
            .collect();
        tabelle.push((block, werte));
    }
    eprintln!("Schärfe 4096 × 3072, Block px → r = 0/3/6: {tabelle:.3?}");
    for (block, werte) in &tabelle {
        // Grobe Struktur hat weniger Kantenfläche; scharf bleibt trotzdem klar über 0.
        assert!(werte[0] > 0.15, "Block {block}: scharf nur {}", werte[0]);
        assert!(
            werte[0] > 2.0 * werte[1] && werte[1] >= werte[2],
            "Block {block}: {werte:?}"
        );
    }
}

#[test]
fn vorschau_gesamt() {
    umgebung();
    let _weg = Aufraeumen;
    let o = wurzel().join("bilder");
    fs::create_dir_all(&o).unwrap();
    groesse_und_bittiefe_pruefen(&o);
    cache_pruefen(&o);
    roh_vorschau_pruefen(&o);
    schaerfe_pruefen(&o);
}

/// Messung Miniatur und Schärfe aus 24-MP-JPEG.
/// Aufruf: `cargo test --release -p studio-kern --test kern_vorschau -- --ignored --nocapture`
#[test]
#[ignore = "Zeitmessung nur im Release-Build aussagekräftig; im Debug-Build ist das Erzeugen des Testbilds langsam"]
fn messung_miniatur_24mp_jpeg() {
    umgebung();
    let o = wurzel().join("messung");
    fs::create_dir_all(&o).unwrap();
    // Zwei Fälle: fotoähnlich (Verläufe, mäßige Textur) und reines Rauschen (schlimmster
    // Fall für den Entropiedekoder, so in Kamerabildern nicht anzutreffen).
    let foto = image::RgbImage::from_fn(6000, 4000, |x, y| {
        let t = textur(x / 3, y / 3) * 40.0;
        let r = (x as f32 / 6000.0 * 160.0 + t) as u8;
        let g = (y as f32 / 4000.0 * 160.0 + t) as u8;
        image::Rgb([r, g, 90 + (t as u8)])
    });
    let rauschen = image::RgbImage::from_fn(6000, 4000, |x, y| {
        let v = (textur(x, y) * 200.0) as u8;
        image::Rgb([v, v / 2 + (x % 64) as u8, 255 - v])
    });
    let mut zeiten = Vec::new();
    for (name, img) in [("foto", foto), ("rauschen", rauschen)] {
        let p = o.join(format!("24mp-{name}.jpg"));
        img.save(&p).unwrap();
        drop(img);
        let groesse = fs::metadata(&p).unwrap().len() / 1024;
        let mut ms = Vec::new();
        for kante in [256, 257, 258, 512, 513] {
            let start = std::time::Instant::now();
            let m = miniatur(&p, kante).unwrap();
            ms.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(m.breite, kante);
        }
        let start = std::time::Instant::now();
        miniatur(&p, 256).unwrap();
        let cache = start.elapsed().as_secs_f64() * 1000.0;
        // Schärfe liest das ganze Bild in Originalauflösung, ohne Cache.
        let start = std::time::Instant::now();
        let wert = schaerfe(&p).unwrap();
        let schaerfe_ms = start.elapsed().as_secs_f64() * 1000.0;
        zeiten.push(format!(
            "{name} ({groesse} KiB): {ms:.0?}, aus Cache {cache:.1}, Schärfe {schaerfe_ms:.0} ms (Wert {wert:.3})"
        ));
    }
    eprintln!("Miniatur 24 MP JPEG, ms ohne Cache: {zeiten:#?}");
    let _ = fs::remove_dir_all(wurzel());
}
