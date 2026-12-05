//! Echtdaten-Prüfstand für die drei Methoden (über `methoden_parameter::optionen`):
//! Laufzeit, Arbeitsspeicher und Bildkennzahlen je Methode und Einstellung.
//!
//! ```text
//! cargo run --release -p fokus-stapler --example studio_pruefstand -- \
//!     lauf QUELLORDNER DATENORDNER [--alt NAME=TIFF]
//! ```
//!
//! `--alt` nimmt weitere, früher gerechnete Stapel in die Messung auf.
//!
//! Teilbefehle (von `lauf` als eigene Prozesse gestartet, einzeln nutzbar):
//! - `stapeln QUELLE ZIEL METHODE RADIUS GLAETTUNG`: ein Lauf über die App-Schnittstelle
//!   (METHODE: gewichtet, tiefenkarte oder pyramide).
//! - `messen ZIEL REFERENZ.tiff NAME=TIFF…`: Kennzahlen und Ausschnitte.
//! - `flecken [--liste] TIFF…`: schwarze Flecken im Motiv zählen (siehe [`befehl_flecken`]).
//!
//! Laufzeit = Wanduhr des Kindprozesses, Spitzen-RAM = `VmHWM` aus `/proc/<pid>/status`
//! (alle 100 ms gelesen; der Hochwasserstand fällt nie, verpasst also höchstens das
//! Wachstum der letzten 100 ms). Quellbilder werden nur gelesen.
use fokus_qualitaet::{
    geometrie::{registrieren, warpen, Aehnlichkeit, Grau, Registrierung},
    luminanz, schrift, Messbild,
};
use fokus_stapler::{
    methoden_parameter::{self, Methode, MethodenParameter},
    reihe, stapeln, Optionen, Reihe,
};
use image::{Rgb, RgbImage};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::{
    error::Error,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

type Ergebnis<T> = Result<T, Box<dyn Error>>;

/// Obergrenze je Lauf: kein Lauf länger als 45 min.
const ZEITLIMIT: Duration = Duration::from_secs(45 * 60);
/// Methode, Radius, Glättung je Engine-Lauf: Standardregler und je eine Variante.
const LAEUFE: [(Methode, u32, u32); 6] = [
    (Methode::Gewichtet, 8, 4),
    (Methode::Tiefenkarte, 8, 4),
    (Methode::Pyramide, 8, 4),
    (Methode::Gewichtet, 16, 10),
    (Methode::Tiefenkarte, 16, 10),
    (Methode::Pyramide, 16, 10),
];
/// Kantenlänge eines Ausschnitts in Pixeln (100 %).
const AUSSCHNITT: u32 = 256;

fn main() -> Ergebnis<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("stapeln") if args.len() == 6 => befehl_stapeln(&args[1..]),
        Some("messen") if args.len() >= 4 => befehl_messen(&args[1..]),
        Some("lauf") if args.len() >= 3 => befehl_lauf(&args[1..]),
        Some("flecken") if args.len() >= 2 => befehl_flecken(&args[1..]),
        _ => Err("studio_pruefstand lauf QUELLE DATEN [--alt NAME=TIFF] | stapeln QUELLE ZIEL gewichtet|tiefenkarte|pyramide RADIUS GLAETTUNG | messen ZIEL REFERENZ NAME=TIFF… | flecken [--liste] TIFF…".into()),
    }
}

fn methode(text: &str) -> Ergebnis<Methode> {
    match text {
        "gewichtet" => Ok(Methode::Gewichtet),
        "tiefenkarte" => Ok(Methode::Tiefenkarte),
        "pyramide" => Ok(Methode::Pyramide),
        _ => Err(format!("unbekannte Methode {text}").into()),
    }
}

fn wort(m: Methode) -> &'static str {
    match m {
        Methode::Gewichtet => "gewichtet",
        Methode::Tiefenkarte => "tiefenkarte",
        Methode::Pyramide => "pyramide",
    }
}

fn name(m: Methode, r: u32, g: u32) -> String {
    format!("{}{r}-{g}", wort(m))
}

/// Hochwasserstand des Arbeitsspeichers eines Prozesses in KiB.
fn vmhwm_kib(pid: &str) -> Option<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|z| z.strip_prefix("VmHWM:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()
}

fn befehl_stapeln(a: &[String]) -> Ergebnis<()> {
    let p = MethodenParameter {
        methode: methode(&a[2])?,
        radius: a[3].parse()?,
        glaettung: a[4].parse()?,
    };
    // Basis wie in der App: Standardoptionen (sRGB16, +2 EV, Ausrichten an).
    let o = methoden_parameter::optionen(&Optionen::default(), &p)?;
    let reihe = Reihe::lesen(Path::new(&a[0]))?;
    let start = Instant::now();
    let e = stapeln(&reihe, &o, &mut AtomicBool::new(false), Path::new(&a[1]))?;
    let zeile = json!({
        "methode": wort(p.methode),
        "radius": p.radius,
        "glaettung": p.glaettung,
        "bilder": reihe.bilder.len(),
        "sekunden_engine": e.laufzeit_sekunden,
        "sekunden_aufruf": start.elapsed().as_secs_f64(),
        "vmhwm_kib_selbst": vmhwm_kib("self"),
        "rahmen": [e.rahmen.breite, e.rahmen.hoehe],
        "massstab": e.rahmen.massstab,
        "kritisch": e.kritisch,
        "lichter_ausgabe_prozent": e.befund.lichter_ausgabe_prozent,
        "bild": e.bild,
    });
    println!("{zeile}");
    Ok(())
}

