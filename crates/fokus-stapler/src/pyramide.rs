//! Global verankerte Binomialpyramide. Kacheln lesen fertige Ebenen statt
//! unabhängige Pyramiden zu starten; damit reicht ein lokaler Filterüberlapp.
use crate::{Bild, StaplerFehler};
use rayon::prelude::*;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
};

pub fn halb(b: &Bild) -> Bild {
    let (w, h) = (b.breite.div_ceil(2), b.hoehe.div_ceil(2));
    let k = [1.0_f64, 4.0, 6.0, 4.0, 1.0];
    let mut temp = vec![[0.0; 3]; w * b.hoehe];
    temp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, pixel) in row.iter_mut().enumerate() {
            let mut sum = [0.0_f64; 3];
            for (j, weight) in k.iter().enumerate() {
                let xx = (2 * x + j).saturating_sub(2).min(b.breite - 1);
                for (c, v) in sum.iter_mut().enumerate() {
                    *v += weight * b.rgb[y * b.breite + xx][c] as f64;
                }
            }
            *pixel = sum.map(|v| (v / 16.0) as f32);
        }
    });
    let rgb = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let mut sum = [0.0_f64; 3];
            for (j, weight) in k.iter().enumerate() {
                let yy = (2 * y + j).saturating_sub(2).min(b.hoehe - 1);
                for (c, v) in sum.iter_mut().enumerate() {
                    *v += weight * temp[yy * w + x][c] as f64;
                }
            }
            sum.map(|v| (v / 16.0) as f32)
        })
        .collect();
    Bild {
        breite: w,
        hoehe: h,
        rgb,
    }
}
/// Binomialexpansion mit fester globaler Phase. Gerade Positionen tragen
/// [1,6,1]/8, ungerade [1,1]/2; konstante Felder bleiben konstant.
pub fn expand(b: &Bild, x: usize, y: usize) -> [f32; 3] {
    let weights = |v: usize| {
        if v.is_multiple_of(2) {
            [
                (v as isize / 2 - 1, 0.125),
                (v as isize / 2, 0.75),
                (v as isize / 2 + 1, 0.125),
            ]
        } else {
            [(v as isize / 2, 0.5), (v as isize / 2 + 1, 0.5), (0, 0.0)]
        }
    };
    let mut sum = [0.0_f64; 3];
    for (yy, wy) in weights(y) {
        if wy == 0.0 {
            continue;
        }
        for (xx, wx) in weights(x) {
            if wx == 0.0 {
                continue;
            }
            let i = yy.clamp(0, b.hoehe as isize - 1) as usize * b.breite
                + xx.clamp(0, b.breite as isize - 1) as usize;
            for (c, v) in sum.iter_mut().enumerate() {
                *v += wx * wy * b.rgb[i][c] as f64;
            }
        }
    }
    sum.map(|v| v as f32)
}
#[derive(Debug, Clone)]
pub struct Ebene {
    pub pfad: PathBuf,
    pub breite: usize,
    pub hoehe: usize,
}
impl Ebene {
    pub fn schreiben(path: &Path, b: &Bild) -> Result<Self, StaplerFehler> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
        let mut buffer = Vec::with_capacity(b.breite * 12);
        for row in b.rgb.chunks(b.breite) {
            als_bytes(row, &mut buffer);
            f.write_all(&buffer)?;
        }
        Ok(Self {
            pfad: path.into(),
            breite: b.breite,
            hoehe: b.hoehe,
        })
    }
    pub fn lesen(&self) -> Result<Bild, StaplerFehler> {
        let mut bytes = Vec::new();
        File::open(&self.pfad)?.read_to_end(&mut bytes)?;
        Ok(Bild {
            breite: self.breite,
            hoehe: self.hoehe,
            rgb: dekodieren(&bytes)?,
        })
    }
    /// Nur benötigtes Rechteck, unabhängig geöffnete Datei pro Rayon-Auftrag.
    pub fn fenster(&self, x: usize, y: usize, w: usize, h: usize) -> Result<Bild, StaplerFehler> {
        let f = File::open(&self.pfad)?;
        let mut bytes = vec![0; w * 12];
        let mut rgb = Vec::with_capacity(w * h);
        for yy in y..y + h {
            f.read_exact_at(&mut bytes, ((yy * self.breite + x) * 12) as u64)?;
            rgb.extend(dekodieren(&bytes)?);
        }
        Ok(Bild {
            breite: w,
            hoehe: h,
            rgb,
        })
    }
}
/// Dateiform einer Ebene: je Pixel drei f32, Little Endian. Einzige Serialisierung,
/// damit Datei und Prüfsumme des Entwicklungscaches dieselben Bytes sehen.
pub(crate) fn als_bytes(pixel: &[[f32; 3]], aus: &mut Vec<u8>) {
    aus.resize(pixel.len() * 12, 0);
    for (p, bytes) in pixel.iter().zip(aus.as_chunks_mut::<12>().0) {
        for (c, ziel) in p.iter().zip(bytes.as_chunks_mut::<4>().0) {
            ziel.copy_from_slice(&c.to_le_bytes());
        }
    }
}
pub(crate) fn dekodieren(bytes: &[u8]) -> Result<Vec<[f32; 3]>, StaplerFehler> {
    if !bytes.len().is_multiple_of(12) {
        return Err(crate::profil::fehler("Beschädigte Pyramidenebene"));
    }
    Ok(bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|p| {
            std::array::from_fn(|c| {
                let i = c * 4;
                f32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]])
            })
        })
        .collect())
}
pub fn speichern(mut b: Bild, arbeit: &Path, index: usize) -> Result<Vec<Ebene>, StaplerFehler> {
    b.pruefen()?;
    let mut levels = Vec::new();
    loop {
        let path = arbeit.join(format!("p-{index:04}-{:02}.f32", levels.len()));
        if b.breite.max(b.hoehe) <= 8 {
            levels.push(Ebene::schreiben(&path, &b)?);
            break;
        }
        let next = halb(&b);
        b.rgb
            .par_chunks_mut(b.breite)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, pixel) in row.iter_mut().enumerate() {
                    let up = expand(&next, x, y);
                    for (c, v) in pixel.iter_mut().enumerate() {
                        *v -= up[c];
                    }
                }
            });
        levels.push(Ebene::schreiben(&path, &b)?);
        b = next;
    }
    Ok(levels)
}
