//! Verfahren Gewichtet: Mischung aller Quellen nach lokalem Kontrast.
//!
//! Jedes Ergebnispixel mischt alle ausgerichteten Quellen. Gewicht je Pixel und Quelle =
//! lokaler Kontrast hoch [`EXPONENT`]; der Kontrast ist die Wurzel des mittleren
//! quadrierten Laplace-Werts im Fenster `fenster_radius` (siehe `kachelung::schaerfe`).
//! Die Gewichte werden je Quelle mit einem Boxfilter der Halbbreite `glaettung`
//! geglättet. Gemischt wird im Laplace-Pyramidenraum (`kachelung::Mischer`, 3 Stufen):
//! Jede Stufe ist eine normierte Faltung Σ G(wₖ)·Lₖ / Σ G(wₖ). Feine Stufen folgen den
//! Gewichten pixelgenau, gröbere den Gewichten der Umgebung. Das Ergebnis wird je Pixel
//! und Kanal auf die Spanne der Quellen begrenzt (ein Mittelwert liegt darin).
//!
//! **Warum:** Das frühere Verfahren (Exponent 4, je
//! Pixel normiert) legte einen weichen Schleier in den Grund und war unscharf. An einer
//! echten Kante haben auch die unscharfen Nachbarbilder noch viel Kontrast, mit Exponent
//! 4 bekommen sie zusammen so viel Gewicht wie das scharfe Bild. Erst mit 8 bekommt das
//! scharfe Bild den Großteil. Im flachen Grund neben der Kante kommen die tiefen
//! Frequenzen (darin steckt der Lichthof) über die Pyramide aus dem Bild, in dem die
//! Kante scharf ist. Gemessen bei 16/10, Mittel über drei echte Reihen, Stufenzahl
//! je Build geändert, Fusion direkt auf den ausgerichteten Bildern
//! (Lichthof-Index / relative Schärfe): ohne Pyramide 0,047 / 0,859, 2 Stufen 0,039,
//! 3 Stufen 0,035 / 0,852, 4 Stufen 0,043, 5 Stufen 0,052 (je mit Begrenzung). Mit 4
//! und 5 Stufen entstanden außerdem schwarze Flecken mit Farbsaum (Reihe 3, wie
//! bei Pyramide); die Begrenzung auf die Quellspanne mildert sie, mit 3 Stufen waren sie im
//! Ausschnitt nicht mehr zu sehen (nach Sichtprüfung). Exponent 12 und 16 (bei 5 Stufen) brachten
//! kaum mehr Schärfe, aber dunkle Höfe.
//!
//! **Grundfeld:** Vor dem Mischen werden die Bildwerte jeder Quelle durch die Form
//! ihres [`Grundfelds`](Grundfeld) geteilt (Vignettierung relativ zum Quellmittel auf
//! Zellen von 256 px, ohne ihre Belichtung), die Gewichte bleiben aus den unveränderten
//! Quellen. Sonst bekam im verrauschten Grund die am stärksten vignettierte, kaum
//! hochskalierte Aufnahme das Gewicht, und der Grund lag bei starker Fokusatmung 8 %
//! unter dem Quellmittel.
//!
//! Kachelweise, nur eine Quelle je Kachel gleichzeitig im Speicher; Gewichte und Summen
//! in f64 (Kontrast hoch 8 sprengt f32). Fensterursprünge liegen auf dem Raster der
//! Pyramide, der Rand deckt Messfenster, Glättung und Pyramide ab; die Kachelgröße
//! verändert das Ergebnis deshalb nicht.
use crate::{
    kachelung::{self, Kachel, Mischer},
    pipeline::{Fortschritt, Optionen, Stufe},
    pyramide::Ebene,
    Bild, StaplerFehler,
};
use rayon::prelude::*;

/// Exponent auf den lokalen Kontrast. 8 trennt eine scharfe Quelle (Kontrast c) von
/// einer halb so kontrastreichen Nachbarquelle mit 256:1, bleibt aber ein Mittelwert:
/// gleich kontrastreiche Quellen (flache Flächen, Rauschen) mitteln sich.
pub const EXPONENT: f32 = 8.0;
/// Untergrenze des Schärfemaßes; EPS^(EXPONENT/2) = 1e-40 bleibt in f64 normal,
/// die Gewichtssumme kann deshalb nicht null werden.
const EPS: f64 = 1e-10;
/// Bytes je Fensterpixel: Quellfenster 12, Luminanz/Laplace/Box 16, Gewicht und
/// geglättetes Gewicht in f64 24, Pyramide der Quelle 32, Stufensummen (4/3 · 32) 43,
/// Zusammensetzen 16, Reserve.
const JE_FENSTERPIXEL: usize = 176;

