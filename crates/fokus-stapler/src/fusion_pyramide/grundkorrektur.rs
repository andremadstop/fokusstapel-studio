//! Hintergrundkorrektur der Pyramide: Standardpfad.
//! Getrennt vom optionalen Konturbeleg, damit dessen Zusatzkarten entfallen.
use super::*;

pub(super) fn rendern(
    bild: &mut Bild,
    prior: &Bild,
    hell: f64,
    rauschen: &[f64],
    staerke: f64,
    quellen: &[Vec<Ebene>],
    f: &dyn Fortschritt,
) -> Result<Vec<bool>, StaplerFehler> {
    if staerke == 0.0 || !prior.rgb.iter().any(|v| v[1] > 0.0) {
        boden_anwenden(bild, quellen, f)?;
        return Ok(vec![false; bild.rgb.len()]);
    }
    let phase = Instant::now();
    crate::messung::bild("komposit", bild)?;
    let mut original = bild.rgb.clone();
    let mut zeugenenergie = vec![0.0_f32; bild.rgb.len()];
    let mut nachbar = vec![[0.0; 3]; bild.rgb.len()];
    let mut gewaehlt = vec![false; bild.rgb.len()];
    let dunkel = DunklerGrund::neu(bild.breite, bild.hoehe, rauschen, quellen, f)?;
    // Das gewichtete Mittel sammelt sich in `bild`; `summe` hält Gewichtssumme und
    // dunkelstes Pixel (siehe `DunklerGrund::ziel`).
    bild.rgb.fill([0.0; 3]);
    let mut summe = vec![Sammler::default(); bild.rgb.len()];
    // Kanalweises Minimum der Quellpixel, siehe `boden_anwenden`.
    let mut boden = vec![[f32::INFINITY; 3]; bild.rgb.len()];
    for (k, p) in quellen.iter().enumerate() {
        let source = grund_rekonstruieren(p, 1, f)?;
        let feinband = if p.len() > 1 {
            Some(p[0].lesen()?)
        } else {
            None
        };
        let breite = bild.breite;
        bild.rgb
            .par_chunks_mut(breite)
            .zip(nachbar.par_chunks_mut(breite))
            .zip(zeugenenergie.par_chunks_mut(breite))
            .zip(gewaehlt.par_chunks_mut(breite))
            .zip(summe.par_chunks_mut(breite))
            .zip(boden.par_chunks_mut(breite))
            .enumerate()
            .try_for_each(
                |(y, (((((row, zeuge), energie), gewaehlt), summe), boden))| -> Result<(), StaplerFehler> {
                    if f.abgebrochen() {
                        return Err(StaplerFehler::Abgebrochen);
                    }
                    for x in 0..breite {
                        let q = prior.rgb[(y / 4).min(prior.hoehe - 1) * prior.breite
                            + (x / 4).min(prior.breite - 1)];
                        let i = y * bild.breite + x;
                        let (pixel, tief) = if let Some(band) = &feinband {
                            let up = pyramide::expand(&source, x, y);
                            (std::array::from_fn(|c| band.rgb[i][c] + up[c]), lum(up))
                        } else {
                            (source.rgb[i], lum(source.rgb[i]))
                        };
                        if q[0] as usize == k {
                            zeuge[x] = pixel;
                            if let Some(band) = &feinband {
                                energie[x] = energy(band, x, y) as f32;
                            }
                        }
                        for (b, v) in boden[x].iter_mut().zip(pixel) {
                            *b = b.min(v);
                        }
                        // Verglichen und gemittelt wird auf die mittlere Grundhelligkeit
                        // der Quellen bezogen (siehe `Grundfeld`).
                        let gewinn = dunkel.feld.gewinn(k, x, y);
                        let pixel = pixel.map(|v| v / gewinn);
                        let g = dunkel.gewicht(k, i, tief / gewinn as f64);
                        if g > 0.0 {
                            for (z, v) in row[x].iter_mut().zip(pixel) {
                                *z += g * v;
                            }
                            summe[x].summe += g;
                            gewaehlt[x] = true;
                        }
                        // Dunkelstes Pixel wie bisher, mit derselben Gleichstandsregel.
                        let alt = summe[x].dunkelst;
                        let cmp = lum(pixel)
                            .total_cmp(&lum(alt))
                            .then_with(|| pixel[0].total_cmp(&alt[0]))
                            .then_with(|| pixel[1].total_cmp(&alt[1]))
                            .then_with(|| pixel[2].total_cmp(&alt[2]));
                        if k == 0 || cmp.is_lt() {
                            summe[x].dunkelst = pixel;
                            summe[x].quelle = k as u32;
                        }
                    }
                    Ok(())
                },
            )?;
        if std::env::var_os("FOKUS_FUSION_DIAGNOSE").is_some() {
            let mut diagnose = if let Some(band) = &feinband {
                band.clone()
            } else {
                source.clone()
            };
            if feinband.is_some() {
                diagnose
                    .rgb
                    .par_chunks_mut(breite)
                    .enumerate()
                    .for_each(|(y, row)| {
                        for (x, pixel) in row.iter_mut().enumerate() {
                            let up = pyramide::expand(&source, x, y);
                            for c in 0..3 {
                                pixel[c] += up[c];
                            }
                        }
                    });
            }
            crate::messung::bild(&format!("quelle-{k:02}"), &diagnose)?;
        }
    }
    bild.rgb
        .par_iter_mut()
        .zip(summe.par_iter())
        .for_each(|(p, s)| *p = dunkel.ziel(*p, s));
    drop((dunkel, summe));
    // Komposit und Korrekturziel nach unten begrenzen; die spätere Mischung beider ist
    // konvex und bleibt damit über dem Boden.
    begrenzen(&mut original, &boden);
    begrenzen(&mut bild.rgb, &boden);
    drop(boden);
    crate::messung::zeit("Hintergrund_Quellen", phase);
    crate::messung::bild("dunkel", bild)?;
    if std::env::var_os("FOKUS_FUSION_DIAGNOSE").is_some() {
        crate::messung::bild(
            "zeuge",
            &Bild {
                breite: bild.breite,
                hoehe: bild.hoehe,
                rgb: nachbar.clone(),
            },
        )?;
    }
    let phase = Instant::now();
    // Die Zellkarte ist nur ein Prior. Ein dunkler Schärfezeuge kann einen
    // glatten Helligkeitsüberschuss im Grundkomposit auch innerhalb einer
    // fälschlich geschützten Zelle widerlegen. Feine Motivkanten senken den
    // Beleg stetig; ein bloß hellerer Pixel ist noch kein Defokussaum.
    let originalbild = Bild {
        breite: bild.breite,
        hoehe: bild.hoehe,
        rgb: original.clone(),
    };
    let half = pyramide::halb(&originalbild);
    let mut band = originalbild;
    for y in 0..bild.hoehe {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        for x in 0..bild.breite {
            let i = y * bild.breite + x;
            let up = pyramide::expand(&half, x, y);
            band.rgb[i] = std::array::from_fn(|c| original[i][c] - up[c]);
        }
    }
    drop(half);
    let mut input = vec![0.0_f32; original.len()];
    for y in 0..bild.hoehe {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        for x in 0..bild.breite {
            let i = y * bild.breite + x;
            let q = prior.rgb
                [(y / 4).min(prior.hoehe - 1) * prior.breite + (x / 4).min(prior.breite - 1)];
            let noise = rauschen[q[0] as usize].max(1e-14);
            let delta = (lum(original[i]) - lum(nachbar[i])).max(0.0);
            let grund = 1.0
                - ((lum(nachbar[i]) - lum(bild.rgb[i])) / (delta + 3.0 * noise.sqrt()))
                    .clamp(0.0, 1.0);
            let glatt = delta * delta / (delta * delta + 25.0 * energy(&band, x, y) + 9.0 * noise);
            let fehlend = 25.0 * noise / (zeugenenergie[i] as f64 + 25.0 * noise);
            input[i] = (q[1] as f64).max(grund * glatt * fehlend) as f32;
        }
    }
    crate::messung::karte("input", &input, bild.breite, bild.hoehe)?;
    crate::messung::zeit("Hintergrund_Beleg", phase);
    let phase = Instant::now();
    drop((band, zeugenenergie));
    // Das Grundkomposit führt den Filter; bild enthält derzeit die dunkle Quelle.
    let guide = Bild {
        breite: bild.breite,
        hoehe: bild.hoehe,
        rgb: original.clone(),
    };
    let [gewicht] = korrekturgewichte(&guide, [&input], hell, f)?;
    crate::messung::zeit("Guided_Filter", phase);
    crate::messung::karte("gewicht", &gewicht, bild.breite, bild.hoehe)?;
    drop((guide, input));
    let mut korrigiert = vec![false; bild.rgb.len()];
    for y in 0..bild.hoehe {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        for x in 0..bild.breite {
            let i = y * bild.breite + x;
            if !gewaehlt[i] {
                continue;
            }
            // Das Korrekturziel wird pixelweise über alle Quellen bestimmt.
            // Kein Zellindex schaltet mehr zwischen zwei Zielbildern um.
            let pixel = bild.rgb[i];
            // Einzelne helle Haare erhalten ihre Pyramidenfusion auch in einer
            // überwiegend unsicheren Viertelzelle.
            let detail =
                ((0.25 * hell - lum(original[i])) / (0.15 * hell).max(1e-16)).clamp(0.0, 1.0);
            let t = detail * gewicht[i] as f64;
            let weight = staerke * t * t * (3.0 - 2.0 * t);
            korrigiert[i] = weight > 0.0;
            bild.rgb[i] = std::array::from_fn(|c| {
                ((1.0 - weight) * original[i][c] as f64 + weight * pixel[c] as f64) as f32
            });
        }
    }
    crate::messung::bild("ergebnis", bild)?;
    Ok(korrigiert)
}