struct Messung {
    sekunden: f64,
    vmhwm_kib: Option<u64>,
    erfolg: bool,
    stdout: String,
}

/// Startet einen Kindprozess, misst Wanduhr und Spitzen-RAM, bricht nach `ZEITLIMIT` ab.
fn ausfuehren(mut befehl: Command, log: &Path) -> Ergebnis<Messung> {
    let stderr = fs::File::create(log)?;
    let start = Instant::now();
    let mut kind = befehl
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr))
        .spawn()?;
    let pid = kind.id().to_string();
    let mut stdout = kind.stdout.take().ok_or("keine Standardausgabe")?;
    let leser = std::thread::spawn(move || {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut s).map(|_| s)
    });
    let mut hoch = None;
    let status = loop {
        if let Some(v) = vmhwm_kib(&pid) {
            hoch = Some(hoch.map_or(v, |h: u64| h.max(v)));
        }
        if let Some(s) = kind.try_wait()? {
            break Some(s);
        }
        if start.elapsed() > ZEITLIMIT {
            kind.kill()?;
            kind.wait()?;
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let sekunden = start.elapsed().as_secs_f64();
    let stdout = leser.join().map_err(|_| "Leser abgestürzt")??;
    Ok(Messung {
        sekunden,
        vmhwm_kib: hoch,
        erfolg: status.is_some_and(|s| s.success()),
        stdout,
    })
}

/// Ein vorhandenes Protokoll gilt als erledigt; ein fehlgeschlagener Lauf hält an,
/// statt beim Messen an einem fehlenden Bild zu scheitern.
fn erledigt(protokoll: &Path) -> Ergebnis<bool> {
    if !protokoll.exists() {
        return Ok(false);
    }
    let v: Value = serde_json::from_slice(&fs::read(protokoll)?)?;
    if v["fehler"] == true {
        return Err(format!(
            "{} meldet einen Fehler; Log prüfen, Protokoll und Ergebnisordner entfernen, neu starten",
            protokoll.display()
        )
        .into());
    }
    Ok(true)
}

fn last() -> String {
    fs::read_to_string("/proc/loadavg").unwrap_or_default()
}

fn befehl_lauf(a: &[String]) -> Ergebnis<()> {
    let quelle = PathBuf::from(&a[0]);
    let daten = PathBuf::from(&a[1]);
    let mut alt = Vec::new();
    let mut i = 2;
    while i < a.len() {
        match (a[i].as_str(), a.get(i + 1)) {
            ("--alt", Some(v)) => alt.push(v.clone()),
            _ => return Err(format!("unbekannte Option {}", a[i]).into()),
        }
        i += 2;
    }
    fs::create_dir_all(&daten)?;
    let selbst = std::env::current_exe()?;
    let mut bilder = Vec::new();
    for (m, r, g) in LAEUFE {
        let n = name(m, r, g);
        let ziel = daten.join(&n);
        let protokoll = daten.join(format!("{n}.json"));
        if !erledigt(&protokoll)? {
            if ziel.exists() {
                return Err(
                    format!("{} existiert ohne Protokoll; Ordner prüfen", ziel.display()).into(),
                );
            }
            eprintln!("{n}: Start, Last {}", last().trim());
            let mut c = Command::new(&selbst);
            c.arg("stapeln")
                .arg(&quelle)
                .arg(&ziel)
                .arg(wort(m))
                .arg(r.to_string())
                .arg(g.to_string());
            let mess = ausfuehren(c, &daten.join(format!("{n}.log")))?;
            let mut v: Value = if mess.erfolg {
                serde_json::from_str(mess.stdout.trim())?
            } else {
                json!({"methode": wort(m), "radius": r, "glaettung": g, "fehler": true})
            };
            v["sekunden_wanduhr"] = json!(mess.sekunden);
            v["vmhwm_kib"] = json!(mess.vmhwm_kib);
            v["last_danach"] = json!(last().trim());
            fs::write(&protokoll, serde_json::to_string_pretty(&v)?)?;
            eprintln!(
                "{n}: {:.1} s, {:?} KiB, Erfolg {}",
                mess.sekunden, mess.vmhwm_kib, mess.erfolg
            );
        }
        bilder.push(format!("{n}={}", ziel.join("stapel.tiff").display()));
    }
    bilder.extend(alt);
    let referenz = daten
        .join(name(Methode::Pyramide, 8, 4))
        .join("stapel.tiff");
    let mut args = vec![
        daten.join("messung").display().to_string(),
        referenz.display().to_string(),
    ];
    args.extend(bilder);
    befehl_messen(&args)
}

// ---------------------------------------------------------------- Messen

struct Kandidat {
    name: String,
    bild: Messbild,
    grau: Grau,
    registrierung: Option<Registrierung>,
}

/// Grober Startwert der Ähnlichkeit (nur Maßstab und Verschiebung) per NCC-Suche
/// auf stark verkleinerten Bildern; `registrieren` verfeinert danach.
fn grobsuche(referenz: &Grau, bild: &Grau) -> (f64, Aehnlichkeit) {
    let k = referenz.breite.max(referenz.hoehe).div_ceil(160).max(1);
    let r = referenz.verkleinern(k).glaetten(1.0);
    let b = bild.verkleinern(k).glaetten(1.0);
    let rand_x = r.breite / 8;
    let rand_y = r.hoehe / 8;
    let punkte: Vec<(f64, f64, f64)> = (rand_y..r.hoehe - rand_y)
        .step_by(2)
        .flat_map(|y| (rand_x..r.breite - rand_x).step_by(2).map(move |x| (x, y)))
        .map(|(x, y)| (x as f64, y as f64, f64::from(r.wert(x, y))))
        .collect();
    let (cr, cb) = (
        ((r.breite as f64 - 1.0) / 2.0, (r.hoehe as f64 - 1.0) / 2.0),
        ((b.breite as f64 - 1.0) / 2.0, (b.hoehe as f64 - 1.0) / 2.0),
    );
    let suche = (r.breite / 8) as i32;
    let massstaebe: Vec<f64> = (0..=140).map(|i| 0.5 * 1.01f64.powi(i)).collect();
    let (ncc, s, tx, ty) = massstaebe
        .par_iter()
        .map(|&s| {
            let mut best = (f64::MIN, s, 0.0, 0.0);
            for dy in -suche..=suche {
                for dx in -suche..=suche {
                    let tx = cb.0 - s * cr.0 + f64::from(dx);
                    let ty = cb.1 - s * cr.1 + f64::from(dy);
                    let paare: Vec<(f64, f64)> = punkte
                        .iter()
                        .filter_map(|&(x, y, v)| {
                            b.bilinear(s * x + tx, s * y + ty, 0.0)
                                .map(|w| (v, f64::from(w)))
                        })
                        .collect();
                    if paare.len() * 2 < punkte.len() {
                        continue;
                    }
                    let n = fokus_qualitaet::geometrie::ncc_paare(&paare);
                    if n > best.0 {
                        best = (n, s, tx, ty);
                    }
                }
            }
            best
        })
        .reduce(
            || (f64::MIN, 1.0, 0.0, 0.0),
            |a, b| if b.0 > a.0 { b } else { a },
        );
    let kf = k as f64;
    (
        ncc,
        Aehnlichkeit {
            a: s,
            b: 0.0,
            tx: s * 0.5 - 0.5 + kf * (tx + 0.5 - 0.5 * s),
            ty: s * 0.5 - 0.5 + kf * (ty + 0.5 - 0.5 * s),
        },
    )
}

/// Separable Gaußglättung der Farbkanäle (Vorfilter vor dem Verkleinern).
fn glaetten_rgba(b: &Messbild, sigma: f32) -> Messbild {
    let r = (sigma * 3.0).ceil().max(1.0) as isize;
    let kern: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let summe: f32 = kern.iter().sum();
    let (w, h) = (b.width() as isize, b.height() as isize);
    let roh = b.as_raw();
    let falten = |quelle: &[u16], horizontal: bool| -> Vec<u16> {
        (0..h)
            .into_par_iter()
            .flat_map_iter(|y| {
                let kern = &kern;
                (0..w).flat_map(move |x| {
                    let mut s = [0.0f32; 3];
                    for (j, k) in kern.iter().enumerate() {
                        let d = j as isize - r;
                        let (xx, yy) = if horizontal {
                            ((x + d).clamp(0, w - 1), y)
                        } else {
                            (x, (y + d).clamp(0, h - 1))
                        };
                        let p = ((yy * w + xx) * 4) as usize;
                        for (c, sc) in s.iter_mut().enumerate() {
                            *sc += k * f32::from(quelle[p + c]);
                        }
                    }
                    let p = ((y * w + x) * 4) as usize;
                    [
                        (s[0] / summe).round() as u16,
                        (s[1] / summe).round() as u16,
                        (s[2] / summe).round() as u16,
                        quelle[p + 3],
                    ]
                })
            })
            .collect()
    };
    let zwischen = falten(roh, true);
    let fertig = falten(&zwischen, false);
    Messbild::from_raw(b.width(), b.height(), fertig).unwrap_or_else(|| b.clone())
}

fn laden(name: &str, pfad: &Path, referenz: Option<&Grau>) -> Ergebnis<Kandidat> {
    let bild = reihe::bildleser(pfad)
        .map_err(|e| format!("{}: {e}", pfad.display()))?
        .decode()
        .map_err(|e| format!("{}: {e}", pfad.display()))?
        .to_rgba16();
    let grau = Grau::aus_messbild(&bild);
    let mut k = Kandidat {
        name: name.into(),
        bild,
        grau,
        registrierung: None,
    };
    let Some(r) = referenz else { return Ok(k) };
    let start = if (k.grau.breite, k.grau.hoehe) == (r.breite, r.hoehe) {
        Aehnlichkeit::IDENTITAET
    } else if (k.grau.breite > k.grau.hoehe) == (r.breite > r.hoehe) {
        grobsuche(r, &k.grau).1
    } else {
        // Hochformat gegen Querformat (z. B. ältere Stapel mit angewandter
        // EXIF-Drehung): beide Vierteldrehungen probieren, die bessere behalten.
        let rechts = image::imageops::rotate90(&k.bild);
        let links = image::imageops::rotate270(&k.bild);
        let (gr, gl) = (Grau::aus_messbild(&rechts), Grau::aus_messbild(&links));
        let (sr, sl) = (grobsuche(r, &gr), grobsuche(r, &gl));
        eprintln!(
            "{name}: Vierteldrehung, NCC rechts {:.3}, links {:.3}",
            sr.0, sl.0
        );
        if sr.0 >= sl.0 {
            (k.bild, k.grau) = (rechts, gr);
            sr.1
        } else {
            (k.bild, k.grau) = (links, gl);
            sl.1
        }
    };
    let reg = registrieren(r, &k.grau, Some(start))?;
    let t = reg.abbildung;
    let identisch = (t.a - 1.0).abs() < 1e-4
        && t.b.abs() < 1e-4
        && t.tx.abs() < 0.25
        && t.ty.abs() < 0.25
        && (k.grau.breite, k.grau.hoehe) == (r.breite, r.hoehe);
    if !identisch {
        let s = reg.massstab;
        let quelle = if s > 1.02 {
            glaetten_rgba(&k.bild, 0.5 * (s * s - 1.0).sqrt() as f32)
        } else {
            k.bild.clone()
        };
        k.bild = warpen(&quelle, r.breite as u32, r.hoehe as u32, &t);
        k.grau = Grau::aus_messbild(&k.bild);
    }
    k.registrierung = Some(reg);
    Ok(k)
}

/// Schreibt 100-%-Ausschnitte der gewählten Bilder nebeneinander als JPEG (Qualität 85).
fn streifen(k: &[Kandidat], zeigen: &[usize], (x, y): (u32, u32), datei: &Path) -> Ergebnis<()> {
    let leiste = 22u32;
    let luecke = 4u32;
    let breite = (zeigen.len() as u32 * (AUSSCHNITT + luecke)).saturating_sub(luecke);
    let mut b = RgbImage::from_pixel(breite.max(1), AUSSCHNITT + leiste, Rgb([24, 24, 24]));
    for (spalte, &j) in zeigen.iter().enumerate() {
        let x0 = spalte as u32 * (AUSSCHNITT + luecke);
        schrift::schreiben(&mut b, x0 + 4, 4, &k[j].name, 2, Rgb([230, 230, 230]));
        for dy in 0..AUSSCHNITT {
            for dx in 0..AUSSCHNITT {
                let p = k[j].bild.get_pixel(x + dx, y + dy);
                b.put_pixel(
                    x0 + dx,
                    leiste + dy,
                    Rgb([(p[0] / 257) as u8, (p[1] / 257) as u8, (p[2] / 257) as u8]),
                );
            }
        }
    }
    let mut aus = fs::File::create(datei)?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut aus, 85).encode_image(&b)?;
    aus.flush()?;
    Ok(())
}

