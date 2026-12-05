//! EXIF-Drehung Ende zu Ende über den Kern: Quellbilder mit Orientation 3, 6 und 8
//! ergeben Miniatur, Ergebnis und Export in aufrechter Lage, wie in der Kameraanzeige.
//!
//! Maßstab ist dieselbe Reihe, aufrecht gespeichert (Orientation 1): Nach dem Drehen
//! sieht die Engine bitgleich dieselben Pixel, also muss auch das Ergebnis bitgleich
//! sein. Die gedrehten Pixel entstehen von Hand aus der EXIF-Norm, nicht über die
//! Drehfunktion des Programms. Negativkontrolle: dieselben gedrehten Pixel mit
//! Orientation 1 ergeben ein quer liegendes, anderes Ergebnis.
//!
//! Die Datei setzt `XDG_CACHE_HOME` auf einen Testordner (Miniaturen-Cache), deshalb
//! liegt alles, was Miniaturen liest, in einem einzigen Test.
// Tests brechen bei Fehlschlag absichtlich mit Panik ab; das ist hier die Meldung.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Koordinaten, Maße und Testobjekte heißen kurz (x, y, b, h, n, t, e), wie in der
// Herleitung der EXIF-Lagen; ausgeschrieben würde das Musterbild unlesbarer.
#![allow(clippy::many_single_char_names)]
// Testbilder werden mit kleinen, bekannten Ganzzahlen berechnet.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use image::{ImageDecoder as _, RgbImage};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use studio_kern::{
    export,
    render::Lauf,
    sitzung::{Ergebnis, Format, Sitzung},
    vorschau::miniatur,
    KernFehler, Methode,
};

static NAECHSTER: AtomicUsize = AtomicUsize::new(0);

fn wurzel() -> PathBuf {
    std::env::temp_dir().join(format!("kern-exif-drehung-{}", std::process::id()))
}