/// Gauß-Stufe `stufe` einer Quelle (alle Tiefenkarteänder ab dieser Stufe), aus den gespeicherten
/// Tiefenkarteändern rekonstruiert; höchstens die gröbste Stufe. Stufe 1 ist alles außer dem
/// feinsten Band; bei einer Pyramide aus nur einer Ebene das Bild selbst.
fn grund_rekonstruieren(
    p: &[Ebene],
    stufe: usize,
    f: &dyn Fortschritt,
) -> Result<Bild, StaplerFehler> {
    let mut source = p
        .last()
        .ok_or_else(|| crate::profil::fehler("Leere Pyramide"))?
        .lesen()?;
    for level in (stufe.max(1)..p.len() - 1).rev() {
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
        let mut band = p[level].lesen()?;
        band.rgb
            .par_chunks_mut(band.breite)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, pixel) in row.iter_mut().enumerate() {
                    let up = pyramide::expand(&source, x, y);
                    for (v, u) in pixel.iter_mut().zip(up) {
                        *v += u;
                    }
                }
            });
        source = band;
    }
    Ok(source)
}

/// Untergrenze des Ergebnisses: je Pixel und Kanal das Minimum aller Quellen.
///
/// Die Laplace-Rekonstruktion kann Tiefenkarteänder verschiedener Quellen so mischen, dass der
/// Wert unter jeder Quelle liegt, bis ins Negative. Liegt eine Quelle falsch (bei
/// Reihe 3 die um 30 % Fokusatmung unausgerichtete letzte Aufnahme), entstehen so
/// schwarze Flecken mit Farbsäumen (dort 6 696 negative Pixel in 256 × 256). Kein
/// Quellbild zeigt an dieser Stelle einen so dunklen Wert; der Stapel darf es auch
/// nicht. Nach oben wird nicht begrenzt: Dort trägt die schärfste Quelle echten
/// Kantenkontrast, und Lichthöfe behandelt die Hintergrundkorrektur.
pub(super) fn boden_anwenden(
    bild: &mut Bild,
    quellen: &[Vec<Ebene>],
    f: &dyn Fortschritt,
) -> Result<(), StaplerFehler> {
    let phase = Instant::now();
    let mut boden = vec![[f32::INFINITY; 3]; bild.rgb.len()];
    let breite = bild.breite;
    for p in quellen {
        let source = grund_rekonstruieren(p, 1, f)?;
        let feinband = if p.len() > 1 {
            Some(p[0].lesen()?)
        } else {
            None
        };
        boden
            .par_chunks_mut(breite)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, b) in row.iter_mut().enumerate() {
                    let pixel = if let Some(band) = &feinband {
                        let up = pyramide::expand(&source, x, y);
                        std::array::from_fn(|c| band.rgb[y * breite + x][c] + up[c])
                    } else {
                        source.rgb[y * breite + x]
                    };
                    for (v, q) in b.iter_mut().zip(pixel) {
                        *v = v.min(q);
                    }
                }
            });
        if f.abgebrochen() {
            return Err(StaplerFehler::Abgebrochen);
        }
    }
    begrenzen(&mut bild.rgb, &boden);
    crate::messung::zeit("Quellboden", phase);
    Ok(())
}