fn varianz(werte: &[f64]) -> f64 {
    let n = werte.len().max(1) as f64;
    let m = werte.iter().sum::<f64>() / n;
    werte.iter().map(|v| (v - m).powi(2)).sum::<f64>() / n
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn befehl_messen(a: &[String]) -> Ergebnis<()> {
    let ziel = PathBuf::from(&a[0]);
    fs::create_dir_all(ziel.join("ausschnitte"))?;
    let referenz = laden("Referenz", Path::new(&a[1]), None)?;
    let (w, h) = (referenz.grau.breite, referenz.grau.hoehe);
    if w < 2 * AUSSCHNITT as usize || h < 2 * AUSSCHNITT as usize {
        return Err("Referenz zu klein für die Messung (mindestens 512 × 512 px)".into());
    }
    let mut k: Vec<Kandidat> = Vec::new();
    for spec in &a[2..] {
        let (n, p) = spec.split_once('=').ok_or("NAME=TIFF erwartet")?;
        eprintln!("lade und registriere {n}");
        k.push(laden(n, Path::new(p), Some(&referenz.grau))?);
    }
    drop(referenz);
    // Gemeinsam gültige Pixel: in allen Bildern abgedeckt, 16 px Abstand zum Rand.
    let rand = 16;
    let gueltig: Vec<bool> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            x >= rand
                && y >= rand
                && x + rand < w
                && y + rand < h
                && k.iter().all(|c| c.bild.as_raw()[i * 4 + 3] == 65535)
        })
        .collect();
    let anteil_gueltig = gueltig.iter().filter(|v| **v).count() as f64 / (w * h) as f64;
    let lumas: Vec<Vec<f32>> = k.iter().map(|c| luminanz(&c.bild)).collect();
    // Laplace auf leicht geglätteter Luma (σ = 1 px), damit Pixelrauschen die
    // Schärfezahl weniger treibt als echtes Detail.
    let scharf: Vec<Vec<f32>> = lumas
        .iter()
        .map(|l| {
            Grau {
                breite: w,
                hoehe: h,
                werte: l.clone(),
            }
            .glaetten(1.0)
            .werte
        })
        .collect();
    // Photometrische Verstärkung aus der Registrierung (Bild ≈ g·Referenz + o):
    // Laplace-Varianz wird durch g² geteilt, sonst zählt hellere Tonkurve als Schärfe.
    let gain2: Vec<f64> = k
        .iter()
        .map(|c| {
            c.registrierung
                .as_ref()
                .map_or(1.0, |r| r.verstaerkung)
                .powi(2)
        })
        .collect();

    // Schärfe je Region: 8×8-Raster, Laplace-Varianz (4er-Nachbarschaft) und Lumavarianz.
    let raster = 8usize;
    let mut regionen = Vec::new();
    for ry in 0..raster {
        for rx in 0..raster {
            let (x0, x1) = (rx * w / raster, (rx + 1) * w / raster);
            let (y0, y1) = (ry * h / raster, (ry + 1) * h / raster);
            let werte: Vec<(f64, f64, usize)> = scharf
                .par_iter()
                .map(|l| {
                    let (mut lap, mut lum) = (Vec::new(), Vec::new());
                    for y in y0.max(1)..y1.min(h - 1) {
                        for x in x0.max(1)..x1.min(w - 1) {
                            let i = y * w + x;
                            if gueltig[i]
                                && gueltig[i - 1]
                                && gueltig[i + 1]
                                && gueltig[i - w]
                                && gueltig[i + w]
                            {
                                lap.push(f64::from(
                                    l[i - 1] + l[i + 1] + l[i - w] + l[i + w] - 4.0 * l[i],
                                ));
                                lum.push(f64::from(l[i]));
                            }
                        }
                    }
                    (varianz(&lap), varianz(&lum), lap.len())
                })
                .collect();
            regionen.push(werte);
        }
    }
    let flaeche = (w / raster) * (h / raster);
    // Motiv: Regionen zur Hälfte gültig, Lumastreuung (Mittel aller Bilder) in der oberen Hälfte.
    let streuung: Vec<f64> = regionen
        .iter()
        .map(|r| r.iter().map(|v| v.1).sum::<f64>() / r.len() as f64)
        .collect();
    let schwelle = median(
        regionen
            .iter()
            .zip(&streuung)
            .filter(|(r, _)| r[0].2 * 2 >= flaeche)
            .map(|(_, s)| *s)
            .collect(),
    );
    let motiv: Vec<usize> = (0..regionen.len())
        .filter(|&i| regionen[i][0].2 * 2 >= flaeche && streuung[i] >= schwelle)
        .collect();

    // Lichthof-Kandidaten an Kontrastkanten: Kanten aus dem Mittel aller Bilder.
    let mittel = Grau {
        breite: w,
        hoehe: h,
        werte: (0..w * h)
            .into_par_iter()
            .map(|i| lumas.iter().map(|l| l[i]).sum::<f32>() / lumas.len() as f32)
            .collect(),
    }
    .glaetten(2.0);
    let abstand = 72usize;
    let gradienten: Vec<(usize, f32, f32, f32)> = (abstand..h - abstand)
        .into_par_iter()
        .flat_map_iter(|y| {
            let mittel = &mittel;
            let gueltig = &gueltig;
            (abstand..w - abstand).filter_map(move |x| {
                let i = y * w + x;
                if !(gueltig[i - abstand]
                    && gueltig[i + abstand]
                    && gueltig[i - abstand * w]
                    && gueltig[i + abstand * w])
                {
                    return None;
                }
                let gx = mittel.wert(x + 1, y) - mittel.wert(x - 1, y);
                let gy = mittel.wert(x, y + 1) - mittel.wert(x, y - 1);
                Some((i, gx, gy, gx.hypot(gy)))
            })
        })
        .collect();
    let mut betraege: Vec<f32> = gradienten.iter().map(|g| g.3).collect();
    betraege.sort_by(f32::total_cmp);
    let grenze = betraege
        .get((betraege.len() as f64 * 0.995) as usize)
        .copied()
        .unwrap_or(f32::MAX);
    drop(betraege);
    let kanten: Vec<&(usize, f32, f32, f32)> =
        gradienten.iter().filter(|g| g.3 >= grenze).collect();
    let schritt = kanten.len().div_ceil(20_000).max(1);
    let kanten: Vec<_> = kanten.into_iter().step_by(schritt).collect();
    // Profil quer zur Kante (dunkel → hell). Lichthof = mittlere Aufhellung der dunklen
    // Seite 4–40 px neben der Kante über deren Grund (52–64 px), geteilt durch den
    // Kantenkontrast (Grund gegen 8–16 px auf der hellen Seite).
    let halo: Vec<Vec<Option<f64>>> = lumas
        .iter()
        .map(|l| {
            let g = Grau {
                breite: w,
                hoehe: h,
                werte: l.clone(),
            };
            kanten
                .par_iter()
                .map(|&&(i, gx, gy, betrag)| {
                    let (nx, ny) = (f64::from(gx / betrag), f64::from(gy / betrag));
                    let (x, y) = ((i % w) as f64, (i / w) as f64);
                    let p = |t: i32| {
                        g.bilinear(x + nx * f64::from(t), y + ny * f64::from(t), 0.0)
                            .map(f64::from)
                    };
                    let mitte = |a: i32, b: i32| -> Option<f64> {
                        let v: Option<Vec<f64>> = (a..=b).map(p).collect();
                        v.map(|v| v.iter().sum::<f64>() / v.len() as f64)
                    };
                    let (d, b) = (mitte(-64, -52)?, mitte(8, 16)?);
                    let c = b - d;
                    if c < 0.05 {
                        return None;
                    }
                    let dunkel: Option<Vec<f64>> =
                        (-40..=-4).map(|t| p(t).map(|v| (v - d).max(0.0))).collect();
                    let dunkel = dunkel?;
                    Some(dunkel.iter().sum::<f64>() / dunkel.len() as f64 / c)
                })
                .collect()
        })
        .collect();
    // Alle Bilder auf derselben Kantenmenge vergleichen: Fällt eine Kante in einem Bild
    // heraus (Kontrast < 0,05 oder Profil außerhalb), fällt sie in allen heraus. Sonst
    // verlöre ein Bild mit flauen Kanten gerade die Kanten mit Lichthof und bekäme einen
    // günstigeren Median.
    let gemeinsam: Vec<bool> = (0..kanten.len())
        .map(|e| halo.iter().all(|hj| hj[e].is_some()))
        .collect();
    let kanten_gemeinsam = gemeinsam.iter().filter(|v| **v).count();

    // Grund: die dunkelsten 30 % des Mittelbilds (bei dunklem Hintergrund der Hintergrund).
    let mut sortiert: Vec<f32> = (0..w * h)
        .filter(|&i| gueltig[i])
        .map(|i| mittel.werte[i])
        .collect();
    sortiert.sort_by(f32::total_cmp);
    let grund_schwelle = sortiert
        .get(sortiert.len() * 3 / 10)
        .copied()
        .unwrap_or(0.0);
    drop(sortiert);
    // Ergebnis je Bild.
    let mut tabelle = Vec::new();
    for (j, c) in k.iter().enumerate() {
        let korr = |m: usize, i: usize| regionen[m][i].0 / gain2[i];
        let rel: Vec<f64> = motiv
            .iter()
            .map(|&m| {
                let max = (0..k.len()).map(|i| korr(m, i)).fold(0.0, f64::max);
                korr(m, j) / max.max(1e-30)
            })
            .collect();
        let beste = motiv
            .iter()
            .filter(|&&m| (0..k.len()).all(|i| korr(m, i) <= korr(m, j)))
            .count();
        let detail: Vec<f64> = motiv
            .iter()
            .map(|&m| regionen[m][j].0 / regionen[m][j].1.max(1e-30))
            .collect();
        let h_werte: Vec<f64> = halo[j]
            .iter()
            .zip(&gemeinsam)
            .filter_map(|(v, g)| v.filter(|_| *g))
            .collect();
        let h_anteil =
            h_werte.iter().filter(|v| **v > 0.10).count() as f64 / h_werte.len().max(1) as f64;
        let mut dunkel: Vec<f32> = (0..w * h)
            .filter(|&i| gueltig[i] && mittel.werte[i] <= grund_schwelle)
            .map(|i| lumas[j][i])
            .collect();
        dunkel.sort_by(f32::total_cmp);
        let grund = dunkel.get(dunkel.len() / 2).copied().unwrap_or(f32::NAN);
        let roh = c.bild.as_raw();
        let (mut n, mut l098, mut voll) = (0u64, 0u64, 0u64);
        for (i, g) in gueltig.iter().enumerate() {
            if *g {
                n += 1;
                let m = roh[i * 4..i * 4 + 3].iter().copied().max().unwrap_or(0);
                l098 += u64::from(m >= 64224);
                voll += u64::from(m == 65535);
            }
        }
        tabelle.push(json!({
            "name": c.name,
            "registrierung": c.registrierung,
            "schaerfe_relativ_median": median(rel.clone()),
            "schaerfe_relativ_mittel": rel.iter().sum::<f64>() / rel.len().max(1) as f64,
            "beste_regionen": beste,
            "detailanteil_median": median(detail),
            "laplace_varianz_regionen": regionen.iter().map(|r| r[j].0).collect::<Vec<_>>(),
            "lichthof_index_median": median(h_werte.clone()),
            "lichthof_anteil_ueber_0_10": h_anteil,
            "kanten_ausgewertet": h_werte.len(),
            "grund_luma_median": grund,
            "verstaerkung_gegen_referenz": gain2[j].sqrt(),
            "lichter_ab_98_prozent": l098 as f64 / n.max(1) as f64 * 100.0,
            "geclippt_65535_prozent": voll as f64 / n.max(1) as f64 * 100.0,
        }));
    }

    // Ausschnitte: 256-px-Blöcke im Motiv mit der größten Schärfe- bzw. Lichthof-Streuung.
    let blk = AUSSCHNITT as usize;
    let mut kandidaten: Vec<(f64, f64, usize, usize)> = Vec::new();
    for by in (0..h.saturating_sub(blk)).step_by(blk / 2) {
        for bx in (0..w.saturating_sub(blk)).step_by(blk / 2) {
            let alle = (by..by + blk).all(|y| gueltig[y * w + bx] && gueltig[y * w + bx + blk - 1]);
            if !alle {
                continue;
            }
            let lv: Vec<f64> = scharf
                .iter()
                .map(|l| {
                    let mut s = 0.0;
                    for y in (by + 1..by + blk - 1).step_by(2) {
                        for x in (bx + 1..bx + blk - 1).step_by(2) {
                            let i = y * w + x;
                            s += f64::from(l[i - 1] + l[i + 1] + l[i - w] + l[i + w] - 4.0 * l[i])
                                .powi(2);
                        }
                    }
                    s
                })
                .collect();
            let max = lv.iter().copied().fold(0.0, f64::max);
            let min = lv.iter().copied().fold(f64::MAX, f64::min);
            let mut werte = Vec::new();
            for y in (by..by + blk).step_by(4) {
                for x in (bx..bx + blk).step_by(4) {
                    werte.push(f64::from(mittel.wert(x, y)));
                }
            }
            kandidaten.push((max.ln() - min.max(1e-30).ln(), varianz(&werte), bx, by));
        }
    }
    // Nur Blöcke mit Motivstruktur (Streuung des geglätteten Mittelbilds im oberen Viertel).
    let mut lap_max: Vec<f64> = kandidaten.iter().map(|c| c.1).collect();
    lap_max.sort_by(f64::total_cmp);
    let struktur = lap_max.get(lap_max.len() * 3 / 4).copied().unwrap_or(0.0);
    let mut nach_streuung: Vec<_> = kandidaten.iter().filter(|c| c.1 >= struktur).collect();
    nach_streuung.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut gewaehlt: Vec<(usize, usize, String)> = Vec::new();
    for c in nach_streuung {
        if gewaehlt.len() >= 4 {
            break;
        }
        if gewaehlt
            .iter()
            .all(|g| g.0.abs_diff(c.2).max(g.1.abs_diff(c.3)) >= 2 * blk)
        {
            gewaehlt.push((c.2, c.3, "Schärfestreuung".into()));
        }
    }
    // Lichthof: Kante mit größter Spannweite des Index über die Bilder.
    let mut halo_kanten: Vec<(f64, usize)> = (0..kanten.len())
        .filter_map(|e| {
            let v: Option<Vec<f64>> = halo.iter().map(|hj| hj[e]).collect();
            let v = v?;
            let max = v.iter().copied().fold(0.0, f64::max);
            let min = v.iter().copied().fold(f64::MAX, f64::min);
            Some((max - min, kanten[e].0))
        })
        .collect();
    halo_kanten.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, i) in halo_kanten {
        if gewaehlt.len() >= 6 {
            break;
        }
        let (x, y) = (
            (i % w).saturating_sub(blk / 2),
            (i / w).saturating_sub(blk / 2),
        );
        let (x, y) = (x.min(w - blk), y.min(h - blk));
        if gewaehlt
            .iter()
            .all(|g| g.0.abs_diff(x).max(g.1.abs_diff(y)) >= 2 * blk)
        {
            gewaehlt.push((x, y, "Lichthof".into()));
        }
    }
    // Standard: Methoden mit Werkseinstellung und weitere Stapel (`--alt`); dazu ein
    // zweiter Streifen mit allen Engine-Läufen (Varianten).
    let zeigen: Vec<usize> = (0..k.len())
        .filter(|&j| {
            let n = &k[j].name;
            n.ends_with("8-4") || !n.contains('-')
        })
        .collect();
    let varianten: Vec<usize> = (0..k.len()).filter(|&j| k[j].name.contains('-')).collect();
    let mut ausschnitte = Vec::new();
    for (nr, (x, y, grund)) in gewaehlt.iter().enumerate() {
        let ordner = ziel.join("ausschnitte");
        let datei = ordner.join(format!("{:02}_{x}_{y}.jpg", nr + 1));
        streifen(&k, &zeigen, (*x as u32, *y as u32), &datei)?;
        streifen(
            &k,
            &varianten,
            (*x as u32, *y as u32),
            &ordner.join(format!("{:02}_{x}_{y}_varianten.jpg", nr + 1)),
        )?;
        ausschnitte.push(json!({"nr": nr + 1, "x": x, "y": y, "grund": grund, "datei": datei}));
    }
    // Übersicht (Referenz pyramide8-4 verkleinert, Ausschnitte umrandet) zur Sichtprüfung.
    if let Some(c) = k.iter().find(|c| c.name == "pyramide8-4").or(k.first()) {
        let f = w.div_ceil(1200).max(1);
        let mut u = RgbImage::new((w / f) as u32, (h / f) as u32);
        for (x, y, p) in u.enumerate_pixels_mut() {
            let q = c.bild.get_pixel(x * f as u32, y * f as u32);
            *p = Rgb([(q[0] / 257) as u8, (q[1] / 257) as u8, (q[2] / 257) as u8]);
        }
        for (nr, (x, y, _)) in gewaehlt.iter().enumerate() {
            let (x0, y0, s) = ((x / f) as u32, (y / f) as u32, (blk / f) as u32);
            for d in 0..s {
                for (px, py) in [
                    (x0 + d, y0),
                    (x0 + d, y0 + s),
                    (x0, y0 + d),
                    (x0 + s, y0 + d),
                ] {
                    if px < u.width() && py < u.height() {
                        u.put_pixel(px, py, Rgb([255, 64, 0]));
                    }
                }
            }
            schrift::schreiben(
                &mut u,
                x0 + 2,
                y0 + 2,
                &(nr + 1).to_string(),
                2,
                Rgb([255, 64, 0]),
            );
        }
        u.save(ziel.join("uebersicht.jpg"))?;
    }
    let bericht = json!({
        "rahmen": [w, h],
        "anteil_gueltig": anteil_gueltig,
        "motivregionen": motiv,
        "kanten": kanten.len(),
        "kanten_gemeinsam": kanten_gemeinsam,
        "bilder": tabelle,
        "ausschnitte": ausschnitte,
    });
    fs::write(
        ziel.join("messung.json"),
        serde_json::to_string_pretty(&bericht)?,
    )?;
    println!("| Bild | Schärfe rel. (Median) | beste Regionen | Detailanteil | Lichthof-Index | Lichthof > 0,10 | Grund-Luma | Lichter ≥ 98 % | 65535 |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for t in &tabelle {
        println!(
            "| {} | {:.3} | {}/{} | {:.4} | {:.3} | {:.1} % | {:.4} | {:.3} % | {:.3} % |",
            t["name"].as_str().unwrap_or("?"),
            t["schaerfe_relativ_median"].as_f64().unwrap_or(f64::NAN),
            t["beste_regionen"],
            motiv.len(),
            t["detailanteil_median"].as_f64().unwrap_or(f64::NAN),
            t["lichthof_index_median"].as_f64().unwrap_or(f64::NAN),
            t["lichthof_anteil_ueber_0_10"].as_f64().unwrap_or(f64::NAN) * 100.0,
            t["grund_luma_median"].as_f64().unwrap_or(f64::NAN),
            t["lichter_ab_98_prozent"].as_f64().unwrap_or(f64::NAN),
            t["geclippt_65535_prozent"].as_f64().unwrap_or(f64::NAN),
        );
    }
    println!(
        "Lichthof-Kanten: {} gewählt, {kanten_gemeinsam} in allen Bildern auswertbar (gemeinsame Menge)",
        kanten.len()
    );
    Ok(())
}