struct Temp(PathBuf);
impl Temp {
    fn neu() -> Self {
        let p = wurzel().join(format!("t{}", NAECHSTER.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&p).unwrap();
        Self(p.canonicalize().unwrap())
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Aufrechte Fokusreihe (Breite `b`, Höhe `h`, Bild `k` von `n`): Rauschtextur, scharf
/// nur im Querstreifen `k`, sonst weich; jede Ecke mit eigener Farbe, damit Drehung und
/// Spiegelung auffallen.
fn aufrecht(k: usize, n: usize, b: u32, h: u32) -> RgbImage {
    let textur = |x: u32, y: u32| {
        let (bx, by) = (x / 2, y / 2);
        let v = bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663);
        (v.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0
    };
    let weich = |x: u32, y: u32| {
        let mut s = 0.0;
        let mut z = 0.0;
        for yy in y.saturating_sub(3)..=(y + 3).min(h - 1) {
            for xx in x.saturating_sub(3)..=(x + 3).min(b - 1) {
                s += textur(xx, yy);
                z += 1.0;
            }
        }
        s / z
    };
    RgbImage::from_fn(b, h, |x, y| {
        let streifen = (y as usize) * n / (h as usize);
        let v = if streifen == k {
            textur(x, y)
        } else {
            weich(x, y)
        };
        let g = 0.15 + 0.6 * v;
        let farbe = match (x < b / 2, y < h / 2) {
            (true, true) => [1.0, 0.3, 0.3],
            (false, true) => [0.3, 1.0, 0.3],
            (true, false) => [0.3, 0.3, 1.0],
            (false, false) => [1.0, 1.0, 0.3],
        };
        image::Rgb(farbe.map(|f| (g * f * 255.0).round() as u8))
    })
}

/// Gespeicherte Pixel zu einem aufrechten Bild und der EXIF-Orientierung `lage`, von
/// Hand aus der EXIF-Norm: Anzeigepixel (x, y) stammt aus dem gespeicherten Pixel
/// `quelle(x, y)`.
fn gespeichert(lage: u8, oben: &RgbImage) -> RgbImage {
    let (ab, ah) = oben.dimensions();
    let (sb, sh) = if lage >= 5 { (ah, ab) } else { (ab, ah) };
    let mut s = RgbImage::new(sb, sh);
    for y in 0..ah {
        for x in 0..ab {
            let (qx, qy) = match lage {
                2 => (sb - 1 - x, y),
                3 => (sb - 1 - x, sh - 1 - y),
                4 => (x, sh - 1 - y),
                5 => (y, x),
                6 => (y, sh - 1 - x),
                7 => (sb - 1 - y, sh - 1 - x),
                8 => (sb - 1 - y, x),
                _ => (x, y),
            };
            s.put_pixel(qx, qy, *oben.get_pixel(x, y));
        }
    }
    s
}

/// Unkomprimiertes 8-Bit-RGB-TIFF mit Orientation-Feld, von Hand geschrieben (ein IFD,
/// ein Streifen), damit der Test nicht vom Schreibweg des Programms abhängt.
fn tiff_schreiben(pfad: &Path, bild: &RgbImage, lage: u8) {
    let (b, h) = bild.dimensions();
    let eintraege: [(u16, u16, u32); 10] = [
        (256, 4, b),
        (257, 4, h),
        (258, 3, 134), // BitsPerSample: drei Werte ab Versatz 134
        (259, 3, 1),
        (262, 3, 2),
        (273, 4, 140), // Bilddaten ab Versatz 140
        (274, 3, u32::from(lage)),
        (277, 3, 3),
        (278, 4, h),
        (279, 4, b * h * 3),
    ];
    let mut v = b"II*\0\x08\0\0\0".to_vec();
    v.extend_from_slice(&10_u16.to_le_bytes());
    for (tag, art, wert) in eintraege {
        v.extend_from_slice(&tag.to_le_bytes());
        v.extend_from_slice(&art.to_le_bytes());
        let anzahl: u32 = if tag == 258 { 3 } else { 1 };
        v.extend_from_slice(&anzahl.to_le_bytes());
        v.extend_from_slice(&wert.to_le_bytes());
    }
    v.extend_from_slice(&0_u32.to_le_bytes());
    assert_eq!(v.len(), 134);
    for _ in 0..3 {
        v.extend_from_slice(&8_u16.to_le_bytes());
    }
    v.extend_from_slice(bild.as_raw());
    fs::write(pfad, v).unwrap();
}

/// JPEG (Qualität 95) mit EXIF-Block, der nur die Orientation enthält.
fn jpeg_schreiben(pfad: &Path, bild: &RgbImage, lage: u8) {
    use image::ImageEncoder as _;
    let mut exif = b"II*\0\x08\0\0\0\x01\0".to_vec();
    for teil in [
        &0x0112_u16.to_le_bytes()[..],
        &3_u16.to_le_bytes(),
        &1_u32.to_le_bytes(),
        &u32::from(lage).to_le_bytes(),
        &0_u32.to_le_bytes(),
    ] {
        exif.extend_from_slice(teil);
    }
    let mut enc =
        image::codecs::jpeg::JpegEncoder::new_with_quality(fs::File::create(pfad).unwrap(), 95);
    enc.set_exif_metadata(exif).unwrap();
    let (b, h) = bild.dimensions();
    enc.write_image(bild, b, h, image::ExtendedColorType::Rgb8)
        .unwrap();
}

/// Schreibt eine Reihe aus `n` Bildern; je Bild `lage_fuer(k)` als gespeicherte Lage und
/// `tag_fuer(k)` als Orientation-Feld.
fn reihe(
    ordner: &Path,
    n: usize,
    lage_fuer: impl Fn(usize) -> u8,
    tag_fuer: impl Fn(usize) -> u8,
) -> Vec<PathBuf> {
    (0..n)
        .map(|k| {
            let p = ordner.join(format!("fokus-{:02}.tif", k + 1));
            let oben = aufrecht(k, n, 96, 144);
            tiff_schreiben(&p, &gespeichert(lage_fuer(k), &oben), tag_fuer(k));
            p
        })
        .collect()
}

fn rendern(ordner: &Path) -> Result<Ergebnis, KernFehler> {
    let mut s = Sitzung::oeffnen(ordner).unwrap();
    s.einstellungen.regler.methode = Methode::Pyramide;
    s.einstellungen.regler.radius = 4;
    s.einstellungen.regler.glaettung = 2;
    let mut lauf = Lauf::starten(&s)?;
    let start = Instant::now();
    loop {
        if let Some(e) = lauf.ergebnis() {
            return e;
        }
        assert!(start.elapsed() < Duration::from_secs(300), "Rendern hängt");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Liest ein Bild ohne jede Drehung und gibt Orientierung und Pixel zurück.
fn roh_lesen(pfad: &Path) -> (image::metadata::Orientation, image::DynamicImage) {
    let mut dek = image::ImageReader::open(pfad)
        .unwrap()
        .with_guessed_format()
        .unwrap()
        .into_decoder()
        .unwrap();
    let o = dek.orientation().unwrap();
    (o, image::DynamicImage::from_decoder(dek).unwrap())
}

#[test]
fn miniatur_ergebnis_und_export_stehen_aufrecht() {
    fs::create_dir_all(wurzel().join("cache")).unwrap();
    // Vor allen Miniaturen gesetzt; siehe Dateikopf.
    std::env::set_var("XDG_CACHE_HOME", wurzel().join("cache"));
    let n = 3;
    let mass = Temp::neu();
    let quellen_oben = reihe(&mass.0, n, |_| 1, |_| 1);
    let oben = rendern(&mass.0).unwrap();
    let bild_oben = roh_lesen(&oben.bild).1.into_rgb16();
    // Das Ausrichten beschneidet den Rand um die Filterreserve; hochkant bleibt es.
    let (mb, mh) = bild_oben.dimensions();
    assert!(mb < mh && mb > 80, "Maßstab hochkant: {mb} × {mh}");
    let mini_oben = miniatur(&quellen_oben[0], 64).unwrap();
    let ziel = Temp::neu();
    let formate = [
        Format::Tiff16,
        Format::Png16,
        Format::Jpeg { qualitaet: 95 },
    ];
    let export_oben: Vec<_> = formate
        .iter()
        .map(|&f| {
            let p = export::speichern(
                &oben,
                f,
                &ziel.0.join(format!("oben.{}", export::endung(f))),
            )
            .unwrap();
            roh_lesen(&p).1
        })
        .collect();

    for lage in [3_u8, 6, 8] {
        let t = Temp::neu();
        let quellen = reihe(&t.0, n, |_| lage, |_| lage);
        let vorher: Vec<Vec<u8>> = quellen.iter().map(|p| fs::read(p).unwrap()).collect();
        // Miniatur: aufrecht und gleich der aufrecht gespeicherten Quelle.
        let m = miniatur(&quellen[0], 64).unwrap();
        assert_eq!(m, mini_oben, "Lage {lage}: Miniatur");
        // Ergebnis: bitgleich mit dem Maßstab, also aufrecht, mit Orientation 1.
        let e = rendern(&t.0).unwrap_or_else(|f| panic!("Lage {lage}: {f}"));
        let (o, bild) = roh_lesen(&e.bild);
        assert_eq!(o, image::metadata::Orientation::NoTransforms, "Lage {lage}");
        let bild = bild.into_rgb16();
        assert_eq!(bild.dimensions(), (mb, mh), "Lage {lage}: Ergebnis");
        assert!(bild == bild_oben, "Lage {lage}: Ergebnis nicht aufrecht");
        let (_, vorschau) = roh_lesen(&e.vorschau);
        assert_eq!((vorschau.width(), vorschau.height()), (mb, mh));
        // Export in allen Formaten: Orientation 1 (bzw. keine), aufrechte Pixel.
        for (f, erwartet) in formate.iter().zip(&export_oben) {
            let p = export::speichern(
                &e,
                *f,
                &ziel.0.join(format!("l{lage}.{}", export::endung(*f))),
            )
            .unwrap();
            let (o, b) = roh_lesen(&p);
            assert_eq!(o, image::metadata::Orientation::NoTransforms, "{f:?}");
            assert_eq!((b.width(), b.height()), (mb, mh), "{f:?}");
            assert!(b == *erwartet, "Lage {lage} {f:?}: Export nicht aufrecht");
        }
        // Quellbilder unverändert.
        for (p, v) in quellen.iter().zip(&vorher) {
            assert_eq!(&fs::read(p).unwrap(), v, "{} verändert", p.display());
        }
    }

    // Negativkontrolle: gedrehte Pixel ohne Orientation liegen quer und weichen ab.
    let t = Temp::neu();
    let quellen = reihe(&t.0, n, |_| 6, |_| 1);
    let m = miniatur(&quellen[0], 64).unwrap();
    assert_eq!(
        (m.breite, m.hoehe),
        (64, 43),
        "Negativkontrolle Miniatur quer"
    );
    let e = rendern(&t.0).unwrap();
    let b = roh_lesen(&e.bild).1.into_rgb16();
    assert_eq!(b.dimensions(), (mh, mb), "Negativkontrolle Ergebnis quer");

    cache_und_jpeg_pruefen();
    let _ = fs::remove_dir_all(wurzel().join("cache"));
}

/// Teil von [`miniatur_ergebnis_und_export_stehen_aufrecht`] (gleicher Cache-Ordner).
fn cache_und_jpeg_pruefen() {
    // Cache: Dieselbe Datei mit geänderter Orientation, gleicher Größe und gleicher
    // Änderungszeit (wie `exiftool -P`) liefert die neue Lage, nicht die alte Miniatur.
    let t = Temp::neu();
    let p = t.0.join("wechsel.tif");
    let oben = aufrecht(0, 1, 96, 144);
    tiff_schreiben(&p, &gespeichert(6, &oben), 1);
    let zeit = fs::metadata(&p).unwrap().modified().unwrap();
    assert_eq!(
        (
            miniatur(&p, 64).unwrap().breite,
            miniatur(&p, 64).unwrap().hoehe
        ),
        (64, 43)
    );
    let groesse = fs::metadata(&p).unwrap().len();
    tiff_schreiben(&p, &gespeichert(6, &oben), 6);
    fs::File::options()
        .write(true)
        .open(&p)
        .unwrap()
        .set_modified(zeit)
        .unwrap();
    assert_eq!(fs::metadata(&p).unwrap().len(), groesse);
    assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), zeit);
    let m = miniatur(&p, 64).unwrap();
    assert_eq!(
        (m.breite, m.hoehe),
        (43, 64),
        "Cache hat die alte Lage geliefert"
    );

    // JPEG mit Orientation 8: Miniatur hochkant, oben links rötlich (Ecke rot).
    let t = Temp::neu();
    let p = t.0.join("hoch.jpg");
    jpeg_schreiben(&p, &gespeichert(8, &oben), 8);
    let m = miniatur(&p, 64).unwrap();
    assert_eq!((m.breite, m.hoehe), (43, 64), "JPEG-Miniatur hochkant");
    let px = &m.rgba[(2 * m.breite as usize + 2) * 4..][..3];
    assert!(
        px[0] > px[1] && px[0] > px[2],
        "oben links nicht rot: {px:?}"
    );
}

/// Gemischte Lagen in einer Reihe (eine Aufnahme hochkant getaggt, zwei quer, gleiche
/// gespeicherte Maße) scheitern mit der verständlichen Meldung. Negativkontrolle: alle
/// quer gerendert gelingt.
#[test]
fn gemischte_lagen_scheitern_verstaendlich() {
    let t = Temp::neu();
    reihe(&t.0, 3, |_| 1, |k| if k == 1 { 6 } else { 1 });
    let text = rendern(&t.0).unwrap_err().to_string();
    assert!(
        text.contains("Unterschiedliche Bildmaße")
            && text.contains("fokus-02.tif")
            && text.contains("hoch oder quer"),
        "{text}"
    );
    let t = Temp::neu();
    reihe(&t.0, 3, |_| 1, |_| 1);
    rendern(&t.0).unwrap();
}