/// Parameter für den Sidecar.
pub fn parameter(o: &Optionen) -> serde_json::Value {
    serde_json::json!({
        "schaerfemass": "Mittel des quadrierten Laplace der Luminanz im Fenster",
        "fenster_halbbreite_px": o.parameter.fenster_radius,
        "gewicht": "Kontrast hoch Exponent",
        "exponent": EXPONENT,
        "glaettung_halbbreite_px": o.parameter.glaettung,
        "glaettung_filter": "Boxfilter je Quelle",
        "mischung": "Laplace-Pyramide, je Stufe normierte Faltung mit der Gauß-Pyramide der Gewichte",
        "pyramidenstufen": kachelung::MISCH_STUFEN,
        "grundfeld": GRUNDFELD_BESCHREIBUNG,
        "grundfeld_zelle_px": GRUNDFELD_ZELLE,
    })
}

/// Gewichteter Mittelwert der ausgerichteten Vollbilder `quellen`.
///
/// # Errors
/// Ungleiche Quellen, Speicherbudget, Abbruch, Dateizugriff.
pub fn fusion(quellen: &[Ebene], o: &Optionen, f: &dyn Fortschritt) -> Result<Bild, StaplerFehler> {
    o.pruefen()?;
    let pool = kachelung::pool(o)?;
    fusion_mit_pool(quellen, o, f, &pool)
}

pub(crate) fn fusion_mit_pool(
    quellen: &[Ebene],
    o: &Optionen,
    f: &dyn Fortschritt,
    pool: &rayon::ThreadPool,
) -> Result<Bild, StaplerFehler> {
    let (w, h) = kachelung::quellen_pruefen(quellen)?;
    let r = o.parameter.fenster_radius;
    let g = o.parameter.glaettung;
    let rand = kachelung::auf_raster(r + g + 1 + kachelung::MISCH_RAND);
    // Größere Kacheln als bei Pyramide: Der Rand (Messfenster, Glättung, Pyramide, auf das
    // Raster gerundet) würde bei kleinen Kernen vielfach mitgerechnet.
    let plan_optionen = Optionen {
        kachel_kante: o.kachel_kante.saturating_mul(4),
        ..o.clone()
    };
    let (workers, kante) = kachelung::plan(w, h, 12, JE_FENSTERPIXEL, rand, &plan_optionen)?;
    let kante = (kante / kachelung::MISCH_RASTER).max(1) * kachelung::MISCH_RASTER;
    let mut bild = Bild {
        breite: w,
        hoehe: h,
        rgb: vec![[0.0; 3]; w * h],
    };
    let liste = kachelung::kacheln(w, h, kante);
    let feld = Grundfeld::neu(quellen, Angleichung::Form, pool, f)?;
    kachelung::ausfuehren(
        &liste,
        workers,
        pool,
        f,
        Stufe::FusionGewichtet,
        |k| kachel(quellen, &feld, k, rand, r, g, f),
        |k, rgb| {
            for yy in 0..k.h {
                let ziel = (k.y + yy) * w + k.x;
                bild.rgb[ziel..ziel + k.w].copy_from_slice(&rgb[yy * k.w..(yy + 1) * k.w]);
            }
        },
    )?;
    bild.pruefen()?;
    Ok(bild)
}

