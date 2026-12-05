//! Synthetische Fokusreihe mit bekannter Tiefe, gemeinsam für Tests und das
//! Laufzeit-Beispiel (`examples/methoden_laufzeit.rs`).
//!
//! Das Bild ist in ein Raster aus Feldern geteilt (4 Spalten). Jedes Feld liegt in
//! genau einer Tiefe `d` (nullbasierter Quellindex). Quelle `k` zeigt das Feld mit
//! einem Gauß-Weichzeichner der Breite `SIGMA_JE_BILD · |k − d|`, also scharf genau
//! bei `k = d`. Die Tiefen sind permutiert, damit auch Sprünge über mehrere Bilder
//! vorkommen. Werte bleiben linear zwischen etwa 0,1 und 0,6 (unter dem Ausgabeknie).
#![allow(dead_code)] // Grund: Tests und Beispiel nutzen jeweils nur einen Teil.
use fokus_stapler::{schreiben, Ausgabe, Bild, Exif, Reihe, Tonwert};
use std::path::Path;

pub const SIGMA_JE_BILD: f32 = 0.6;
/// Quellen werden als RGB [v, 0,9 v, 0,8 v] geschrieben; Luminanz = LUM · v.
pub const LUM: f32 = 0.2126 + 0.7152 * 0.9 + 0.0722 * 0.8;

pub struct Szene {
    pub breite: usize,
    pub hoehe: usize,
    pub n: usize,
    pub spalten: usize,
    pub zeilen: usize,
    /// Tiefe (Quellindex) je Feld, zeilenweise.
    pub tiefe: Vec<usize>,
    /// Scharfe Textur in Luminanz.
    pub textur: Vec<f32>,
}

fn rauschen(x: usize, y: usize) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
}

impl Szene {
    pub fn neu(breite: usize, hoehe: usize, n: usize) -> Self {
        let spalten = n.min(4);
        let zeilen = n.div_ceil(spalten);
        // Permutation mit Schritt 5 (teilerfremd zu 8), sonst der Reihe nach.
        let tiefe = (0..spalten * zeilen)
            .map(|i| {
                if !n.is_multiple_of(5) {
                    (i * 5) % n
                } else {
                    i % n
                }
            })
            .collect();
        let textur = (0..breite * hoehe)
            .map(|i| {
                let (x, y) = ((i % breite) as f32, (i / breite) as f32);
                0.35 + 0.08 * (x * 0.31).sin() * (y * 0.23).cos()
                    + 0.15 * rauschen(i % breite, i / breite)
            })
            .collect();
        Self {
            breite,
            hoehe,
            n,
            spalten,
            zeilen,
            tiefe,
            textur,
        }
    }
    pub fn feld(&self, x: usize, y: usize) -> usize {
        let fx = (x * self.spalten / self.breite).min(self.spalten - 1);
        let fy = (y * self.zeilen / self.hoehe).min(self.zeilen - 1);
        fy * self.spalten + fx
    }
    /// Pixelrechteck [x0, x1) × [y0, y1) eines Feldes ohne `rand` Pixel am Feldrand.
    pub fn inneres(&self, feld: usize, rand: usize) -> [usize; 4] {
        let (fx, fy) = (feld % self.spalten, feld / self.spalten);
        let x0 = fx * self.breite / self.spalten;
        let x1 = (fx + 1) * self.breite / self.spalten;
        let y0 = fy * self.hoehe / self.zeilen;
        let y1 = (fy + 1) * self.hoehe / self.zeilen;
        [x0 + rand, x1 - rand, y0 + rand, y1 - rand]
    }
    /// Luminanz der Quelle `k` (wie aus der geschriebenen Datei gemessen).
    pub fn quelle(&self, k: usize) -> Vec<f32> {
        let stufen: Vec<Vec<f32>> = (0..self.n)
            .map(|abstand| {
                gauss(
                    &self.textur,
                    self.breite,
                    self.hoehe,
                    SIGMA_JE_BILD * abstand as f32,
                )
            })
            .collect();
        (0..self.breite * self.hoehe)
            .map(|i| {
                let d = self.tiefe[self.feld(i % self.breite, i / self.breite)];
                LUM * stufen[k.abs_diff(d)][i]
            })
            .collect()
    }
    /// Schreibt alle Quellen als lineare 16-Bit-TIFF; `verschiebung` px je Bild nach rechts.
    pub fn schreiben(&self, ordner: &Path, verschiebung: usize) -> Reihe {
        let stufen: Vec<Vec<f32>> = (0..self.n)
            .map(|abstand| {
                gauss(
                    &self.textur,
                    self.breite,
                    self.hoehe,
                    SIGMA_JE_BILD * abstand as f32,
                )
            })
            .collect();
        let mut bilder = Vec::new();
        for k in 0..self.n {
            let rgb = (0..self.breite * self.hoehe)
                .map(|i| {
                    let (x, y) = (i % self.breite, i / self.breite);
                    let xs = x.saturating_sub(k * verschiebung);
                    let j = y * self.breite + xs;
                    let d = self.tiefe[self.feld(xs, y)];
                    let v = stufen[k.abs_diff(d)][j];
                    [v, 0.9 * v, 0.8 * v]
                })
                .collect();
            let p = ordner.join(format!("quelle-{k:03}.tiff"));
            schreiben(
                &p,
                &Bild {
                    breite: self.breite,
                    hoehe: self.hoehe,
                    rgb,
                },
                &Exif::default(),
                &Ausgabe {
                    tonwert: Tonwert::Linear16,
                    belichtung_ev: 0.0,
                },
            )
            .unwrap_or_else(|e| panic!("Quelle schreiben: {e}"));
            bilder.push(p);
        }
        Reihe {
            bilder,
            startschritt: None,
            inkrement: None,
            profil: None,
        }
    }
}

