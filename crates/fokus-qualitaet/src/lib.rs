//! Gerätefreie Qualitätsindikatoren. Alle Intensitäten liegen in 0..1 des
//! dekodierten Farbraums; keine Aussage über optische Auflösung oder RAW-Reserven.
use image::{GrayImage, Luma, RgbImage, Rgba, RgbaImage};
use serde::Serialize;

pub type Messbild = image::ImageBuffer<Rgba<u16>, Vec<u16>>;

pub type Ergebnis<T> = Result<T, String>;

#[derive(Clone, Debug, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Parameter {
    /// Kacheln entlang der längeren Bildseite, unabhängig vom Sensor.
    pub raster: u32,
    pub erreicht: f64,
    pub halo_toleranz: f32,
    pub kanten_schwelle: f32,
    /// Außenband in Bildpixeln (Chebyshev-Abstand).
    pub saum_radius: u32,
    /// Abstand vom gemessenen Randhintergrund, nicht von absolutem Schwarz.
    pub motiv_abstand: f32,
    pub motiv_kachel_minimum: f64,
    pub motiv_pixel_faktor: f32,
    pub masken_filter_relativ: f64,
    pub struktur_minimum: f64,
    pub vertrauen_minimum: f64,
    pub komponenten_anteil: f64,
    pub heller_hintergrund: bool,
    /// Prüfstand: echte sRGB-Kennlinie statt der Rec.709-Kennlinie.
    pub pruefmetrik_srgb: bool,
}
impl Default for Parameter {
    fn default() -> Self {
        Self {
            raster: 48,
            erreicht: 0.9,
            halo_toleranz: 0.02,
            kanten_schwelle: 0.06,
            saum_radius: 40,
            motiv_abstand: 0.035,
            motiv_kachel_minimum: 0.10,
            motiv_pixel_faktor: 0.5,
            masken_filter_relativ: 1.0 / 3000.0,
            struktur_minimum: 0.00002,
            vertrauen_minimum: 0.02,
            komponenten_anteil: 0.02,
            heller_hintergrund: false,
            pruefmetrik_srgb: false,
        }
    }
}
impl Parameter {
    pub fn pruefen(&self) -> Ergebnis<()> {
        if self.saum_radius > 1000
            || !(2..=512).contains(&self.raster)
            || !self.erreicht.is_finite()
            || !(0.0..=1.0).contains(&self.erreicht)
            || [
                self.halo_toleranz,
                self.kanten_schwelle,
                self.motiv_abstand,
                self.motiv_pixel_faktor,
            ]
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || [
                self.struktur_minimum,
                self.vertrauen_minimum,
                self.komponenten_anteil,
                self.motiv_kachel_minimum,
                self.masken_filter_relativ,
            ]
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err("Ungültige Qualitätsparameter".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Raster {
    pub breite: u32,
    pub hoehe: u32,
    pub schritt: u32,
    pub spalten: u32,
    pub zeilen: u32,
}
impl Raster {
    pub fn neu(breite: u32, hoehe: u32, anzahl: u32) -> Ergebnis<Self> {
        if breite < 3 || hoehe < 3 || !(2..=512).contains(&anzahl) {
            return Err("Bild mindestens 3 × 3, Raster 2..512 erforderlich".into());
        }
        let schritt = breite.max(hoehe).div_ceil(anzahl).max(3);
        Ok(Self {
            breite,
            hoehe,
            schritt,
            spalten: breite.div_ceil(schritt),
            zeilen: hoehe.div_ceil(schritt),
        })
    }
    pub fn index(&self, x: u32, y: u32) -> usize {
        ((y / self.schritt) * self.spalten + x / self.schritt) as usize
    }
    pub fn len(&self) -> usize {
        (self.spalten * self.zeilen) as usize
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn rechteck(&self, k: usize) -> [u32; 4] {
        let x = k as u32 % self.spalten * self.schritt;
        let y = k as u32 / self.spalten * self.schritt;
        [
            x,
            y,
            self.schritt.min(self.breite - x),
            self.schritt.min(self.hoehe - y),
        ]
    }
}

pub fn luminanz(bild: &Messbild) -> Vec<f32> {
    bild.pixels()
        .map(|p| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 65535.0)
        .collect()
}

fn laplace(g: &[f32], i: usize, w: usize) -> f32 {
    g[i - 1] + g[i + 1] + g[i - w] + g[i + w] - 4.0 * g[i]
}
fn innen_gueltig(v: &[bool], i: usize, w: usize) -> bool {
    v[i] && v[i - 1] && v[i + 1] && v[i - w] && v[i + w]
}
fn energien(r: &Raster, g: &[f32], valid: &[bool]) -> Vec<f64> {
    let mut sum = vec![0.0; r.len()];
    let mut n = vec![0u64; r.len()];
    let w = r.breite as usize;
    for y in 1..r.hoehe - 1 {
        for x in 1..r.breite - 1 {
            let i = (y * r.breite + x) as usize;
            if innen_gueltig(valid, i, w) {
                let k = r.index(x, y);
                sum[k] += f64::from(laplace(g, i, w)).powi(2);
                n[k] += 1;
            }
        }
    }
    sum.iter_mut()
        .zip(n)
        .for_each(|(s, n)| *s /= n.max(1) as f64);
    sum
}

/// Streaming-Referenz: keine ganze Reihe im Speicher. Quellbilder müssen vorab
/// geometrisch registriert sein, gleiche Entwicklung und Abmessungen haben.
pub struct Quellen {
    pub raster: Raster,
    pub maximum: Vec<f64>,
    pub zweites: Vec<f64>,
    pub gewinner: Vec<usize>,
    pub minimum_pixel: Vec<f32>,
    pub maximum_pixel: Vec<f32>,
    pub gueltig: Vec<bool>,
    pub anzahl: usize,
    /// Luminanz der lokal energiereichsten Quelle; keine neue Fusion als Ergebnis.
    pub scharf_pixel: Vec<f32>,
    pub scharf_std: Vec<f64>,
}
impl Quellen {
    pub fn neu(raster: Raster) -> Self {
        let n = (raster.breite as usize) * (raster.hoehe as usize);
        Self {
            scharf_pixel: vec![0.0; n],
            scharf_std: vec![0.0; raster.len()],
            maximum: vec![0.0; raster.len()],
            zweites: vec![0.0; raster.len()],
            gewinner: vec![0; raster.len()],
            minimum_pixel: vec![1.0; n],
            maximum_pixel: vec![0.0; n],
            gueltig: vec![true; n],
            anzahl: 0,
            raster,
        }
    }
    pub fn hinzufuegen(&mut self, bild: &Messbild) -> Ergebnis<()> {
        if bild.dimensions() != (self.raster.breite, self.raster.hoehe) {
            return Err("Quellgrößen stimmen nicht überein".into());
        }
        let g = luminanz(bild);
        let v: Vec<_> = bild.pixels().map(|p| p[3] == 65535).collect();
        let energie = energien(&self.raster, &g, &v);
        for (k, e) in energie.into_iter().enumerate() {
            if self.anzahl == 0 || e > self.maximum[k] {
                let [x, y, w, h] = self.raster.rechteck(k);
                let mut sum = 0.0;
                let mut quad = 0.0;
                for yy in y..y + h {
                    for xx in x..x + w {
                        let i = (yy * self.raster.breite + xx) as usize;
                        self.scharf_pixel[i] = g[i];
                        sum += f64::from(g[i]);
                        quad += f64::from(g[i]).powi(2);
                    }
                }
                let n = f64::from(w * h);
                self.scharf_std[k] = (quad / n - (sum / n).powi(2)).max(0.0).sqrt();
                self.zweites[k] = self.maximum[k];
                self.maximum[k] = e;
                self.gewinner[k] = self.anzahl;
            } else {
                self.zweites[k] = self.zweites[k].max(e);
            }
        }
        for (i, &g) in g.iter().enumerate() {
            self.gueltig[i] &= v[i];
            self.minimum_pixel[i] = self.minimum_pixel[i].min(g);
            self.maximum_pixel[i] = self.maximum_pixel[i].max(g);
        }
        self.anzahl += 1;
        Ok(())
    }
    pub fn vertrauen(&self, k: usize) -> f64 {
        (self.maximum[k] - self.zweites[k]) / self.maximum[k].max(1e-20)
    }
}

/// Austauschbare Maskierung: externer Alphakanal oder gesamtes gültiges Bild
/// umgehen das Hintergrundmodell vollständig.
pub enum Maskierung<'a> {
    Hintergrund,
    Vollbild,
    Extern(&'a GrayImage),
}

fn bildrahmen(bild: &Messbild) -> Option<[u32; 4]> {
    let mut links = bild.width();
    let mut rechts = 0;
    let mut oben = bild.height();
    let mut unten = 0;
    for (x, y, pixel) in bild.enumerate_pixels() {
        if pixel[3] == 65535 {
            links = links.min(x);
            rechts = rechts.max(x);
            oben = oben.min(y);
            unten = unten.max(y);
        }
    }
    (links <= rechts && oben <= unten).then(|| [links, oben, rechts - links + 1, unten - oben + 1])
}
// Separierbarer Mittelwert allein für die Maske; Energie/Halo bleiben ungeglättet.
fn quadratmittel(g: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 {
        return g.to_vec();
    }
    let mut tmp = vec![0.0; g.len()];
    let mut out = tmp.clone();
    let mut prefix = vec![0.0f64; w.max(h) + 1];
    for y in 0..h {
        prefix[0] = 0.0;
        for x in 0..w {
            prefix[x + 1] = prefix[x] + f64::from(g[y * w + x]);
        }
        for x in 0..w {
            let lo = x.saturating_sub(radius);
            let hi = (x + radius + 1).min(w);
            tmp[y * w + x] = ((prefix[hi] - prefix[lo]) / (hi - lo) as f64) as f32;
        }
    }
    for x in 0..w {
        prefix[0] = 0.0;
        for y in 0..h {
            prefix[y + 1] = prefix[y] + f64::from(tmp[y * w + x]);
        }
        for y in 0..h {
            let lo = y.saturating_sub(radius);
            let hi = (y + radius + 1).min(h);
            out[y * w + x] = ((prefix[hi] - prefix[lo]) / (hi - lo) as f64) as f32;
        }
    }
    out
}
fn rand_median(g: &[f32], r: &Raster, bild: &Messbild) -> f32 {
    let Some([x0, y0, w, h]) = bildrahmen(bild) else {
        return 0.0;
    };
    let mut rand = Vec::new();
    let b = (w.min(h) / 50).max(1);
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            if (x < x0 + b || y < y0 + b || x >= x0 + w - b || y >= y0 + h - b)
                && bild.get_pixel(x, y)[3] == 65535
            {
                rand.push(g[(y * r.breite + x) as usize]);
            }
        }
    }
    rand.sort_unstable_by(f32::total_cmp);
    rand.get(rand.len() / 2).copied().unwrap_or(0.0)
}

// Schließen mit einem 3×3-Element auf dem relativen Kachelraster.
fn morph(m: &[bool], w: usize, h: usize, dilatieren: bool) -> Vec<bool> {
    (0..m.len())
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let mut wert = !dilatieren;
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    if dilatieren {
                        wert |= m[yy * w + xx];
                    } else {
                        wert &= m[yy * w + xx];
                    }
                }
            }
            wert
        })
        .collect()
}
fn komponenten(m: &mut [bool], w: usize, h: usize, anteil: f64) {
    let mut gesehen = vec![false; m.len()];
    let mut teile = Vec::new();
    for start in 0..m.len() {
        if !m[start] || gesehen[start] {
            continue;
        }
        let mut q = vec![start];
        gesehen[start] = true;
        let mut cursor = 0;
        while cursor < q.len() {
            let i = q[cursor];
            cursor += 1;
            let (x, y) = (i % w, i / w);
            for (xx, yy) in [
                (x.saturating_sub(1), y),
                ((x + 1).min(w - 1), y),
                (x, y.saturating_sub(1)),
                (x, (y + 1).min(h - 1)),
            ] {
                let j = yy * w + xx;
                if m[j] && !gesehen[j] {
                    gesehen[j] = true;
                    q.push(j);
                }
            }
        }
        teile.push(q);
    }
    let limit = teile.iter().map(Vec::len).max().unwrap_or(0) as f64 * anteil;
    for teil in teile {
        if (teil.len() as f64) < limit {
            for i in teil {
                m[i] = false;
            }
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Kennzahlen {
    pub schaerfe_erreicht_prozent: Option<f64>,
    pub median_verhaeltnis: Option<f64>,
    pub motivkacheln: usize,
    pub saum_band_pixel: usize,
    pub saum_promille: Option<f64>,
    pub saum_ueberschuss_mittel: Option<f64>,
    pub hintergrund_kacheln: usize,
    pub hintergrund_median_verhaeltnis: Option<f64>,
    pub halo_promille: Option<f64>,
    pub halo_tiefensprung_promille: Option<f64>,
    pub motiv_prozent: f64,
    pub motiv_messbar_prozent: Option<f64>,
    /// Anteil der jeweiligen vollständigen Bildkante, Reihenfolge O/U/L/R.
    pub randkontakt_prozent: [f64; 4],
    pub messrahmen: [u32; 4],
    pub gueltig_prozent: f64,
    pub hintergrund_rgb: Option<[f64; 3]>,
    pub hintergrund_rgb_std: Option<[f64; 3]>,
    /// Hochpass-RMS / sqrt(20): bei weißem Rauschen Schätzer für dessen Sigma.
    pub hintergrund_rauschen: Option<f64>,
    pub hintergrund_pixel: usize,
    pub rand_hintergrund: f32,
}
pub struct Auswertung {
    pub zahlen: Kennzahlen,
    pub maske: RgbaImage,
    pub schaerfe: RgbImage,
    pub halo: RgbImage,
    pub saum: RgbImage,
    pub quellmaske: GrayImage,
    /// Explizite Vollbild-/externe Maske hat bei der Ausschnittwahl Vorrang.
    pub motiv_vorgegeben: bool,
    pub vertrauen: GrayImage,
    pub verhaeltnisse: Vec<Option<f64>>,
    pub motivkacheln: Vec<bool>,
    pub tiefensprung: Vec<f64>,
}

/// Motivsegmentierung eines fertigen Stapels ohne Quellvergleich.
/// Struktur stammt nur aus diesem Bild; keine Aussage über Stapelqualität.
pub fn motivmaske(stapel: &Messbild, p: &Parameter) -> Ergebnis<GrayImage> {
    p.pruefen()?;
    let mut q = Quellen::neu(Raster::neu(stapel.width(), stapel.height(), p.raster)?);
    q.hinzufuegen(stapel)?;
    let (motiv, _) = motiv_pixel(&q, stapel, p, &Maskierung::Hintergrund);
    GrayImage::from_raw(
        stapel.width(),
        stapel.height(),
        motiv.into_iter().map(|v| if v { 255 } else { 0 }).collect(),
    )
    .ok_or("Maskenraster ungültig".into())
}

fn motiv_pixel(
    q: &Quellen,
    stapel: &Messbild,
    p: &Parameter,
    modus: &Maskierung<'_>,
) -> (Vec<bool>, f32) {
    let r = &q.raster;
    let g = luminanz(stapel);
    let stapel_gueltig: Vec<_> = stapel.pixels().map(|p| p[3] == 65535).collect();
    let maskengrau = quadratmittel(
        &g,
        r.breite as usize,
        r.hoehe as usize,
        (r.breite.max(r.hoehe) as f64 * p.masken_filter_relativ).round() as usize,
    );
    let bg = rand_median(&maskengrau, r, stapel);
    let mut grob = vec![false; r.len()];
    let mut stimmen = vec![0usize; r.len()];
    for (i, &v) in maskengrau.iter().enumerate() {
        let k = r.index(i as u32 % r.breite, i as u32 / r.breite);
        let abstand = if p.heller_hintergrund { bg - v } else { v - bg };
        if stapel_gueltig[i]
            && abstand > p.motiv_abstand
            && (q.maximum[k] >= p.struktur_minimum || q.vertrauen(k) >= p.vertrauen_minimum)
        {
            stimmen[k] += 1;
        }
    }
    for (k, wert) in grob.iter_mut().enumerate() {
        let [_, _, w, h] = r.rechteck(k);
        *wert = stimmen[k] as f64 >= (w * h) as f64 * p.motiv_kachel_minimum;
    }
    grob = morph(
        &morph(&grob, r.spalten as usize, r.zeilen as usize, true),
        r.spalten as usize,
        r.zeilen as usize,
        false,
    );
    komponenten(
        &mut grob,
        r.spalten as usize,
        r.zeilen as usize,
        p.komponenten_anteil,
    );
    let mut motiv: Vec<_> = (0..g.len())
        .map(|i| {
            stapel_gueltig[i]
                && match modus {
                    Maskierung::Vollbild => true,
                    Maskierung::Extern(m) => m.as_raw()[i] >= 128,
                    Maskierung::Hintergrund => {
                        let k = r.index(i as u32 % r.breite, i as u32 / r.breite);
                        let abstand = if p.heller_hintergrund {
                            bg - maskengrau[i]
                        } else {
                            maskengrau[i] - bg
                        };
                        grob[k] && abstand > p.motiv_abstand * p.motiv_pixel_faktor
                    }
                }
        })
        .collect();
    if matches!(modus, Maskierung::Hintergrund) {
        let radius = (r.breite.max(r.hoehe) / 2000).max(1) as usize;
        let erweitert = dilatieren(&motiv, r.breite as usize, r.hoehe as usize, radius);
        let negativ: Vec<_> = erweitert.iter().map(|v| !v).collect();
        let loecher = dilatieren(&negativ, r.breite as usize, r.hoehe as usize, radius);
        for i in 0..motiv.len() {
            motiv[i] = !loecher[i] && stapel_gueltig[i];
        }
        komponenten(
            &mut motiv,
            r.breite as usize,
            r.hoehe as usize,
            p.komponenten_anteil,
        );
    }
    (motiv, bg)
}

pub fn auswerten(
    q: &Quellen,
    stapel: &Messbild,
    tiefe: Option<&GrayImage>,
    p: &Parameter,
    modus: Maskierung<'_>,
) -> Ergebnis<Auswertung> {
    p.pruefen()?;
    let r = &q.raster;
    if q.anzahl < 2
        || stapel.dimensions() != (r.breite, r.hoehe)
        || tiefe.is_some_and(|d| d.dimensions() != stapel.dimensions())
    {
        return Err(
            "Mindestens zwei registrierte Quellen; gleiche Bild-/Tiefenkartengrößen erforderlich"
                .into(),
        );
    }
    if let Maskierung::Extern(m) = &modus {
        if m.dimensions() != stapel.dimensions() {
            return Err("Externe Maske hat falsche Größe".into());
        }
    }
    let g = luminanz(stapel);
    let valid: Vec<_> = q
        .gueltig
        .iter()
        .zip(stapel.pixels())
        .map(|(&v, p)| v && p[3] == 65535)
        .collect();
    let energie = energien(r, &g, &valid);
    let (motiv, bg) = motiv_pixel(q, stapel, p, &modus);
    let mut zaehler = vec![0usize; r.len()];
    let mut gueltige = vec![0usize; r.len()];
    for (i, &v) in motiv.iter().enumerate() {
        let k = r.index(i as u32 % r.breite, i as u32 / r.breite);
        zaehler[k] += usize::from(v);
        gueltige[k] += usize::from(valid[i]);
    }
    let motivkacheln: Vec<_> = (0..r.len())
        .map(|k| {
            let [_, _, w, h] = r.rechteck(k);
            zaehler[k] * 2 >= (w * h) as usize
                && gueltige[k] == (w * h) as usize
                && q.maximum[k] > p.struktur_minimum
        })
        .collect();
    let verhaeltnisse: Vec<_> = (0..r.len())
        .map(|k| motivkacheln[k].then(|| energie[k] / q.maximum[k]))
        .collect();
    let mut werte: Vec<_> = verhaeltnisse.iter().flatten().copied().collect();
    werte.sort_unstable_by(f64::total_cmp);
    let n = werte.len();
    let median = if n == 0 {
        None
    } else {
        Some((werte[(n - 1) / 2] + werte[n / 2]) / 2.0)
    };
    let mut tiefensprung = vec![0.0f64; r.len()];
    // Ohne externe Karte: Sprünge des schärfsten Quellindex, keine metrische Tiefe.
    for (k, sprung) in tiefensprung.iter_mut().enumerate() {
        let [x, y, w, h] = r.rechteck(k);
        let mut lo = 1.0f64;
        let mut hi = 0.0f64;
        for yy in y..y + h {
            for xx in x..x + w {
                let d = tiefe.map_or(q.gewinner[k] as f64 / (q.anzahl - 1) as f64, |d| {
                    d.get_pixel(xx, yy)[0] as f64 / 255.0
                });
                lo = lo.min(d);
                hi = hi.max(d);
            }
        }
        if tiefe.is_none() {
            let tx = k as u32 % r.spalten;
            let ty = k as u32 / r.spalten;
            for (xx, yy) in [
                (tx.saturating_sub(1), ty),
                ((tx + 1).min(r.spalten - 1), ty),
                (tx, ty.saturating_sub(1)),
                (tx, (ty + 1).min(r.zeilen - 1)),
            ] {
                let d = q.gewinner[(yy * r.spalten + xx) as usize] as f64 / (q.anzahl - 1) as f64;
                lo = lo.min(d);
                hi = hi.max(d);
            }
        }
        *sprung = hi - lo;
    }
    let mut maske = RgbaImage::new(r.breite, r.hoehe);
    let mut schaerfe = RgbImage::new(r.breite, r.hoehe);
    let mut halo = RgbImage::new(r.breite, r.hoehe);
    let mut vertrauen = GrayImage::new(r.spalten, r.zeilen);
    for k in 0..r.len() {
        vertrauen.put_pixel(
            k as u32 % r.spalten,
            k as u32 / r.spalten,
            Luma([(q.vertrauen(k) * 255.0) as u8]),
        );
    }
    let mut halo_n = 0;
    let mut halo_t = 0;
    let w = r.breite as usize;
    let radius = (r.breite.max(r.hoehe) / 1000).max(1) as usize;
    let mut kanten = vec![false; g.len()];
    for y in 1..r.hoehe - 1 {
        for x in 1..r.breite - 1 {
            let i = (y * r.breite + x) as usize;
            kanten[i] =
                (g[i - 1] - g[i + 1]).abs().max((g[i - w] - g[i + w]).abs()) > p.kanten_schwelle;
        }
    }
    // Kantenband über separierbare gleitende Fenster, linear in der Pixelzahl.
    let band = dilatieren(&kanten, w, r.hoehe as usize, radius);
    // Gemeinsame, allein aus Quellen abgeleitete Kontur: je Kachel die Quelle
    // mit maximaler Laplace-Energie. Keine Kontur aus dem zu prüfenden Stapel.
    let quellbild = Messbild::from_fn(r.breite, r.hoehe, |x, y| {
        let i = (y * r.breite + x) as usize;
        let v = (q.scharf_pixel[i] * 65535.0).round() as u16;
        Rgba([v, v, v, if q.gueltig[i] { 65535 } else { 0 }])
    });
    let (mut quellmotiv, quell_bg) = motiv_pixel(q, &quellbild, p, &Maskierung::Hintergrund);
    let quellgrau = quadratmittel(&q.scharf_pixel, w, r.hoehe as usize, 2);
    let stapelgrau = quadratmittel(&g, w, r.hoehe as usize, 2);
    // Flache, leicht angehobene Hintergrundflächen können die reine
    // Helligkeitsmaske überlisten. Nahe am Hintergrund verlangen wir deshalb
    // Quellenkontrast; helle, glatte Motivteile bleiben möglich.
    let richtung = if p.heller_hintergrund { -1.0 } else { 1.0 };
    for (i, m) in quellmotiv.iter_mut().enumerate() {
        let k = r.index(i as u32 % r.breite, i as u32 / r.breite);
        if q.scharf_std[k] <= f64::from(p.motiv_abstand)
            && richtung * (quellgrau[i] - quell_bg) <= 2.0 * p.motiv_abstand
        {
            *m = false;
        }
    }
    let aussen = dilatieren(&quellmotiv, w, r.hoehe as usize, p.saum_radius as usize);
    let quellmaske = GrayImage::from_fn(r.breite, r.hoehe, |x, y| {
        Luma([if quellmotiv[(y * r.breite + x) as usize] {
            255
        } else {
            0
        }])
    });
    let mut saum = RgbImage::new(r.breite, r.hoehe);
    let mut saum_band = 0;
    let mut saum_n = 0;
    let mut saum_sum = 0.0;
    // Gleicher Nenner für alle Stapel. 5×5-Mittel dämpft einzelne Rauschpixel.
    for i in 0..g.len() {
        if valid[i]
            && !quellmotiv[i]
            && aussen[i]
            && richtung * (quellgrau[i] - quell_bg) <= p.motiv_abstand * p.motiv_pixel_faktor
        {
            saum_band += 1;
            let u = (richtung * (stapelgrau[i] - quellgrau[i])).max(0.0);
            saum_sum += f64::from(u);
            if u > p.halo_toleranz
                && richtung * (stapelgrau[i] - quell_bg) > p.motiv_abstand * p.motiv_pixel_faktor
            {
                saum_n += 1;
                saum.put_pixel(
                    i as u32 % r.breite,
                    i as u32 / r.breite,
                    image::Rgb([0, 220, 255]),
                );
            }
        }
    }
    let motiv_n = motiv.iter().filter(|&&v| v).count();
    let motiv_messbar = motiv.iter().zip(&valid).filter(|(m, v)| **m && **v).count();
    let mut sum = [0.0; 3];
    let mut quad = [0.0; 3];
    let mut bg_n = 0;
    let mut rauschen = 0.0;
    let mut rausch_n = 0;
    // Abstand vom Motiv schützt die Hintergrundstatistik vor unscharfen Säumen.
    let schutz = dilatieren(&motiv, w, r.hoehe as usize, (r.schritt / 2).max(1) as usize);
    for (i, pixel) in stapel.pixels().enumerate() {
        let (x, y) = (i as u32 % r.breite, i as u32 / r.breite);
        let k = r.index(x, y);
        maske.put_pixel(
            x,
            y,
            Rgba([
                (pixel[0] / 257) as u8,
                (pixel[1] / 257) as u8,
                (pixel[2] / 257) as u8,
                if motiv[i] { 255 } else { 0 },
            ]),
        );
        let farbe = verhaeltnisse[k].map_or([60, 60, 60], |v| {
            [
                (255.0 * (1.0 - v.min(1.0))) as u8,
                (255.0 * v.min(1.0)) as u8,
                if v > 1.2 { 180 } else { 0 },
            ]
        });
        schaerfe.put_pixel(x, y, image::Rgb(if valid[i] { farbe } else { [0, 0, 0] }));
        if valid[i]
            && schutz[i]
            && band[i]
            && (g[i] < q.minimum_pixel[i] - p.halo_toleranz
                || g[i] > q.maximum_pixel[i] + p.halo_toleranz)
        {
            halo_n += 1;
            let sprung = tiefensprung[k] >= 0.15;
            halo_t += usize::from(sprung);
            halo.put_pixel(
                x,
                y,
                image::Rgb(if sprung { [255, 0, 255] } else { [255, 80, 0] }),
            );
        }
        if valid[i] && !schutz[i] {
            bg_n += 1;
            for c in 0..3 {
                let v = pixel[c] as f64 / 65535.0;
                sum[c] += v;
                quad[c] += v * v;
            }
            if x > 0
                && y > 0
                && x + 1 < r.breite
                && y + 1 < r.hoehe
                && innen_gueltig(&valid, i, w)
                && !schutz[i - 1]
                && !schutz[i + 1]
                && !schutz[i - w]
                && !schutz[i + w]
            {
                rauschen += f64::from(laplace(&g, i, w)).powi(2);
                rausch_n += 1;
            }
        }
    }
    let quellschutz = dilatieren(
        &quellmotiv,
        w,
        r.hoehe as usize,
        (r.schritt / 2).max(1) as usize,
    );
    let mut bg_verhaeltnisse = Vec::new();
    for (k, &stapelenergie) in energie.iter().enumerate() {
        let [x, y, b, h] = r.rechteck(k);
        let flach = q.scharf_std[k] <= f64::from(p.motiv_abstand)
            && q.maximum[k] > 1e-20
            && (y..y + h).all(|yy| {
                (x..x + b).all(|xx| {
                    let i = (yy * r.breite + xx) as usize;
                    valid[i] && !schutz[i] && !quellschutz[i]
                })
            });
        if flach {
            bg_verhaeltnisse.push(stapelenergie / q.maximum[k]);
        }
    }
    bg_verhaeltnisse.sort_unstable_by(f64::total_cmp);
    let bg_k = bg_verhaeltnisse.len();
    let bg_median =
        (bg_k > 0).then(|| (bg_verhaeltnisse[(bg_k - 1) / 2] + bg_verhaeltnisse[bg_k / 2]) / 2.0);
    let kontakt = |indices: Vec<usize>| {
        100.0 * indices.iter().filter(|&&i| motiv[i]).count() as f64 / indices.len() as f64
    };
    let mut links = r.breite;
    let mut rechts = 0;
    let mut oben = r.hoehe;
    let mut unten = 0;
    for (x, y, pixel) in stapel.enumerate_pixels() {
        if pixel[3] == 65535 {
            links = links.min(x);
            rechts = rechts.max(x);
            oben = oben.min(y);
            unten = unten.max(y);
        }
    }
    let (messrahmen, randkontakt_prozent) = if links <= rechts && oben <= unten {
        (
            [links, oben, rechts - links + 1, unten - oben + 1],
            [
                kontakt(
                    (links..=rechts)
                        .map(|x| (oben * r.breite + x) as usize)
                        .collect(),
                ),
                kontakt(
                    (links..=rechts)
                        .map(|x| (unten * r.breite + x) as usize)
                        .collect(),
                ),
                kontakt(
                    (oben..=unten)
                        .map(|y| (y * r.breite + links) as usize)
                        .collect(),
                ),
                kontakt(
                    (oben..=unten)
                        .map(|y| (y * r.breite + rechts) as usize)
                        .collect(),
                ),
            ],
        )
    } else {
        ([0; 4], [0.0; 4])
    };
    let mittel = sum.map(|s| s / bg_n.max(1) as f64);
    Ok(Auswertung {
        zahlen: Kennzahlen {
            schaerfe_erreicht_prozent: (n > 0).then(|| {
                100.0 * werte.iter().filter(|&&v| v >= p.erreicht).count() as f64 / n as f64
            }),
            median_verhaeltnis: median,
            motivkacheln: n,
            saum_band_pixel: saum_band,
            saum_promille: (saum_band > 0).then(|| 1000.0 * saum_n as f64 / saum_band as f64),
            saum_ueberschuss_mittel: (saum_band > 0).then(|| saum_sum / saum_band as f64),
            hintergrund_kacheln: bg_k,
            hintergrund_median_verhaeltnis: bg_median,
            halo_promille: (motiv_messbar > 0)
                .then(|| 1000.0 * halo_n as f64 / motiv_messbar as f64),
            halo_tiefensprung_promille: (motiv_messbar > 0)
                .then(|| 1000.0 * halo_t as f64 / motiv_messbar as f64),
            motiv_prozent: 100.0 * motiv_n as f64 / g.len() as f64,
            motiv_messbar_prozent: (motiv_n > 0)
                .then(|| 100.0 * motiv_messbar as f64 / motiv_n as f64),
            randkontakt_prozent,
            messrahmen,
            gueltig_prozent: 100.0 * valid.iter().filter(|&&v| v).count() as f64 / g.len() as f64,
            hintergrund_rgb: (bg_n > 0).then_some(mittel),
            hintergrund_rgb_std: (bg_n > 0).then(|| {
                std::array::from_fn(|c| {
                    (quad[c] / bg_n as f64 - mittel[c] * mittel[c])
                        .max(0.0)
                        .sqrt()
                })
            }),
            hintergrund_rauschen: (rausch_n > 0)
                .then(|| (rauschen / rausch_n as f64 / 20.0).sqrt()),
            hintergrund_pixel: bg_n,
            rand_hintergrund: bg,
        },
        maske,
        schaerfe,
        halo,
        saum,
        quellmaske,
        motiv_vorgegeben: !matches!(modus, Maskierung::Hintergrund),
        vertrauen,
        verhaeltnisse,
        motivkacheln,
        tiefensprung,
    })
}

fn dilatieren(m: &[bool], w: usize, h: usize, radius: usize) -> Vec<bool> {
    let mut tmp = vec![false; m.len()];
    let mut out = tmp.clone();
    let radius_x = radius.min(w);
    for y in 0..h {
        let mut sum = 0usize;
        for x in 0..w + radius_x.min(w) {
            if x < w {
                sum += usize::from(m[y * w + x]);
            }
            if x > 2 * radius_x {
                sum -= usize::from(m[y * w + x - 2 * radius_x - 1]);
            }
            if x >= radius_x && x - radius_x < w {
                tmp[y * w + x - radius_x] = sum > 0;
            }
        }
    }
    let radius_y = radius.min(h);
    for x in 0..w {
        let mut sum = 0usize;
        for y in 0..h + radius_y.min(h) {
            if y < h {
                sum += usize::from(tmp[y * w + x]);
            }
            if y > 2 * radius_y {
                sum -= usize::from(tmp[(y - 2 * radius_y - 1) * w + x]);
            }
            if y >= radius_y && y - radius_y < h {
                out[(y - radius_y) * w + x] = sum > 0;
            }
        }
    }
    out
}

/// Gemeinsame Fenster im erodierten Motivinneren. Kleine Bilder begrenzen die
/// 384-Pixel-Untergrenze durch die strengere Viertelkanten-Grenze.
pub fn ausschnitte(q: &Quellen, a: &Auswertung) -> Vec<(String, [u32; 4])> {
    ausschnitte_anzahl(q, a, 6)
}

pub fn ausschnitte_anzahl(q: &Quellen, a: &Auswertung, anzahl: usize) -> Vec<(String, [u32; 4])> {
    let r = &q.raster;
    let kante = (r.breite.min(r.hoehe) / 8)
        .max(384)
        .min(r.breite.min(r.hoehe) / 4);
    if kante == 0 || anzahl == 0 {
        return Vec::new();
    }
    let rand = (r.schritt / 8).max(2);
    let stride = r.breite as usize + 1;
    // Summenbilder: komplette Fensterprüfung statt einzelner Motiv-Mittelpunkte.
    let mut maske = vec![0u32; stride * (r.hoehe as usize + 1)];
    let mut quelle = vec![0u32; maske.len()];
    let mut halo = vec![0u32; maske.len()];
    for y in 0..r.hoehe {
        let mut m = 0;
        let mut h = 0;
        let mut qn = 0;
        for x in 0..r.breite {
            qn += u32::from(if a.motiv_vorgegeben {
                a.maske.get_pixel(x, y)[3] >= 128
            } else {
                a.quellmaske.get_pixel(x, y)[0] >= 128
            });
            m += u32::from(a.maske.get_pixel(x, y)[3] > 0);
            h += u32::from(a.halo.get_pixel(x, y).0.iter().any(|v| *v > 0));
            let i = (y as usize + 1) * stride + x as usize + 1;
            maske[i] = maske[i - stride] + m;
            halo[i] = halo[i - stride] + h;
            quelle[i] = quelle[i - stride] + qn;
        }
    }
    let summe = |v: &[u32], x: u32, y: u32, w: u32, h: u32| {
        let at = |x: u32, y: u32| u64::from(v[y as usize * stride + x as usize]);
        at(x + w, y + h) + at(x, y) - at(x + w, y) - at(x, y + h)
    };
    let mut kandidaten = Vec::new();
    for k in 0..r.len() {
        if !a.motivkacheln[k] {
            continue;
        }
        let tile = r.rechteck(k);
        let cx = tile[0] + tile[2] / 2;
        let cy = tile[1] + tile[3] / 2;
        let Some(x) = cx.checked_sub(kante / 2 + rand) else {
            continue;
        };
        let Some(y) = cy.checked_sub(kante / 2 + rand) else {
            continue;
        };
        let seite = kante + 2 * rand;
        // Abstand zum Bildrand; Rechteck-Erosion entfernt auch dünne Stiele.
        if x == 0 || y == 0 || x + seite >= r.breite || y + seite >= r.hoehe {
            continue;
        }
        if summe(&maske, x, y, seite, seite) != u64::from(seite) * u64::from(seite) {
            continue;
        }
        let rect = [x + rand, y + rand, kante, kante];
        if summe(&quelle, rect[0], rect[1], kante, kante) * 2 < u64::from(kante).pow(2) {
            continue;
        }
        let h = summe(&halo, rect[0], rect[1], kante, kante);
        kandidaten.push((rect, h, q.maximum[k], a.tiefensprung[k]));
    }
    let mut aus: Vec<(String, [u32; 4])> = Vec::new();
    // Halo zuerst reservieren, damit starke Detailwerte ihn nicht verdrängen.
    for typ in ["Halo", "Detail", "Tiefensprung"] {
        kandidaten.sort_by(|a, b| {
            match typ {
                "Halo" => b.1.cmp(&a.1),
                "Detail" => b.2.total_cmp(&a.2),
                _ => b.3.total_cmp(&a.3),
            }
            .then_with(|| a.0.cmp(&b.0))
        });
        let limit = if typ == "Halo" {
            1
        } else if typ == "Detail" {
            anzahl.saturating_sub(2).max(1)
        } else {
            anzahl
        };
        let mut n = 0;
        for (rect, h, _, t) in &kandidaten {
            if aus.len() >= anzahl {
                break;
            }
            if (typ == "Halo" && *h == 0) || (typ == "Tiefensprung" && *t == 0.0) {
                continue;
            }
            if aus
                .iter()
                .any(|(_, b)| b[0].abs_diff(rect[0]) < kante && b[1].abs_diff(rect[1]) < kante)
            {
                continue;
            }
            aus.push((typ.into(), *rect));
            n += 1;
            if n >= limit {
                break;
            }
        }
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;
    fn messbild(b: RgbaImage) -> Messbild {
        image::DynamicImage::ImageRgba8(b).to_rgba16()
    }
    fn bild(w: u32, h: u32, kontrast: u8) -> Messbild {
        messbild(RgbaImage::from_fn(w, h, |x, y| {
            let v = if (x / 2 + y / 2) % 2 == 0 {
                128 + kontrast
            } else {
                128 - kontrast
            };
            Rgba([v, v, v, 255])
        }))
    }
    fn quelle(b: &Messbild) -> Quellen {
        let mut q = Quellen::neu(Raster::neu(b.width(), b.height(), 8).unwrap());
        q.hinzufuegen(b).unwrap();
        q.hinzufuegen(b).unwrap();
        q
    }
    #[test]
    fn identisch_erreicht_alle_und_kontrastverlust_ist_energieverlust() {
        let b = bild(96, 64, 60);
        let q = quelle(&b);
        let p = Parameter::default();
        let a = auswerten(&q, &b, None, &p, Maskierung::Vollbild).unwrap();
        assert_eq!(a.zahlen.schaerfe_erreicht_prozent, Some(100.0));
        assert_eq!(a.zahlen.median_verhaeltnis, Some(1.0));
        assert_eq!(a.zahlen.halo_promille, Some(0.0));
        let schwach = bild(96, 64, 30);
        let a = auswerten(&q, &schwach, None, &p, Maskierung::Vollbild).unwrap();
        assert!((a.zahlen.median_verhaeltnis.unwrap() - 0.25).abs() < 1e-5);
        assert_eq!(a.zahlen.schaerfe_erreicht_prozent, Some(0.0));
    }
    #[test]
    fn ueberschwingen_nur_im_kantenband_und_mit_tiefensprung() {
        let b = messbild(RgbaImage::from_fn(96, 64, |x, _| {
            let v = if x < 48 { 60 } else { 180 };
            Rgba([v, v, v, 255])
        }));
        let q = quelle(&b);
        let mut s = b.clone();
        for y in 0..64 {
            s.put_pixel(48, y, Rgba([240 * 257, 240 * 257, 240 * 257, 65535]));
            s.put_pixel(70, y, Rgba([240 * 257, 240 * 257, 240 * 257, 65535]));
        }
        let d = GrayImage::from_fn(96, 64, |x, _| Luma([if x < 49 { 0 } else { 255 }]));
        let a = auswerten(
            &q,
            &s,
            Some(&d),
            &Parameter::default(),
            Maskierung::Vollbild,
        )
        .unwrap();
        assert!(a.zahlen.halo_promille.unwrap() > 0.0);
        assert!(a.zahlen.halo_tiefensprung_promille.unwrap() > 0.0);
        assert_eq!(a.halo.get_pixel(10, 10).0, [0, 0, 0]);
    }
    #[test]
    fn maskenmodell_hell_und_dunkel_und_externe_maske() {
        for hell in [false, true] {
            let b = messbild(RgbaImage::from_fn(128, 96, |x, y| {
                let v = if (40..88).contains(&x) && y < 70 {
                    if (x + y) % 2 == 0 {
                        90
                    } else {
                        160
                    }
                } else if hell {
                    240
                } else {
                    10
                };
                Rgba([v, v, v, 255])
            }));
            let q = quelle(&b);
            let p = Parameter {
                heller_hintergrund: hell,
                ..Parameter::default()
            };
            let a = auswerten(&q, &b, None, &p, Maskierung::Hintergrund).unwrap();
            assert!(a.zahlen.motiv_prozent > 10.0 && a.zahlen.motiv_prozent < 80.0);
            assert!(a.zahlen.randkontakt_prozent[0] > 0.0);
            assert_eq!(a.maske.get_pixel(0, 90)[3], 0);
            let m = GrayImage::from_fn(128, 96, |x, _| Luma([if x < 10 { 255 } else { 0 }]));
            let a = auswerten(&q, &b, None, &p, Maskierung::Extern(&m)).unwrap();
            assert!((a.zahlen.motiv_prozent - 100.0 * 10.0 / 128.0).abs() < 1e-9);
        }
    }
    #[test]
    fn farbstich_und_fehlendes_signal_werden_nicht_zu_guter_schaerfe() {
        let b = messbild(RgbaImage::from_pixel(30, 30, Rgba([30, 10, 40, 255])));
        let q = quelle(&b);
        let a = auswerten(&q, &b, None, &Parameter::default(), Maskierung::Hintergrund).unwrap();
        assert_eq!(a.zahlen.median_verhaeltnis, None);
        assert_eq!(a.zahlen.halo_promille, None);
        let rgb = a.zahlen.hintergrund_rgb.unwrap();
        assert!(rgb[0] > rgb[1] && rgb[2] > rgb[1]);
        assert_eq!(a.zahlen.hintergrund_rauschen, Some(0.0));
    }
    #[test]
    fn alpha_groessen_und_parameterfehler() {
        let b = bild(40, 30, 30);
        let mut q = quelle(&b);
        let mut quelle = b.clone();
        quelle.put_pixel(10, 10, Rgba([0, 0, 0, 0]));
        q.hinzufuegen(&quelle).unwrap();
        let a = auswerten(&q, &b, None, &Parameter::default(), Maskierung::Vollbild).unwrap();
        // Motiv aus dem sichtbaren Stapel behalten, fehlende Quellabdeckung
        // ausschließlich in der Messkarte und im Überlappungsanteil kennzeichnen.
        assert_eq!(a.maske.get_pixel(10, 10)[3], 255);
        assert_eq!(a.schaerfe.get_pixel(10, 10).0, [0, 0, 0]);
        assert!(a.zahlen.motiv_messbar_prozent.unwrap() < 100.0);
        assert!(q.hinzufuegen(&bild(20, 20, 20)).is_err());
        assert!(Raster::neu(0, 3, 4).is_err());
        assert!(Parameter {
            halo_toleranz: f32::NAN,
            ..Parameter::default()
        }
        .pruefen()
        .is_err());
    }
    #[test]
    fn dilation_entspricht_quadrat_auch_am_rand() {
        let mut m = vec![false; 35];
        m[0] = true;
        m[17] = true;
        for radius in [0, 1, 2, 3, 7, 40, 1000] {
            let d = dilatieren(&m, 7, 5, radius);
            for y in 0usize..5 {
                for x in 0usize..7 {
                    let erwartet = (0usize..5).any(|yy| {
                        (0usize..7).any(|xx| {
                            xx.abs_diff(x) <= radius && yy.abs_diff(y) <= radius && m[yy * 7 + xx]
                        })
                    });
                    assert_eq!(d[y * 7 + x], erwartet);
                }
            }
        }
    }
}

/// Schärfekurve entlang einer frei gewählten Achse in normierten Koordinaten.
/// Keine Millimeterkalibrierung; die Achse muss ein Mensch am Chart festlegen.
#[derive(Debug, Serialize)]
pub struct Linienpunkt {
    pub position: f64,
    pub kachel: usize,
    pub quellmaximum: f64,
    pub stapel_verhaeltnis: Option<f64>,
    pub quellindex: usize,
    pub vertrauen: f64,
}
pub fn lineal(q: &Quellen, a: &Auswertung, achse: [f64; 4]) -> Ergebnis<Vec<Linienpunkt>> {
    if achse
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        || (achse[0] == achse[2] && achse[1] == achse[3])
    {
        return Err("Linealachse: vier Werte 0..1 und verschiedene Endpunkte nötig".into());
    }
    let r = &q.raster;
    let n = (r.spalten.max(r.zeilen) * 4).max(2);
    let mut out = Vec::new();
    let mut zuletzt = None;
    for i in 0..=n {
        let t = i as f64 / n as f64;
        let x = ((achse[0] + t * (achse[2] - achse[0])) * (r.breite - 1) as f64).round() as u32;
        let y = ((achse[1] + t * (achse[3] - achse[1])) * (r.hoehe - 1) as f64).round() as u32;
        let k = r.index(x, y);
        if zuletzt == Some(k) {
            continue;
        }
        zuletzt = Some(k);
        out.push(Linienpunkt {
            position: t,
            kachel: k,
            quellmaximum: q.maximum[k],
            stapel_verhaeltnis: a.verhaeltnisse[k],
            quellindex: q.gewinner[k],
            vertrauen: q.vertrauen(k),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod weitere_tests {
    use super::*;
    #[test]
    fn lineal_zeigt_synthetische_luecke_und_ist_richtungsfrei() {
        let b = Messbild::from_fn(120, 60, |x, y| {
            let v = if (x + y) % 2 == 0 { 50000 } else { 15000 };
            Rgba([v, v, v, 65535])
        });
        let mut q = Quellen::neu(Raster::neu(120, 60, 12).unwrap());
        q.hinzufuegen(&b).unwrap();
        q.hinzufuegen(&b).unwrap();
        let mut s = b.clone();
        for y in 0..60 {
            for x in 50..70 {
                s.put_pixel(x, y, Rgba([32000, 32000, 32000, 65535]));
            }
        }
        let a = auswerten(&q, &s, None, &Parameter::default(), Maskierung::Vollbild).unwrap();
        let kurve = lineal(&q, &a, [0.0, 0.5, 1.0, 0.5]).unwrap();
        assert!(kurve
            .iter()
            .any(|p| p.stapel_verhaeltnis.is_some_and(|v| v < 0.1)));
        assert!(kurve.iter().any(|p| p.stapel_verhaeltnis == Some(1.0)));
        let rueck = lineal(&q, &a, [1.0, 0.5, 0.0, 0.5]).unwrap();
        assert_eq!(kurve.first().unwrap().kachel, rueck.last().unwrap().kachel);
        assert!(lineal(&q, &a, [0.0; 4]).is_err());
    }
    #[test]
    fn transparente_arbeitsflaeche_verschweigt_keinen_motivrand() {
        let mut b = Messbild::new(80, 100);
        for y in 10..90 {
            for x in 10..70 {
                let v = if (x + y) % 2 == 0 { 50000 } else { 15000 };
                b.put_pixel(x, y, Rgba([v, v, v, 65535]));
            }
        }
        let mut q = Quellen::neu(Raster::neu(80, 100, 10).unwrap());
        q.hinzufuegen(&b).unwrap();
        q.hinzufuegen(&b).unwrap();
        let a = auswerten(&q, &b, None, &Parameter::default(), Maskierung::Vollbild).unwrap();
        assert_eq!(a.zahlen.messrahmen, [10, 10, 60, 80]);
        assert_eq!(a.zahlen.randkontakt_prozent, [100.0; 4]);
    }
    #[test]
    fn mehr_schaerfe_durch_rauschen_ist_kein_aufloesungsbeweis() {
        let b = Messbild::from_pixel(96, 64, Rgba([30000, 30000, 30000, 65535]));
        let mut q = Quellen::neu(Raster::neu(96, 64, 8).unwrap());
        let mut seed = 7u64;
        let mut noisy = b.clone();
        for p in noisy.pixels_mut() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let v = 29000 + (seed >> 32) as u16 % 2000;
            *p = Rgba([v, v, v, 65535]);
        }
        q.hinzufuegen(&noisy).unwrap();
        q.hinzufuegen(&noisy).unwrap();
        let p = Parameter {
            struktur_minimum: 0.0,
            ..Parameter::default()
        };
        let a = auswerten(&q, &noisy, None, &p, Maskierung::Hintergrund).unwrap();
        assert!(a.zahlen.hintergrund_rauschen.unwrap() > 0.001);
    }
}

#[cfg(test)]
mod masken_regression {
    use super::*;
    #[test]
    fn transparenter_rand_zaehlt_nicht_zum_hintergrundmodell() {
        let mut b = Messbild::new(120, 120);
        for y in 10..110 {
            for x in 10..110 {
                let v = if (45..75).contains(&x) && (30..90).contains(&y) {
                    if (x + y) % 2 == 0 {
                        40000
                    } else {
                        50000
                    }
                } else {
                    10000
                };
                b.put_pixel(x, y, Rgba([v, v, v, 65535]));
            }
        }
        let mut q = Quellen::neu(Raster::neu(120, 120, 12).unwrap());
        q.hinzufuegen(&b).unwrap();
        q.hinzufuegen(&b).unwrap();
        let a = auswerten(&q, &b, None, &Parameter::default(), Maskierung::Hintergrund).unwrap();
        assert!((a.zahlen.rand_hintergrund - 10000.0 / 65535.0).abs() < 0.00001);
        assert!(a.zahlen.motiv_prozent > 5.0 && a.zahlen.motiv_prozent < 25.0);
        assert!(a.zahlen.hintergrund_pixel > 1000);
        assert_eq!(a.maske.get_pixel(20, 20)[3], 0);
        assert_eq!(a.maske.get_pixel(60, 60)[3], 255);
    }
}

#[cfg(test)]
mod rauschen_maske {
    use super::*;
    #[test]
    fn hintergrundrauschen_wird_durch_schliessen_nicht_zum_motiv() {
        let (w, h) = (300, 300);
        let mut seed = 19u64;
        let mut b = Messbild::from_fn(w, h, |x, y| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let v = if (100..200).contains(&x) && (60..240).contains(&y) {
                if (x + y) % 2 == 0 {
                    40000
                } else {
                    50000
                }
            } else {
                5000 + (seed >> 32) as u16 % 10000
            };
            Rgba([v, v, v, 65535])
        });
        b.put_pixel(10, 10, Rgba([50000, 50000, 50000, 65535]));
        let mut q = Quellen::neu(Raster::neu(w, h, 20).unwrap());
        q.hinzufuegen(&b).unwrap();
        q.hinzufuegen(&b).unwrap();
        let p = Parameter {
            masken_filter_relativ: 0.01,
            ..Parameter::default()
        };
        let a = auswerten(&q, &b, None, &p, Maskierung::Hintergrund).unwrap();
        assert!(a.zahlen.motiv_prozent > 18.0 && a.zahlen.motiv_prozent < 25.0);
        assert_eq!(a.maske.get_pixel(10, 10)[3], 0);
        assert_eq!(a.zahlen.motiv_messbar_prozent, Some(100.0));
        assert_eq!(a.zahlen.randkontakt_prozent, [0.0; 4]);
    }
}

#[cfg(test)]
mod rand_regression {
    use super::*;
    #[test]
    fn quellluecke_verdeckt_keine_abgeschnittene_spitze_im_stapel() {
        let b = Messbild::from_fn(80, 100, |x, y| {
            let v = if (20..50).contains(&x) && y < 70 {
                if (x + y) % 2 == 0 {
                    45000
                } else {
                    35000
                }
            } else {
                1000
            };
            Rgba([v, v, v, 65535])
        });
        let mut quelle = b.clone();
        for y in 0..4 {
            for x in 0..80 {
                quelle.get_pixel_mut(x, y)[3] = 0;
            }
        }
        let mut q = Quellen::neu(Raster::neu(80, 100, 10).unwrap());
        q.hinzufuegen(&quelle).unwrap();
        q.hinzufuegen(&quelle).unwrap();
        let a = auswerten(&q, &b, None, &Parameter::default(), Maskierung::Hintergrund).unwrap();
        assert!(a.zahlen.randkontakt_prozent[0] > 20.0);
        assert!(a.zahlen.motiv_messbar_prozent.unwrap() < 100.0);
        assert_eq!(a.maske.get_pixel(30, 0)[3], 255);
        assert_eq!(a.schaerfe.get_pixel(30, 0).0, [0, 0, 0]);
    }
}

#[cfg(test)]
mod ausschnitttests {
    use super::*;
    #[test]
    fn stiel_unten_wird_nicht_gewaehlt_und_halo_ist_dabei() {
        let w = 1600;
        let h = 1600;
        let mut q = Quellen::neu(Raster::neu(w, h, 32).unwrap());
        // Struktur nur zur Erzeugung einer echten Auswertung; danach gezielte
        // synthetische Maske und Halo-Messkarte für die Fensterwahl.
        let bild = image::ImageBuffer::from_pixel(w, h, Rgba([20000, 20000, 20000, 65535]));
        q.hinzufuegen(&bild).unwrap();
        q.hinzufuegen(&bild).unwrap();
        let mut a =
            auswerten(&q, &bild, None, &Parameter::default(), Maskierung::Vollbild).unwrap();
        a.maske = RgbaImage::from_fn(w, h, |x, y| {
            Rgba([
                0,
                0,
                0,
                if ((100..1500).contains(&x) && (100..1100).contains(&y))
                    || ((760..840).contains(&x) && y >= 1100)
                {
                    255
                } else {
                    0
                },
            ])
        });
        a.motiv_vorgegeben = false;
        a.quellmaske = GrayImage::from_fn(w, h, |x, y| Luma([a.maske.get_pixel(x, y)[3]]));
        a.motivkacheln.fill(true);
        a.halo = RgbImage::from_fn(w, h, |x, y| {
            image::Rgb(if (800..1000).contains(&x) && (500..700).contains(&y) {
                [255, 80, 0]
            } else {
                [0, 0, 0]
            })
        });
        let fenster = ausschnitte(&q, &a);
        assert!(!fenster.is_empty());
        assert_eq!(fenster[0].0, "Halo");
        for (_, [x, y, b, h]) in &fenster {
            assert!(*b >= 384 && *h >= 384 && *b <= w / 4 && *h <= w / 4);
            assert!(
                *x > 100 && *y > 100 && x + b < 1500 && y + h < 1100,
                "Stiel/Rand gewählt: {x},{y},{b},{h}"
            );
        }
        assert_eq!(ausschnitte_anzahl(&q, &a, 1).len(), 1);
        a.maske.pixels_mut().for_each(|p| p[3] = 0);
        assert!(ausschnitte(&q, &a).is_empty());
    }
    #[test]
    fn kleine_bilder_beachten_viertelkante() {
        let mut q = Quellen::neu(Raster::neu(96, 64, 16).unwrap());
        let bild = image::ImageBuffer::from_pixel(96, 64, Rgba([20000, 20000, 20000, 65535]));
        q.hinzufuegen(&bild).unwrap();
        q.hinzufuegen(&bild).unwrap();
        let mut a =
            auswerten(&q, &bild, None, &Parameter::default(), Maskierung::Vollbild).unwrap();
        a.quellmaske.fill(255);
        a.motivkacheln.fill(true);
        let fenster = ausschnitte(&q, &a);
        assert!(!fenster.is_empty());
        assert!(fenster
            .iter()
            .all(|(_, r)| r[2] <= 16 && r[3] <= 16 && r[0] > 0 && r[1] > 0));
    }
}

pub mod geometrie;
pub mod kalibrierung;
pub mod pruefmetrik;
pub mod schrift;

#[cfg(test)]
mod nacht21_tests {
    use super::*;

    fn kontur(hell: bool, kopie: bool) -> Messbild {
        Messbild::from_fn(192, 192, |x, y| {
            let objekt = (64..128).contains(&x) && (32..160).contains(&y);
            let saum = kopie && (128..146).contains(&x) && (36..156).contains(&y);
            let v = if objekt {
                if (x + y) % 2 == 0 {
                    42000
                } else {
                    30000
                }
            } else if saum {
                9000
            } else {
                2000
            };
            let v = if hell { 65535 - v } else { v };
            Rgba([v, v, v, 65535])
        })
    }

    #[test]
    fn geistersaum_im_quellintervall_wird_ausserhalb_der_scharfen_kontur_erfasst() {
        for hell in [false, true] {
            let scharf = kontur(hell, false);
            let geist = kontur(hell, true);
            let mut q = Quellen::neu(Raster::neu(192, 192, 12).unwrap());
            q.hinzufuegen(&scharf).unwrap();
            // Unscharfe Quelle enthält die Konturkopie, hat aber weniger Energie.
            let unscharf = image::imageops::blur(&geist, 2.0);
            q.hinzufuegen(&unscharf).unwrap();
            let p = Parameter {
                heller_hintergrund: hell,
                ..Parameter::default()
            };
            let a = auswerten(&q, &scharf, None, &p, Maskierung::Hintergrund).unwrap();
            let b = auswerten(&q, &geist, None, &p, Maskierung::Hintergrund).unwrap();
            assert!(b.zahlen.saum_band_pixel > 0);
            assert_eq!(a.zahlen.saum_band_pixel, b.zahlen.saum_band_pixel);
            assert!(b.zahlen.saum_promille.unwrap() > a.zahlen.saum_promille.unwrap() + 10.0);
            // Ein innerer Saumpixel liegt im Quellintervall, ist aber neu markiert.
            let i = 96 * 192 + 137;
            let v = luminanz(&geist)[i];
            assert!(
                v >= q.minimum_pixel[i] - p.halo_toleranz
                    && v <= q.maximum_pixel[i] + p.halo_toleranz
            );
            assert_ne!(b.saum.get_pixel(137, 96).0, [0, 0, 0]);
            assert_eq!(b.halo.get_pixel(137, 96).0, [0, 0, 0]);
        }
    }

    #[test]
    fn flacher_hintergrund_zeigt_energiegewinn_ohne_details() {
        let bild = |a: i32| {
            Messbild::from_fn(96, 96, |x, y| {
                let v = (5000 + if (x + y) % 2 == 0 { a } else { -a }) as u16;
                Rgba([v, v, v, 65535])
            })
        };
        let mut q = Quellen::neu(Raster::neu(96, 96, 12).unwrap());
        q.hinzufuegen(&bild(100)).unwrap();
        q.hinzufuegen(&bild(80)).unwrap();
        let a = auswerten(
            &q,
            &bild(200),
            None,
            &Parameter::default(),
            Maskierung::Hintergrund,
        )
        .unwrap();
        assert!(a.zahlen.hintergrund_kacheln > 0);
        assert!((a.zahlen.hintergrund_median_verhaeltnis.unwrap() - 4.0).abs() < 0.001);
        assert_eq!(a.zahlen.median_verhaeltnis, None);
        assert_eq!(a.zahlen.saum_promille, None);
    }

    #[test]
    fn explizite_motivvorgabe_behaelt_ausschnitte_ohne_automatische_quellenkontur() {
        let bild = Messbild::from_pixel(96, 96, Rgba([30000, 30000, 30000, 65535]));
        let mut q = Quellen::neu(Raster::neu(96, 96, 12).unwrap());
        q.hinzufuegen(&bild).unwrap();
        q.hinzufuegen(&bild).unwrap();
        let maske = GrayImage::from_pixel(96, 96, Luma([255]));
        for modus in [Maskierung::Vollbild, Maskierung::Extern(&maske)] {
            let mut a = auswerten(&q, &bild, None, &Parameter::default(), modus).unwrap();
            assert!(a.quellmaske.pixels().all(|p| p[0] == 0));
            // Strukturlose Fläche ist regulär keine Detailkachel; hier nur
            // die ausdrückliche Geometrievorgabe der Fensterwahl gegenprüfen.
            a.motivkacheln.fill(true);
            assert!(!ausschnitte(&q, &a).is_empty());
        }
    }

    #[test]
    fn angehobener_flacher_hintergrund_zaehlt_nicht_zur_quellenkontur() {
        let bild = Messbild::from_fn(192, 192, |x, y| {
            let basis = if (96..144).contains(&x) && (32..160).contains(&y) {
                30000
            } else if (32..160).contains(&x) && (32..160).contains(&y) {
                11000
            } else {
                8000
            };
            let v = if (x + y) % 2 == 0 {
                basis + 150
            } else {
                basis - 150
            };
            Rgba([v, v, v, 65535])
        });
        let mut q = Quellen::neu(Raster::neu(192, 192, 12).unwrap());
        q.hinzufuegen(&bild).unwrap();
        q.hinzufuegen(&bild).unwrap();
        let a = auswerten(
            &q,
            &bild,
            None,
            &Parameter::default(),
            Maskierung::Hintergrund,
        )
        .unwrap();
        assert_eq!(
            a.maske.get_pixel(56, 96)[3],
            255,
            "Gegenprobe: alte Maske überschätzt das Motiv"
        );
        assert_eq!(a.quellmaske.get_pixel(56, 96)[0], 0);
        assert_eq!(a.quellmaske.get_pixel(120, 96)[0], 255);
    }

    #[test]
    fn ausschnitte_verwerfen_falsch_maskierten_reinen_hintergrund() {
        let bild = kontur(false, false);
        let mut q = Quellen::neu(Raster::neu(192, 192, 12).unwrap());
        q.hinzufuegen(&bild).unwrap();
        q.hinzufuegen(&bild).unwrap();
        let mut a =
            auswerten(&q, &bild, None, &Parameter::default(), Maskierung::Vollbild).unwrap();
        a.motiv_vorgegeben = false;
        // Falsch positive Referenzmaske und Detailwerte dürfen keinen
        // Hintergrundersatz auslösen. Die Quellenkontur prüft unabhängig.
        a.motivkacheln.fill(true);
        let fenster = ausschnitte_anzahl(&q, &a, 100);
        assert!(!fenster.is_empty());
        assert!(fenster.len() < 100);
        for (_, [x, y, w, h]) in fenster {
            let n = (y..y + h)
                .flat_map(|yy| (x..x + w).map(move |xx| (xx, yy)))
                .filter(|&(xx, yy)| a.quellmaske.get_pixel(xx, yy)[0] >= 128)
                .count();
            assert!(n * 2 >= (w * h) as usize);
        }
        a.quellmaske.fill(0);
        assert!(ausschnitte(&q, &a).is_empty());
    }
}