fn kachel(
    quellen: &[Ebene],
    feld: &Grundfeld,
    k: &Kachel,
    rand: usize,
    r: usize,
    g: usize,
    f: &dyn Fortschritt,
) -> Result<Vec<[f32; 3]>, StaplerFehler> {
    if let [einzige] = quellen {
        // Eine Quelle: Der gewichtete Mittelwert ist sie selbst, bitgenau (die
        // Pyramide würde Zerlegen und Zusammensetzen in Gleitkomma runden).
        return Ok(einzige.fenster(k.x, k.y, k.w, k.h)?.rgb);
    }
    let (w, h) = (quellen[0].breite, quellen[0].hoehe);
    let fw = k.fenster(rand, w, h);
    let mut mischer = Mischer::neu(fw.w, fw.h);
    // Spanne der Quellen je Kernpixel und Kanal: Ein gewichteter Mittelwert liegt
    // darin; die Pyramide kann sie an Stellen verlassen, an denen die Quellen in den
    // tiefen Frequenzen stark abweichen (dunkle Flecken mit Farbsaum).
    let mut spanne = vec![([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]); k.w * k.h];
    for (nr, q) in quellen.iter().enumerate() {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let mut b = q.fenster(fw.x0, fw.y0, fw.w, fw.h)?;
        // Gewicht aus der unveränderten Quelle, Bildwerte (Mischung und Spanne) auf
        // die mittlere Grundhelligkeit bezogen (siehe `Grundfeld`).
        let s = kachelung::schaerfe(&b, r, f)?;
        feld.angleichen(nr, &mut b, fw.x0, fw.y0);
        for (i, (lo, hi)) in spanne.iter_mut().enumerate() {
            let p = b.rgb[k.im_fenster(&fw, i % k.w, i / k.w)];
            for c in 0..3 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
        let gewicht: Vec<f64> = s
            .into_iter()
            .map(|v| (v.max(0.0) as f64 + EPS).powf(f64::from(EXPONENT) / 2.0))
            .collect();
        let gewicht = if g > 0 {
            kachelung::boxmittel64(&gewicht, fw.w, fw.h, g)
        } else {
            gewicht
        };
        mischer.hinzufuegen(b, gewicht);
    }
    let gemischt = mischer.ergebnis();
    Ok(spanne
        .iter()
        .enumerate()
        .map(|(i, (lo, hi))| {
            let p = gemischt.rgb[k.im_fenster(&fw, i % k.w, i / k.w)];
            std::array::from_fn(|c| p[c].clamp(lo[c], hi[c]))
        })
        .collect())
}

/// Zellgröße des [`Grundfeld`]s in Ausgabepixeln (Sollmaß; das Bild wird in gleich
/// große Zellen um dieses Maß geteilt), wie bei Methode Pyramide (`fusion_pyramide/grundkorrektur.rs`,
/// Gauß-Stufe 8): weit über den Lichthöfen der Prüfstandsreihen (bis etwa 60 px), weit
/// unter dem Verlauf der Vignettierung (Bildmaß).
pub const GRUNDFELD_ZELLE: usize = 256;
/// Sidecar-Beschreibung des [`Grundfeld`]s (Gewichtet und Tiefenkarte).
pub(crate) const GRUNDFELD_BESCHREIBUNG: &str = "Bildwerte je Quelle durch ihre Grundhelligkeit relativ zum Quellmittel geteilt (Zellen von 256 px; Gewichtet nur Form/Vignettierung, Tiefenkarte auch Belichtung), Schärfemaß aus den unveränderten Quellen";

/// Was das [`Grundfeld`] angleicht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Angleichung {
    /// Nur die Form (Vignettierung); jede Quelle behält ihre Belichtung, gemessen im
    /// Quadrat der Bildmitte. Verfahren Gewichtet.
    Form,
    /// Form und Belichtung: alles auf das Quellmittel. Verfahren Tiefenkarte.
    Voll,
}