/// Separabler Gauß, Rand geklemmt; sigma 0 = Kopie.
pub fn gauss(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.0 {
        return src.to_vec();
    }
    let r = (3.0 * sigma).ceil() as isize;
    let kern: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let summe: f32 = kern.iter().sum();
    let kern: Vec<f32> = kern.iter().map(|v| v / summe).collect();
    let mut tmp = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (j, g) in kern.iter().enumerate() {
                let xx = (x as isize + j as isize - r).clamp(0, w as isize - 1) as usize;
                s += g * src[y * w + xx];
            }
            tmp[y * w + x] = s;
        }
    }
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (j, g) in kern.iter().enumerate() {
                let yy = (y as isize + j as isize - r).clamp(0, h as isize - 1) as usize;
                s += g * tmp[yy * w + x];
            }
            out[y * w + x] = s;
        }
    }
    out
}

/// Mittlerer quadrierter Laplace-Wert der Luminanz je Feldinneres.
pub fn feldschaerfe(lum: &[f32], s: &Szene, rand: usize) -> Vec<f64> {
    let w = s.breite;
    (0..s.tiefe.len())
        .map(|feld| {
            let [x0, x1, y0, y1] = s.inneres(feld, rand);
            let mut summe = 0.0_f64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = y * w + x;
                    let l = 4.0 * lum[i] - lum[i - 1] - lum[i + 1] - lum[i - w] - lum[i + w];
                    summe += (l as f64).powi(2);
                }
            }
            summe / ((x1 - x0) * (y1 - y0)) as f64
        })
        .collect()
}

/// Luminanz einer linearen 16-Bit-TIFF-Ausgabe.
pub fn lum_lesen(p: &Path) -> (usize, usize, Vec<f32>) {
    let b = image::open(p)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_rgb32f();
    let lum = b
        .pixels()
        .map(|p| 0.2126 * p.0[0] + 0.7152 * p.0[1] + 0.0722 * p.0[2])
        .collect();
    (b.width() as usize, b.height() as usize, lum)
}

