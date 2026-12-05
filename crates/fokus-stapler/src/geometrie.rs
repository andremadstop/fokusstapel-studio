//! Zentrierte Abbildung vom Referenzbild ins Quellbild, Koordinaten in Pixeln.
mod ecc;
mod warp;
use crate::{profil::fehler, Bild, StaplerFehler};
pub use ecc::{
    ecc, registrieren, registrieren_mit, Grenzen, Registrierung, Residuum, GRENZE_VERLETZT,
};
use serde::{Deserialize, Serialize};
pub use warp::{projekt_rahmen, rahmen, warp, warp_mit_pool, Rahmen};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Aehnlichkeit {
    pub a: f64,
    pub b: f64,
    pub tx: f64,
    pub ty: f64,
}
impl Default for Aehnlichkeit {
    fn default() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            tx: 0.0,
            ty: 0.0,
        }
    }
}
/// Versatz `c` der mittenzentrierten Koordinaten zwischen einer durch `faktor`-faches
/// Halbieren (`pyramide::halb`) entstandenen Ansicht und dem Original, je Achse:
/// `x_c = faktor · u_c + c`. Bei gerader Kante auf allen Stufen ist `c = −(faktor − 1)/2`,
/// bei ungerader Kante 0.
pub fn vorschau_versatz(native: [usize; 2], vorschau: [usize; 2], faktor: f64) -> [f64; 2] {
    [0, 1].map(|k| (faktor * (vorschau[k] as f64 - 1.0) - (native[k] as f64 - 1.0)) / 2.0)
}
impl Aehnlichkeit {
    pub fn punkt(self, p: [f64; 2]) -> [f64; 2] {
        [
            self.a * p[0] - self.b * p[1] + self.tx,
            self.b * p[0] + self.a * p[1] + self.ty,
        ]
    }
    pub fn massstab(self) -> f64 {
        self.a.hypot(self.b)
    }
    pub fn invers(self) -> Self {
        let d = self.a * self.a + self.b * self.b;
        Self {
            a: self.a / d,
            b: -self.b / d,
            tx: -(self.a * self.tx + self.b * self.ty) / d,
            ty: (self.b * self.tx - self.a * self.ty) / d,
        }
    }
    /// Rechnet eine in der verkleinerten Ausrichtungsansicht gemessene Abbildung auf
    /// volle Auflösung um. `pyramide::halb` legt Pixel `u` der Ansicht auf Pixel `F·u`
    /// des Originals; in mittenzentrierten Koordinaten gilt also `x = F·u + c` mit dem
    /// Versatz `c` aus [`vorschau_versatz`]. Daraus folgt `x' = A·x + F·t + (I − A)·c`;
    /// nur `t` zu skalieren ließe bei Maßstab oder Drehung ≠ 1 einen Versatz `(A − I)·c`.
    pub fn auf_voll(self, faktor: f64, c: [f64; 2]) -> Self {
        let rest = self.rest(c);
        Self {
            tx: faktor * self.tx + rest[0],
            ty: faktor * self.ty + rest[1],
            ..self
        }
    }
    /// Umkehrung von [`Aehnlichkeit::auf_voll`]: volle Auflösung → Ausrichtungsansicht.
    pub fn auf_vorschau(self, faktor: f64, c: [f64; 2]) -> Self {
        let rest = self.rest(c);
        Self {
            tx: (self.tx - rest[0]) / faktor,
            ty: (self.ty - rest[1]) / faktor,
            ..self
        }
    }
    /// `(I − A)·c`
    fn rest(self, c: [f64; 2]) -> [f64; 2] {
        [
            (1.0 - self.a) * c[0] + self.b * c[1],
            -self.b * c[0] + (1.0 - self.a) * c[1],
        ]
    }
    /// self nach vorher (Referenz → vorheriges Bild → aktuelles Bild).
    pub fn nach(self, vorher: Self) -> Self {
        let t = self.punkt([vorher.tx, vorher.ty]);
        Self {
            a: self.a * vorher.a - self.b * vorher.b,
            b: self.b * vorher.a + self.a * vorher.b,
            tx: t[0],
            ty: t[1],
        }
    }
    pub fn pruefen(self) -> Result<(), StaplerFehler> {
        if [self.a, self.b, self.tx, self.ty]
            .iter()
            .any(|v| !v.is_finite())
            || self.massstab() < 0.01
            || self.massstab() > 100.0
        {
            return Err(fehler("Ungültige Ähnlichkeit"));
        }
        Ok(())
    }
}
#[derive(Clone)]
pub(crate) struct Grau {
    pub w: usize,
    pub h: usize,
    pub p: Vec<f64>,
}
impl Grau {
    pub fn bild(b: &Bild) -> Result<Self, StaplerFehler> {
        b.pruefen()?;
        Ok(Self {
            w: b.breite,
            h: b.hoehe,
            p: b.rgb
                .iter()
                .map(|c| 0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64)
                .collect(),
        })
    }
    pub fn halb(&self) -> Self {
        let (w, h) = (self.w / 2, self.h / 2);
        let p = (0..w * h)
            .map(|i| {
                let j = 2 * (i / w) * self.w + 2 * (i % w);
                (self.p[j] + self.p[j + 1] + self.p[j + self.w] + self.p[j + self.w + 1]) * 0.25
            })
            .collect();
        Self { w, h, p }
    }
    pub fn wert(&self, x: f64, y: f64) -> Option<f64> {
        if x < 0.0 || y < 0.0 || x >= (self.w - 1) as f64 || y >= (self.h - 1) as f64 {
            return None;
        }
        let (ix, iy) = (x as usize, y as usize);
        let (dx, dy) = (x - ix as f64, y - iy as f64);
        let i = iy * self.w + ix;
        Some(
            (1.0 - dy) * ((1.0 - dx) * self.p[i] + dx * self.p[i + 1])
                + dy * ((1.0 - dx) * self.p[i + self.w] + dx * self.p[i + self.w + 1]),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pyramide::halb;

    /// Bild, dessen Kanäle 0 und 1 die mittenzentrierte x- bzw. y-Koordinate tragen.
    fn koordinatenbild(w: usize, h: usize) -> Bild {
        let (cx, cy) = ((w - 1) as f32 / 2.0, (h - 1) as f32 / 2.0);
        Bild {
            breite: w,
            hoehe: h,
            rgb: (0..w * h)
                .map(|i| [(i % w) as f32 - cx, (i / w) as f32 - cy, 0.0])
                .collect(),
        }
    }

    /// Prüft die Umrechnung Ansicht → volle Auflösung gegen das, was `halb` wirklich
    /// tut: Nach dem Halbieren trägt jedes innere Pixel der Ansicht die volle,
    /// mittenzentrierte Koordinate seines Orts. Eine in der Ansicht gemessene Abbildung
    /// muss nach `auf_voll` dieselben Orte aufeinander abbilden.
    fn pruefen(w: usize, h: usize, erwarteter_versatz: [f64; 2]) {
        let mut b = koordinatenbild(w, h);
        let mut faktor = 1.0;
        for _ in 0..3 {
            b = halb(&b);
            faktor *= 2.0;
        }
        let (vw, vh) = (b.breite, b.hoehe);
        let versatz = vorschau_versatz([w, h], [vw, vh], faktor);
        assert_eq!(versatz, erwarteter_versatz);
        let (s, winkel) = (1.05_f64, 2.0_f64.to_radians());
        let t = Aehnlichkeit {
            a: s * winkel.cos(),
            b: s * winkel.sin(),
            tx: 0.6,
            ty: -0.4,
        };
        let voll = t.auf_voll(faktor, versatz);
        let mut naiv_max = 0.0_f64;
        for y in 2..vh - 2 {
            for x in 2..vw - 2 {
                let u = [
                    x as f64 - (vw - 1) as f64 / 2.0,
                    y as f64 - (vh - 1) as f64 / 2.0,
                ];
                let wert = b.rgb[y * vw + x];
                // Gemessener Ort des Pixels in voller Auflösung, aus `halb` selbst.
                let x_voll = [f64::from(wert[0]), f64::from(wert[1])];
                let c = [x_voll[0] - faktor * u[0], x_voll[1] - faktor * u[1]];
                assert!((c[0] - versatz[0]).abs() < 1e-3 && (c[1] - versatz[1]).abs() < 1e-3);
                let v = t.punkt(u);
                let soll = [faktor * v[0] + c[0], faktor * v[1] + c[1]];
                let ist = voll.punkt(x_voll);
                assert!(
                    (ist[0] - soll[0]).abs() < 1e-3 && (ist[1] - soll[1]).abs() < 1e-3,
                    "{ist:?} statt {soll:?}"
                );
                let naiv = Aehnlichkeit {
                    tx: t.tx * faktor,
                    ty: t.ty * faktor,
                    ..t
                }
                .punkt(x_voll);
                naiv_max = naiv_max.max((naiv[0] - soll[0]).hypot(naiv[1] - soll[1]));
            }
        }
        // Gegenprobe: Ohne (I − A)·c verfehlt die Umrechnung bei gerader Kante die Orte.
        if versatz != [0.0, 0.0] {
            assert!(naiv_max > 0.1, "Gegenprobe greift nicht: {naiv_max}");
        }
        let zurueck = voll.auf_vorschau(faktor, versatz);
        assert!((zurueck.tx - t.tx).abs() < 1e-12 && (zurueck.ty - t.ty).abs() < 1e-12);
    }

    #[test]
    fn umrechnung_auf_volle_aufloesung_gerade_kante() {
        pruefen(64, 48, [-3.5, -3.5]);
    }

    #[test]
    fn umrechnung_auf_volle_aufloesung_ungerade_kante() {
        pruefen(65, 49, [0.0, 0.0]);
    }
}