/// Schwelle „schwarz“: alle drei Kanäle unter 1 % von 65535.
const FLECK_DUNKEL: u16 = 655;
/// Kleinste Fleckgröße in Pixeln.
const FLECK_MIN_PX: usize = 25;
/// Breite des Rings um einen Fleck (Manhattan-Abstand, 4er-Nachbarschaft).
const FLECK_RING: i64 = 4;
/// Der Ring muss im Mittel heller sein als 10 % (Kanalmittel), sonst ist es dunkler Grund.
const FLECK_RING_HELL: f64 = 6553.5;

/// Zählt schwarze Flecken im Motiv: 8-verbundene Gebiete, in denen alle Kanäle unter 1 %
/// liegen, mindestens 25 px groß, deren Ring (alle Pixel im Manhattan-Abstand 1–4, also
/// vier Dilatationen mit der 4er-Nachbarschaft) im Mittel der drei Kanäle heller als 10 %
/// ist. Dunkler Grund hat einen dunklen Ring und zählt nicht. Dazu die Pixel, in denen
/// alle Kanäle genau 0 sind. Eine Zeile je Bild; `--liste` nennt jeden Fleck (x, y oben
/// links am umschreibenden Rechteck, Größe).
fn befehl_flecken(a: &[String]) -> Ergebnis<()> {
    let liste = a.iter().any(|x| x == "--liste");
    for pfad in a.iter().filter(|x| *x != "--liste") {
        let bild = reihe::bildleser(Path::new(pfad))
            .map_err(|e| format!("{pfad}: {e}"))?
            .decode()
            .map_err(|e| format!("{pfad}: {e}"))?
            .to_rgb16();
        let (b, h) = (bild.width() as usize, bild.height() as usize);
        let px = bild.as_raw();
        let dunkel: Vec<bool> = px
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p.iter().all(|&v| v < FLECK_DUNKEL))
            .collect();
        let null = px
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| p.iter().all(|&v| v == 0))
            .count();
        let luma = |i: usize| {
            px[3 * i..3 * i + 3]
                .iter()
                .map(|&v| f64::from(v))
                .sum::<f64>()
                / 3.0
        };
        // Gebiete per Flutfüllung (8er-Nachbarschaft), Nummer 0 = nicht dunkel.
        let mut nummer = vec![0u32; b * h];
        let mut naechste = 0u32;
        let mut treffer = 0usize;
        let mut treffer_px = 0usize;
        let mut stapel = Vec::new();
        let mut gebiet = Vec::new();
        let mut ring: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for start in 0..b * h {
            if !dunkel[start] || nummer[start] != 0 {
                continue;
            }
            naechste += 1;
            nummer[start] = naechste;
            stapel.push(start);
            gebiet.clear();
            while let Some(i) = stapel.pop() {
                gebiet.push(i);
                let (x, y) = ((i % b) as i64, (i / b) as i64);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= b as i64 || ny >= h as i64 {
                            continue;
                        }
                        let j = ny as usize * b + nx as usize;
                        if dunkel[j] && nummer[j] == 0 {
                            nummer[j] = naechste;
                            stapel.push(j);
                        }
                    }
                }
            }
            if gebiet.len() < FLECK_MIN_PX {
                continue;
            }
            ring.clear();
            for &i in &gebiet {
                let (x, y) = ((i % b) as i64, (i / b) as i64);
                for dy in -FLECK_RING..=FLECK_RING {
                    let rest = FLECK_RING - dy.abs();
                    for dx in -rest..=rest {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= b as i64 || ny >= h as i64 {
                            continue;
                        }
                        let j = ny as usize * b + nx as usize;
                        if nummer[j] != naechste {
                            ring.insert(j);
                        }
                    }
                }
            }
            let hell = ring.iter().map(|&j| luma(j)).sum::<f64>() / ring.len().max(1) as f64;
            if hell > FLECK_RING_HELL {
                treffer += 1;
                treffer_px += gebiet.len();
                if liste {
                    let x0 = gebiet.iter().map(|i| i % b).min().unwrap_or(0);
                    let y0 = gebiet.iter().map(|i| i / b).min().unwrap_or(0);
                    println!("  Fleck {x0} {y0} {}", gebiet.len());
                }
            }
        }
        let mp = (b * h) as f64 / 1e6;
        let name = Path::new(pfad)
            .parent()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        println!(
            "{name}: {b}x{h}, Flecken {treffer}, {:.1} px/MP, Pixel ganz schwarz {null}",
            treffer_px as f64 / mp
        );
    }
    Ok(())
}