/// Schräge Ebene: Tiefe `z(x) = x / (breite − 1) · (n − 1)` steigt stetig über die
/// Bildbreite, also auch gebrochene Tiefen zwischen zwei Quellen. Quelle `k` zeigt
/// Spalte `x` mit einem echten Gauß der Breite `SIGMA_JE_BILD · |k − z(x)|`, auf
/// `SIGMA_RASTER` gerundet. Bewusst kein lineares Mischen ganzzahliger Stufen: Das
/// wäre genau das Interpolationsmodell von Verfahren Tiefenkarte, der Prüfstand bestätigte sich
/// dann selbst. Die scharfe Wahrheit ist überall `LUM · textur`.
pub struct Rampe {
    pub breite: usize,
    pub hoehe: usize,
    pub n: usize,
    pub textur: Vec<f32>,
}

pub const SIGMA_RASTER: f32 = 0.02;

impl Rampe {
    pub fn neu(breite: usize, hoehe: usize, n: usize) -> Self {
        // Gleiche Textur wie `Szene`.
        let textur = Szene::neu(breite, hoehe, n).textur;
        Self {
            breite,
            hoehe,
            n,
            textur,
        }
    }
    pub fn z(&self, x: f64) -> f64 {
        x / (self.breite - 1) as f64 * (self.n - 1) as f64
    }
    /// Luminanz aller Quellen.
    pub fn quellen(&self) -> Vec<Vec<f32>> {
        let (w, h) = (self.breite, self.hoehe);
        let stufe = |k: usize, x: usize| -> usize {
            let sigma = SIGMA_JE_BILD * (k as f32 - self.z(x as f64) as f32).abs();
            (sigma / SIGMA_RASTER).round() as usize
        };
        let mut cache: std::collections::HashMap<usize, Vec<f32>> = Default::default();
        (0..self.n)
            .map(|k| {
                let mut q = vec![0.0; w * h];
                for x in 0..w {
                    let s = stufe(k, x);
                    let g = cache
                        .entry(s)
                        .or_insert_with(|| gauss(&self.textur, w, h, s as f32 * SIGMA_RASTER));
                    for y in 0..h {
                        q[y * w + x] = LUM * g[y * w + x];
                    }
                }
                q
            })
            .collect()
    }
    /// Schreibt die Quellen als lineare 16-Bit-TIFF.
    pub fn schreiben(&self, ordner: &Path) -> Reihe {
        let mut bilder = Vec::new();
        for (k, q) in self.quellen().into_iter().enumerate() {
            let rgb = q
                .into_iter()
                .map(|l| {
                    let v = l / LUM;
                    [v, 0.9 * v, 0.8 * v]
                })
                .collect();
            let p = ordner.join(format!("quelle-{k:03}.tiff"));
            schreiben(
                &p,
                &Bild {
                    breite: self.breite,
                    hoehe: self.hoehe,
                    rgb,
                },
                &Exif::default(),
                &Ausgabe {
                    tonwert: Tonwert::Linear16,
                    belichtung_ev: 0.0,
                },
            )
            .unwrap_or_else(|e| panic!("Quelle schreiben: {e}"));
            bilder.push(p);
        }
        Reihe {
            bilder,
            startschritt: None,
            inkrement: None,
            profil: None,
        }
    }
    /// Messbänder: `baender` gleich breite senkrechte Streifen, ohne `rand` Pixel am
    /// Bildrand. Ergebnis je Band [x0, x1, y0, y1).
    pub fn baender(&self, baender: usize, rand: usize) -> Vec<[usize; 4]> {
        (0..baender)
            .map(|b| {
                let x0 = (b * self.breite / baender).max(rand);
                let x1 = ((b + 1) * self.breite / baender).min(self.breite - rand);
                [x0, x1, rand, self.hoehe - rand]
            })
            .collect()
    }
}

/// Mittlerer quadrierter Laplace-Wert der Luminanz `lum` (Breite `w`) in einem
/// Rechteck [x0, x1) × [y0, y1).
pub fn schaerfe_in(lum: &[f32], w: usize, [x0, x1, y0, y1]: [usize; 4]) -> f64 {
    let mut summe = 0.0_f64;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y * w + x;
            let l = 4.0 * lum[i] - lum[i - 1] - lum[i + 1] - lum[i - w] - lum[i + w];
            summe += (l as f64).powi(2);
        }
    }
    summe / ((x1 - x0) * (y1 - y0)) as f64
}