/// Grundhelligkeit jeder Quelle bezogen auf das Mittel aller Quellen, als grobes Gitter
/// (Vorbild: `Grundfeld` der Hintergrundkorrektur von Methode Pyramide in `fusion_pyramide/grundkorrektur.rs`).
///
/// **Warum (Prüfstand an echten Reihen):** Bei starker
/// Fokusatmung sind die Quellen an derselben Stelle des Rahmens verschieden hell. Die
/// ersten Aufnahmen werden kaum hochskaliert, ihr Bildrand liegt am Sensorrand
/// (Vignettierung); die letzten sind bis 1,4-fach hochskaliert und zeigen dort die
/// hellere Sensormitte. Die Hochskalierung glättet zugleich das Feinrauschen. Im
/// glatten Grund hat deshalb die am stärksten vignettierte Aufnahme das meiste
/// Rauschen und damit das höchste Schärfemaß: Gewichtet gab ihr dort das größte Gewicht
/// (Aufnahme 1 allein etwa 30 %, 1–4 zusammen etwa die Hälfte), Tiefenkarte wählte sie, und der Grund wurde dunkler als das Quellmittel (Reihe 3 Gewichtet −8 %,
/// Tiefenkarte −13 %).
///
/// Unschärfe verteilt Licht nur um. Auf einer Skala weit über dem Unschärfekreis zeigt
/// jede Fokuslage dieselbe Helligkeit; was dort abweicht, sind Vignettierung und
/// Belichtung. Gewichtet und Tiefenkarte teilen deshalb die *Bildwerte* jeder Quelle durch ihr Grundfeld,
/// bevor sie gemischt bzw. entlang der Karte interpoliert werden. Schärfemaß, Gewichte
/// und Tiefenkarte rechnen weiter auf den unveränderten Quellen: Ein Faktor 1,3 auf
/// einer Quelle änderte ihr Gewicht in Gewichtet um 1,3⁸ ≈ 8, und damit die Wahl an echten
/// Kanten. Ein Lichthof ist viel kleiner als eine Zelle und bleibt erhalten.
///
/// **Form oder voll ([`Angleichung`]):** Gewichtet gleicht nur die Form an. Volle Angleichung
/// brachte auch das Motiv auf die mittlere Belichtung (Reihe 1: Quelle 1 −9 %,
/// Quelle 18 +10 %) und kostete Gewichtet an Reihe 2 6 % Schärfe bei 19 % mehr
/// Lichthof-Index. Im Grund mittelt Gewichtet ohnehin über viele Quellen, solange deren Rauschen
/// ähnlich ist; ausschlaggebend war bei Reihe 3 die Vignettierung (nur die Form
/// angeglichen: Grund +1,4 bis +2,3 %). Tiefenkarte füllt den Grund dagegen aus einer
/// einzigen Aufnahme und braucht deshalb die volle Angleichung.
///
/// Die Belichtung einer Quelle ist ihr Wert im Quadrat von einer Zellkante in der
/// Bildmitte. Annahme: Dort vignettiert keine Aufnahme, auch bei Fokusatmung liegt die
/// Rahmenmitte auf der Sensormitte (an den drei Prüfstandsreihen geprüft). Der Median über alle Zellen taugt nicht, er enthält
/// die Vignettierung (Reihe 3 Gewichtet damit −5,8 %).
///
/// Neutral (Faktor 1, bitgenau) bei einer Quelle und bei Bildern unter
/// 2 · [`GRUNDFELD_ZELLE`] px Kantenlänge: Dort stützte sich das Feld auf ein bis zwei
/// Zellen, also fast nur auf die mittlere Helligkeit des Motivs.
pub(crate) struct Grundfeld {
    breite: usize,
    hoehe: usize,
    /// Kantenlänge einer Zelle in Ausgabepixeln (x, y).
    zelle: (f64, f64),
    /// Je Quelle Zellwerte (Quelle ÷ Mittel, bei [`Angleichung::Form`] zusätzlich durch
    /// die Belichtung der Quelle geteilt); leer = neutral.
    gewinn: Vec<Vec<f32>>,
    /// Bei [`Angleichung::Voll`]: Lichter behalten die Belichtung ihrer Quelle.
    lichterschutz: Option<Lichterschutz>,
}