/// Kanalweise `max(wert, boden)`.
fn begrenzen(werte: &mut [[f32; 3]], boden: &[[f32; 3]]) {
    werte
        .par_iter_mut()
        .zip(boden.par_iter())
        .for_each(|(v, b)| {
            for (x, u) in v.iter_mut().zip(b) {
                *x = x.max(*u);
            }
        });
}

/// Grundhelligkeit jeder Quelle bezogen auf das Mittel aller Quellen, als grobes Gitter.
///
/// Die Quellen einer Reihe sind nicht gleich hell. Bei Reihe 3 ist der Grund an
/// derselben Stelle des Ergebnisses in der letzten Aufnahme je nach Bildort um 16 bis
/// 55 % (sRGB-Wert) heller als in der ersten: Bei 30 % Fokusatmung liegt eine Bildecke
/// der Referenz in der ersten Aufnahme in der Sensorecke, in der letzten bei 70 % des
/// Radius, also mit weniger Vignettierung; dazu kommt die Belichtung. Die
/// Hintergrundkorrektur hielt diese Unterschiede für Lichthöfe und nahm im Grund die
/// dunkelste, also am stärksten vignettierte Aufnahme (Grund 10 % unter dem Quellmittel).
///
/// Unschärfe verteilt Licht nur um. Auf einer Skala weit über dem Unschärfekreis zeigt
/// jede Fokuslage dieselbe Helligkeit; was dort abweicht, ist Vignettierung oder
/// Belichtung. Das Gitter ist die Gauß-Stufe [`GRUNDFELD_STUFE`] (Zellen von 256 px),
/// bilinear angewendet; bis 1024 px längster Kante gibt es sie nicht, das Feld bleibt
/// dann neutral. Ein Lichthof ist viel kleiner und bleibt im Vergleich erhalten.
struct Grundfeld {
    breite: usize,
    hoehe: usize,
    /// Ausgabepixel je Gitterzelle (2^Stufe); 0 bei neutralem Feld.
    schritt: f64,
    /// Je Quelle Gitterwerte Quelle ÷ Mittel, begrenzt auf [0,5; 2].
    gewinn: Vec<Vec<f32>>,
}
/// Stufe des [`Grundfeld`]s: 2^8 = 256 Ausgabepixel je Zelle, weit über den Lichthöfen der
/// Prüfstandsreihen (bis etwa 60 px), weit unter dem Verlauf der Vignettierung (Bildmaß).
const GRUNDFELD_STUFE: usize = 8;
impl Grundfeld {
    fn neu(quellen: &[Vec<Ebene>], f: &dyn Fortschritt) -> Result<Self, StaplerFehler> {
        // Ohne Stufe 8 (die Pyramide endet bei höchstens 8 px langer Kante, Stufe 8 gibt es
        // also erst ab 1025 px längster Kante) wären die Zellen nicht sicher größer als die
        // Lichthöfe der Prüfstandsreihen (bis etwa 60 px); dann bleibt das Feld neutral.
        // Gewichtet und Tiefenkarte haben eine eigene Grenze (512 px kürzeste Kante, Zellen von 256 px).
        let stufe = GRUNDFELD_STUFE;
        if quellen.len() < 2 || quellen.first().is_none_or(|p| p.len() <= stufe) {
            return Ok(Self {
                breite: 0,
                hoehe: 0,
                schritt: 0.0,
                gewinn: Vec::new(),
            });
        }
        let mut felder = Vec::with_capacity(quellen.len());
        let (mut breite, mut hoehe) = (0, 0);
        for p in quellen {
            let g = grund_rekonstruieren(p, stufe, f)?;
            (breite, hoehe) = (g.breite, g.hoehe);
            felder.push(g.rgb.iter().map(|v| lum(*v)).collect::<Vec<f64>>());
        }
        if felder.iter().any(|v| v.len() != breite * hoehe) {
            return Err(crate::profil::fehler("Ungleiche Pyramiden"));
        }
        let n = felder.len() as f64;
        let mittel: Vec<f64> = (0..breite * hoehe)
            .map(|j| felder.iter().map(|v| v[j]).sum::<f64>() / n)
            .collect();
        // Sockel gegen Division durch fast null in schwarzen Gebieten: 1 % des mittleren
        // Grundpegels.
        let sockel = 0.01 * mittel.iter().sum::<f64>() / mittel.len() as f64 + 1e-12;
        let gewinn = felder
            .iter()
            .map(|v| {
                v.iter()
                    .zip(&mittel)
                    .map(|(q, m)| (((q + sockel) / (m + sockel)).clamp(0.5, 2.0)) as f32)
                    .collect()
            })
            .collect();
        Ok(Self {
            breite,
            hoehe,
            schritt: (1usize << stufe) as f64,
            gewinn,
        })
    }
    /// Gewinn der Quelle `k` am Ausgabepixel (x, y), bilinear zwischen den Zellmitten
    /// (Gitterpunkt j liegt bei Ausgabepixel j · 2^Stufe).
    fn gewinn(&self, k: usize, x: usize, y: usize) -> f32 {
        let Some(g) = self.gewinn.get(k) else {
            return 1.0;
        };
        let lage = |v: usize, n: usize| {
            let u = (v as f64 / self.schritt).min((n - 1) as f64);
            let i = (u.floor() as usize).min(n - 1);
            (i, (i + 1).min(n - 1), (u - i as f64) as f32)
        };
        let (x0, x1, fx) = lage(x, self.breite);
        let (y0, y1, fy) = lage(y, self.hoehe);
        let z = |yy: usize, xx: usize| g[yy * self.breite + xx];
        let oben = z(y0, x0) + fx * (z(y0, x1) - z(y0, x0));
        let unten = z(y1, x0) + fx * (z(y1, x1) - z(y1, x0));
        oben + fy * (unten - oben)
    }
}