/// Lichterschutz der vollen Angleichung (Methode Tiefenkarte).
///
/// **Warum (Prüfstand an echten Reihen):** Mit voller Angleichung hob
/// Tiefenkarte auch die hellsten Motivstellen dunkler belichteter Aufnahmen auf die mittlere
/// Belichtung, die Lichter ≥ 98 % stiegen gegen die alte Tiefenkarte (ohne Grundfeld) um 39 % (Reihe 1) bzw.
/// 18 % (Reihe 2): mehr ausgebrannte Pixel. Der Grund, für den die Angleichung da
/// ist, ist dunkel (Ausgabe-Luma 0,07–0,13 in sRGB, linear unter 0,02).
///
/// **Wie:** Der Faktor `g` des Felds (Form und Belichtung) wird nicht als Faktor,
/// sondern als Tonkurve angewendet, gemessen am hellsten Kanal `m` (im linearen Tonwert
/// der Ausgabe, also nach `belichtung_ev`): `m' = m + (1/g − 1) · K(m)`, alle Kanäle
/// mit demselben Verhältnis `m'/m` (Farbton bleibt). `K` ist das Integral von
/// `1 − smoothstep(m)` zwischen [`LICHTER_UNTEN`] und [`LICHTER_OBEN`]: Unterhalb von
/// `LICHTER_UNTEN` ist `m' = m/g` (volle Angleichung; Pixel, deren hellster Kanal
/// darunter liegt, bleiben bitgleich wie vorher), oberhalb von `LICHTER_OBEN` ist die Steigung 1, die Lichter behalten
/// Kontrast und Helligkeit ihrer Quelle wie in der alten Tiefenkarte bis auf einen festen Versatz von
/// `(1/g − 1) · (LICHTER_UNTEN + LICHTER_OBEN)/2` (bei g = 0,9 also 0,011, an einem
/// Licht mit 1,0 gut 1 %). Die Steigung liegt überall zwischen `1/g` und 1, die Kurve
/// steigt also immer. Ein Faktor, der mit der Helligkeit vom vollen Wert auf 1 abklingt,
/// täte das nicht und verzerrte im Übergang den Kontrast (synthetisch: Schärfemaß 1,288
/// bei Helligkeit 1,041 gegen die Quelle, ohne den Helligkeitsanteil gut 9 % mehr
/// Kontrast). Zuerst
/// war nur der Belichtungsanteil so geschützt und die Form überall angeglichen; an
/// Reihe 1 lagen die Lichter dann noch 6,3 % über der alten Tiefenkarte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lichterschutz {
    /// Bildwert (Arbeitsraum), bis zu dem der Faktor voll gilt.
    pub(crate) unten: f32,
    /// Bildwert, ab dem die Kurve die Steigung 1 hat.
    pub(crate) oben: f32,
}

/// Untere Grenze des [`Lichterschutz`]es im linearen Tonwert der Ausgabe (sRGB ≈ 0,22),
/// gut doppelt so hell wie der hellste Grund der Prüfstandsreihen.
pub const LICHTER_UNTEN: f32 = 0.04;
/// Obere Grenze des [`Lichterschutz`]es im linearen Tonwert der Ausgabe (sRGB ≈ 0,44).
pub const LICHTER_OBEN: f32 = 0.16;

impl Lichterschutz {
    /// Grenzen im Arbeitsraum für die Ausgabebelichtung `belichtung_ev`.
    pub(crate) fn fuer(belichtung_ev: f32) -> Self {
        let gain = belichtung_ev.exp2().max(f32::MIN_POSITIVE);
        Self {
            unten: LICHTER_UNTEN / gain,
            oben: LICHTER_OBEN / gain,
        }
    }

    /// `K(m)`: Integral von `1 − smoothstep` über [0, m] (siehe Typbeschreibung).
    fn integral(self, m: f32) -> f32 {
        let (u, o) = (self.unten, self.oben);
        if m <= u {
            return m.max(0.0);
        }
        let t = ((m - u) / (o - u)).min(1.0);
        u + (o - u) * (t - t * t * t + 0.5 * t * t * t * t)
    }

    /// Verhältnis `m'/m` für den hellsten Kanal `m` beim Faktor `g` des Felds.
    fn verhaeltnis(self, m: f32, g: f32) -> f32 {
        let voll = 1.0 / g;
        if m <= self.unten || !m.is_finite() {
            return voll;
        }
        (m + (voll - 1.0) * self.integral(m)) / m
    }
}

impl Grundfeld {
    pub(crate) fn neutral() -> Self {
        Self {
            breite: 0,
            hoehe: 0,
            zelle: (1.0, 1.0),
            gewinn: Vec::new(),
            lichterschutz: None,
        }
    }

    /// Schaltet den [`Lichterschutz`] ein (nur sinnvoll bei [`Angleichung::Voll`]).
    pub(crate) fn mit_lichterschutz(mut self, schutz: Lichterschutz) -> Self {
        self.lichterschutz = Some(schutz);
        self
    }

    pub(crate) fn ist_neutral(&self) -> bool {
        self.gewinn.is_empty()
    }

    /// Liest jede Quelle einmal in Streifen (kein Vollbild im Speicher) und mittelt die
    /// Luminanz je Zelle. Die Zellen teilen das Bild gleichmäßig (Kante etwa
    /// [`GRUNDFELD_ZELLE`]), damit auch die Randzellen voll sind und ihr Mittelpunkt
    /// nahe am Bildrand liegt; dort ist die Vignettierung am stärksten.
    pub(crate) fn neu(
        quellen: &[Ebene],
        angleichung: Angleichung,
        pool: &rayon::ThreadPool,
        f: &dyn Fortschritt,
    ) -> Result<Self, StaplerFehler> {
        let (w, h) = kachelung::quellen_pruefen(quellen)?;
        if quellen.len() < 2 || w.min(h) < 2 * GRUNDFELD_ZELLE {
            return Ok(Self::neutral());
        }
        let zellen = |n: usize| (n as f64 / GRUNDFELD_ZELLE as f64).round().max(1.0) as usize;
        let (gw, gh) = (zellen(w), zellen(h));
        let mitte = gw * gh;
        let gelesen = pool.install(|| {
            quellen
                .par_iter()
                .map(|q| lesen(q, w, h, gw, gh, f))
                .collect::<Result<Vec<_>, _>>()
        })?;
        let n = gelesen.len() as f64;
        let mittel: Vec<f64> = (0..=mitte)
            .map(|j| gelesen.iter().map(|g| g[j]).sum::<f64>() / n)
            .collect();
        // Sockel gegen Division durch fast null in schwarzen Gebieten: 1 % des mittleren
        // Grundpegels (wie bei Pyramide).
        let sockel = 0.01 * mittel[..mitte].iter().sum::<f64>() / mitte as f64 + 1e-12;
        let gewinn = gelesen
            .iter()
            .map(|g| {
                let v = |j: usize| ((g[j] + sockel) / (mittel[j] + sockel)).clamp(0.5, 2.0);
                let belichtung = match angleichung {
                    Angleichung::Form => v(mitte),
                    Angleichung::Voll => 1.0,
                };
                (0..mitte).map(|j| (v(j) / belichtung) as f32).collect()
            })
            .collect();
        Ok(Self {
            breite: gw,
            hoehe: gh,
            zelle: (w as f64 / gw as f64, h as f64 / gh as f64),
            gewinn,
            lichterschutz: None,
        })
    }

    /// Faktor der Quelle `k` am Ausgabepixel (x, y), bilinear zwischen den
    /// Zellmitten. Zwischen äußerer Zellmitte und Bildrand (halbe Zelle) wird
    /// fortgesetzt, ab drei Zellen je Achse quadratisch durch die drei äußeren
    /// Zellmitten, sonst linear: Die Vignettierung fällt zum Rand hin quadratisch und
    /// am stärksten ab. Ein konstanter Rand ließ die Ecken zu dunkel (synthetisch −5,0 %
    /// statt −3,7 %), ein linearer ebenfalls (Reihe 3 Tiefenkarte unten links −3,02 %,
    /// quadratisch ebenso). An der äußeren Zellmitte
    /// gehen beide Fortsetzungen stetig in die bilineare Mitte über.
    /// Ergebnis begrenzt auf [0,5; 2]. Neutral: 1.
    pub(crate) fn gewinn(&self, k: usize, x: usize, y: usize) -> f32 {
        let Some(g) = self.gewinn.get(k) else {
            return 1.0;
        };
        let (gx, nx) = gewichte(x, self.breite, self.zelle.0);
        let (gy, ny) = gewichte(y, self.hoehe, self.zelle.1);
        let mut summe = 0.0_f64;
        for &(yy, wy) in &gy[..ny] {
            for &(xx, wx) in &gx[..nx] {
                summe += wy * wx * f64::from(g[yy * self.breite + xx]);
            }
        }
        (summe as f32).clamp(0.5, 2.0)
    }