/// Ziel der Hintergrundkorrektur: die dunklen Quellen, nicht das dunkelste Rauschen.
///
/// Bisher war das Ziel je Pixel die dunkelste Quelle. Das Minimum von N verrauschten
/// Werten liegt aber systematisch unter ihrem Mittel (bei 18 Quellen etwa 1,8 σ), und
/// so wurde der glatte Grund dunkler als jedes einzelne Quellbild (Reihe 2,
/// Hintergrundausschnitt linear: 0,00134 gegen Quellen 0,00166 bis 0,00205).
///
/// Jetzt wird die Helligkeit der Quellen im Tiefpass verglichen: Gauß-Stufe 1, auf das
/// Ausgaberaster erweitert (dieselbe Größe, die die Quelle selbst ohne ihr feinstes Band
/// zeigt). Sie trägt einen Bruchteil des Pixelrauschens, verschiebt eine Kante aber nur
/// um etwa ein Pixel. Gemittelt werden die vollen Pixel aller Quellen, deren Tiefpass
/// höchstens eine Schwelle über dem dunkelsten liegt, linear abnehmend gewichtet. Die
/// Schwelle ist `SCHWELLE_FAKTOR` · √Rauschvarianz der Quelle (dieselbe Rauschgröße,
/// mit der `feinprior` dunkle Zeugen vergleicht). Ein Lichthof hebt den Tiefpass über
/// die Schwelle und bleibt ausgeschlossen; im glatten Grund zählen alle Quellen. Ohne
/// Rauschen ist das Ziel wie bisher die dunkelste Quelle (Gleichstand gemittelt).
///
/// Verglichen und gemittelt werden Tiefpass und Pixel jeder Quelle geteilt durch ihr
/// [`Grundfeld`]: Vignettierung und Belichtung sind keine Lichthöfe. Das Ziel liegt damit
/// auf der mittleren Grundhelligkeit der Quellen.
struct DunklerGrund {
    /// Kleinster auf die Grundhelligkeit bezogener Tiefpass über alle Quellen, je
    /// Ausgabepixel.
    minimum: Vec<f32>,
    schwelle: Vec<f64>,
    feld: Grundfeld,
}
/// Je Ausgabepixel: Gewichtssumme des Mittels und dunkelstes Quellpixel.
#[derive(Clone, Copy, Default)]
struct Sammler {
    summe: f32,
    dunkelst: [f32; 3],
    quelle: u32,
}
/// Siehe [`DunklerGrund`]. Derselbe Faktor, mit dem `feinprior` dunkle Zeugen gegen das
/// Rauschen vergleicht. Ohne [`Grundfeld`] brauchte es am Prüfstand 6, weil die echte
/// Helligkeitsstreuung der Quellen (Vignettierung, Belichtung) den Grund sonst zu den
/// dunkelsten Quellen zog; diese Streuung gleicht jetzt das Grundfeld aus.
const SCHWELLE_FAKTOR: f64 = 3.0;
/// Siehe [`DunklerGrund::ziel`]: Grenze für den Übergang auf das dunkelste Pixel in
/// Vielfachen der Schwelle.
const WAECHTER_FAKTOR: f64 = 1.0;
impl DunklerGrund {
    fn neu(
        w: usize,
        h: usize,
        rauschen: &[f64],
        quellen: &[Vec<Ebene>],
        f: &dyn Fortschritt,
    ) -> Result<Self, StaplerFehler> {
        let feld = Grundfeld::neu(quellen, f)?;
        let mut minimum = vec![f32::INFINITY; w * h];
        for (k, p) in quellen.iter().enumerate() {
            let source = grund_rekonstruieren(p, 1, f)?;
            let erweitern = p.len() > 1;
            let feld = &feld;
            minimum.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
                for (x, m) in row.iter_mut().enumerate() {
                    let tief = if erweitern {
                        lum(pyramide::expand(&source, x, y))
                    } else {
                        lum(source.rgb[y * w + x])
                    };
                    *m = m.min((tief / feld.gewinn(k, x, y) as f64) as f32);
                }
            });
        }
        let schwelle = (0..quellen.len())
            .map(|k| SCHWELLE_FAKTOR * rauschen.get(k).copied().unwrap_or(0.0).max(0.0).sqrt())
            .collect();
        Ok(Self {
            minimum,
            schwelle,
            feld,
        })
    }
    /// Korrekturziel aus gewichteter Summe `p` und Sammler. Der Tiefpass verschiebt
    /// eine harte Kante um etwa ein Pixel: Direkt neben einer hellen scharfen Kante ist
    /// dort eine defokussierte Quelle im Tiefpass dunkler als die scharfe, obwohl ihr
    /// Pixel den Lichthof trägt. Liegt das Mittel deshalb um mehr als die Schwelle der
    /// dunkelsten Quelle über dem dunkelsten Pixel, geht das Ziel stetig (bis zur
    /// doppelten Schwelle) auf das dunkelste Pixel über. Im glatten Grund liegt das
    /// Mittel nur um die Rauschverzerrung des Minimums (≈ 2 σ) darüber, darunter bleibt
    /// es beim Mittel.
    fn ziel(&self, p: [f32; 3], s: &Sammler) -> [f32; 3] {
        if s.summe <= 0.0 {
            return s.dunkelst;
        }
        let mittel = p.map(|v| v / s.summe);
        let abstand = lum(mittel) - lum(s.dunkelst);
        let grenze = self.schwelle.get(s.quelle as usize).copied().unwrap_or(0.0) * WAECHTER_FAKTOR;
        let anteil = if grenze > 0.0 {
            (abstand / grenze - 1.0).clamp(0.0, 1.0)
        } else if abstand > 0.0 {
            1.0
        } else {
            0.0
        };
        std::array::from_fn(|c| {
            (mittel[c] as f64 + anteil * (s.dunkelst[c] as f64 - mittel[c] as f64)) as f32
        })
    }
    /// Gewicht der Quelle `k` mit Tiefpass `tief` am Pixel `i`: 1 für die dunkelste,
    /// linear fallend bis 0 an der Schwelle über ihr.
    fn gewicht(&self, k: usize, i: usize, tief: f64) -> f32 {
        let abstand = (tief as f32 - self.minimum[i]).max(0.0) as f64;
        let s = self.schwelle[k];
        if s > 0.0 {
            (1.0 - abstand / s).max(0.0) as f32
        } else if abstand > 0.0 {
            0.0
        } else {
            1.0
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Grund: Testcode (CONTRIBUTING.md erlaubt unwrap in Tests).
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// Zwei Quellen; die zweite ist zur rechten Bildkante hin heller (Vignettierung).
    fn feld(w: usize, h: usize) -> Grundfeld {
        let ordner =
            std::env::temp_dir().join(format!("grundfeld-c-{w}x{h}-{}", std::process::id()));
        std::fs::create_dir_all(&ordner).unwrap();
        let quellen: Vec<Vec<Ebene>> = (0..2)
            .map(|k| {
                let b = Bild {
                    breite: w,
                    hoehe: h,
                    rgb: (0..w * h)
                        .map(|i| {
                            let v = 0.2 * (1.0 + 0.3 * k as f32 * (i % w) as f32 / w as f32);
                            [v, v, v]
                        })
                        .collect(),
                };
                pyramide::speichern(b, &ordner, k).unwrap()
            })
            .collect();
        let feld = Grundfeld::neu(&quellen, &AtomicBool::new(false)).unwrap();
        std::fs::remove_dir_all(&ordner).unwrap();
        feld
    }

    /// Bei der Pyramide ist das Grundfeld bis 1024 px längster Kante neutral (es braucht
    /// Gauß-Stufe 8, Zellen von 256 px), ab 1025 px wirkt es. Hält die Grenze fest.
    #[test]
    fn grundfeld_pyramide_ab_1025_px_laengster_kante() {
        let f = feld(1025, 64);
        assert!(f.schritt > 0.0, "Grundfeld neutral bei 1025 px");
        let rechts = f.breite - 1;
        assert!(f.gewinn[1][rechts] > f.gewinn[0][rechts]);
        let g = feld(1024, 64);
        assert!(
            g.schritt == 0.0 && g.gewinn.is_empty(),
            "bis 1024 px neutral"
        );
    }
}