    /// Bildwerte eines Fensters (Ursprung `x0`, `y0` im Rahmen) der Quelle `k` durch ihr
    /// Grundfeld teilen. Neutral: unverändert. Mit [`Lichterschutz`] wirkt der Faktor als
    /// Tonkurve (siehe dort).
    pub(crate) fn angleichen(&self, k: usize, b: &mut Bild, x0: usize, y0: usize) {
        if self.ist_neutral() {
            return;
        }
        let w = b.breite;
        b.rgb.par_chunks_mut(w).enumerate().for_each(|(yy, zeile)| {
            for (xx, p) in zeile.iter_mut().enumerate() {
                let mut g = self.gewinn(k, x0 + xx, y0 + yy);
                if let Some(schutz) = self.lichterschutz {
                    // Der Faktor als Tonkurve (siehe dort); darunter bitgleich wie ohne.
                    let m = p[0].max(p[1]).max(p[2]);
                    if m > schutz.unten {
                        g = (1.0 / schutz.verhaeltnis(m, g)).clamp(0.5, 2.0);
                    }
                }
                for v in p.iter_mut() {
                    *v /= g;
                }
            }
        });
    }
}

/// Stützstellen und Gewichte einer Achse mit `n` Zellen der Kante `zelle` am Pixel
/// `v`: zwischen zwei Zellmitten linear (zwei Stellen), in der halben Randzelle ab drei
/// Zellen quadratisch durch die drei äußeren Zellmitten (Lagrange, drei Stellen),
/// sonst linear fortgesetzt.
fn gewichte(v: usize, n: usize, zelle: f64) -> ([(usize, f64); 3], usize) {
    if n < 2 {
        return ([(0, 1.0), (0, 0.0), (0, 0.0)], 1);
    }
    let u = ((v as f64 + 0.5) / zelle - 0.5).clamp(-0.5, n as f64 - 0.5);
    let rand = u < 0.0 || u > (n - 1) as f64;
    if rand && n >= 3 {
        // Abstand t ≥ 0 von der äußeren Zellmitte nach außen; Stützstellen bei 0, 1, 2
        // Zellen nach innen, ausgewertet bei −t.
        let (t, innen): (f64, [usize; 3]) = if u < 0.0 {
            (-u, [0, 1, 2])
        } else {
            (u - (n - 1) as f64, [n - 1, n - 2, n - 3])
        };
        let s = -t;
        let l = [
            (s - 1.0) * (s - 2.0) / 2.0,
            -s * (s - 2.0),
            s * (s - 1.0) / 2.0,
        ];
        return ([(innen[0], l[0]), (innen[1], l[1]), (innen[2], l[2])], 3);
    }
    let i = (u.floor().max(0.0) as usize).min(n - 2);
    let f = u - i as f64;
    ([(i, 1.0 - f), (i + 1, f), (0, 0.0)], 2)
}

/// Lesedurchgang einer Quelle in Streifen von 16 Zeilen: mittlere Luminanz je Zelle,
/// als letzter Eintrag das Quadrat von einer Zellkante in der Bildmitte.
fn lesen(
    q: &Ebene,
    w: usize,
    h: usize,
    gw: usize,
    gh: usize,
    f: &dyn Fortschritt,
) -> Result<Vec<f64>, StaplerFehler> {
    const STREIFEN: usize = 16;
    let mitte = gw * gh;
    let spalte: Vec<usize> = (0..w).map(|x| (x * gw / w).min(gw - 1)).collect();
    let mx = (w - GRUNDFELD_ZELLE) / 2..(w + GRUNDFELD_ZELLE) / 2;
    let my = (h - GRUNDFELD_ZELLE) / 2..(h + GRUNDFELD_ZELLE) / 2;
    let mut summe = vec![0.0_f64; mitte + 1];
    let mut anzahl = vec![0_usize; mitte + 1];
    for y0 in (0..h).step_by(STREIFEN) {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let streifen = q.fenster(0, y0, w, STREIFEN.min(h - y0))?;
        for (i, p) in streifen.rgb.iter().enumerate() {
            let (x, y) = (i % w, y0 + i / w);
            let l = f64::from(lum(*p));
            let j = (y * gh / h).min(gh - 1) * gw + spalte[x];
            summe[j] += l;
            anzahl[j] += 1;
            if mx.contains(&x) && my.contains(&y) {
                summe[mitte] += l;
                anzahl[mitte] += 1;
            }
        }
    }
    Ok(summe
        .iter()
        .zip(&anzahl)
        .map(|(s, n)| s / (*n).max(1) as f64)
        .collect())
}

fn lum(p: [f32; 3]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}
