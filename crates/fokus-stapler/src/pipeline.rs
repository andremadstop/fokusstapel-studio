//! Gerätefreie Dateipipeline; Arbeitsordner bleibt bei Abbruch zur Diagnose erhalten.
/// Quellbilder eines fertigen Laufs in Ergebnisgeometrie (für die Retusche).
pub mod ausgerichtet;
mod ausrichten;
mod cache;
mod eingabe;
mod methoden;
pub mod speicher;
use crate::{
    atomar::{veroeffentlichen, Rueckfall},
    geometrie::{self, Aehnlichkeit, Grenzen, Rahmen, Registrierung},
    profil::{fehler, Profil},
    pyramide::{self, Ebene},
    Ausgabe, Bild, Exif, StaplerFehler,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

#[derive(Debug, Clone)]
pub struct Reihe {
    pub bilder: Vec<PathBuf>,
    pub startschritt: Option<u32>,
    pub inkrement: Option<u8>,
    pub profil: Option<Profil>,
}
impl Reihe {
    pub fn lesen(p: &Path) -> Result<Self, StaplerFehler> {
        Ok(Self {
            bilder: crate::reihe::dateien(&eingabe::reihenpfad(p)?)?,
            startschritt: None,
            inkrement: None,
            profil: None,
        })
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub alpha: f64,
    pub k_ebene: usize,
    pub k_tiefe: usize,
    pub tiefe_radius: usize,
    /// Linearer Schwellwert im feinsten Band; Standard aus.
    pub grit_sigma: f64,
    /// Stärke der direkten Hintergrundkorrektur, 0 = aus, 1 = vollständig.
    #[serde(default = "voller_hintergrundschutz")]
    pub hintergrund_schutz: f64,
    /// Schwache Feintextur zusätzlich schützen; false ist konservativer.
    /// Die Korrekturgewichte bleiben auch ohne Texturschutz pixelweise geglättet.
    #[serde(default = "texturschutz_an")]
    pub textur_schutz: bool,
    /// Zusätzlicher Konturbeleg der Hintergrundkorrektur; Standard aus wegen gemessenem
    /// Detailverlust.
    #[serde(default)]
    pub kontur_korrektur: bool,
    /// Experimenteller Koeffizientenwächter gegen Lichthöfe, Standard aus.
    #[serde(default)]
    pub lichthof_waechter: bool,
    /// Verfahren Gewichtet und Tiefenkarte: Halbbreite des Fensters der Schärfe-/Kontrastmessung in Pixeln (1 bis 64).
    #[serde(default = "standard_fenster_radius")]
    pub fenster_radius: usize,
    /// Verfahren Gewichtet und Tiefenkarte: Halbbreite der Glättung von Gewichten bzw. Tiefenkarte in Pixeln (0 bis 20).
    #[serde(default = "standard_glaettung")]
    pub glaettung: usize,
}
fn texturschutz_an() -> bool {
    true
}
fn standard_fenster_radius() -> usize {
    8
}
fn standard_glaettung() -> usize {
    4
}
fn ausrichten_an() -> bool {
    true
}
fn voller_hintergrundschutz() -> f64 {
    1.0
}
impl Default for Parameter {
    fn default() -> Self {
        Self {
            alpha: 0.75,
            k_ebene: 2,
            k_tiefe: 2,
            tiefe_radius: 15,
            grit_sigma: 0.0,
            hintergrund_schutz: 1.0,
            textur_schutz: true,
            kontur_korrektur: false,
            lichthof_waechter: false,
            fenster_radius: standard_fenster_radius(),
            glaettung: standard_glaettung(),
        }
    }
}
/// Fusionsverfahren der Engine. Die drei Methoden der Oberfläche sind `Pyramide`,
/// `Gewichtet` und `Tiefenkarte`; `Tiefe` und `Kombination` sind experimentelle
/// Diagnosen, die auf der Pyramide aufbauen und das reguläre Bild nicht ändern.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verfahren {
    /// Laplace-Pyramide: feinste Details aus allen Quellen.
    #[default]
    #[serde(rename = "pyramide")]
    Pyramide,
    /// Diagnose: relative Tiefe aus der Feinbandwahl der Pyramide.
    #[serde(rename = "tiefe")]
    Tiefe,
    #[serde(rename = "pyramide,tiefe")]
    PyramideTiefe,
    /// Diagnose: Tiefenflächen mit sicherem Beleg, sonst Pyramide.
    #[serde(rename = "kombination")]
    Kombination,
    #[serde(rename = "pyramide,kombination")]
    PyramideKombination,
    #[serde(rename = "tiefe,kombination")]
    TiefeKombination,
    #[serde(rename = "pyramide,tiefe,kombination")]
    PyramideTiefeKombination,
    /// Gewichtete Mischung nach lokalem Kontrast, eigener Bildlieferant.
    #[serde(rename = "gewichtet")]
    Gewichtet,
    /// Tiefenkarte: je Pixel die schärfste Quelle, eigener Bildlieferant mit `tiefe16.tiff`.
    #[serde(rename = "tiefenkarte")]
    Tiefenkarte,
}
impl Verfahren {
    /// Gewichtet und Tiefenkarte liefern ihr Bild selbst; Pyramide und Diagnosen laufen nicht.
    pub fn eigenes_bild(self) -> bool {
        matches!(self, Self::Gewichtet | Self::Tiefenkarte)
    }
    /// Verfahren, die zusätzlich die experimentelle Tiefendiagnose rechnen.
    pub fn mit_tiefe(self) -> bool {
        !matches!(self, Self::Pyramide | Self::Gewichtet | Self::Tiefenkarte)
    }
    pub fn mit_kombination(self) -> bool {
        matches!(
            self,
            Self::Kombination
                | Self::PyramideKombination
                | Self::TiefeKombination
                | Self::PyramideTiefeKombination
        )
    }
    pub fn mit_tiefenbild(self) -> bool {
        matches!(
            self,
            Self::PyramideTiefe | Self::TiefeKombination | Self::PyramideTiefeKombination
        )
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Optionen {
    #[serde(default)]
    pub verfahren: Verfahren,
    pub ausgabe: Ausgabe,
    pub residuum_grenzen: Grenzen,
    pub speicher_mb: u32,
    pub threads: usize,
    pub parameter: Parameter,
    /// Obergrenze der Kantenlänge; Budget kann kleinere Kacheln erzwingen.
    pub kachel_kante: usize,
    /// TIFF/JPEG sind standardmäßig anzeigebezogen; RAW immer linear.
    pub eingabe_linear: bool,
    /// Nur für entwickelte Quellen mit bekannter Rec.709-Transferfunktion.
    pub eingabe_rec709: bool,
    /// Ausrichten (Verschiebung, Drehung, Maßstab) vor dem Stapeln; aus = Bilder liegen
    /// bereits deckungsgleich, Ergebnis behält die Quellmaße.
    #[serde(default = "ausrichten_an")]
    pub ausrichten: bool,
}
impl Default for Optionen {
    fn default() -> Self {
        Self {
            verfahren: Verfahren::Pyramide,
            ausgabe: Ausgabe::default(),
            residuum_grenzen: Grenzen::default(),
            // Aus dem freien Arbeitsspeicher oder `FOKUSSTAPEL_SPEICHER_MB` (`speicher`).
            speicher_mb: speicher::standard_mb(),
            threads: std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(16),
            parameter: Parameter::default(),
            kachel_kante: 256,
            eingabe_linear: false,
            eingabe_rec709: false,
            ausrichten: true,
        }
    }
}
impl Optionen {
    pub fn pruefen(&self) -> Result<(), StaplerFehler> {
        self.ausgabe.pruefen()?;
        if self.ausgabe.tonwert == crate::Tonwert::WieEingabe && !self.eingabe_rec709 {
            return Err(fehler(
                "wie-eingabe benötigt TIFF-Eingaben mit Rec.709-Kurve (--eingabe-rec709)",
            ));
        }
        if (self.eingabe_linear && self.eingabe_rec709)
            || self.speicher_mb == 0
            || !(1..=32).contains(&self.threads)
            || !(8..=16384).contains(&self.kachel_kante)
            || !self.parameter.alpha.is_finite()
            || !(0.0..1.0).contains(&self.parameter.alpha)
            || !self.parameter.grit_sigma.is_finite()
            || self.parameter.grit_sigma < 0.0
            || !self.parameter.hintergrund_schutz.is_finite()
            || !(0.0..=1.0).contains(&self.parameter.hintergrund_schutz)
            || self.parameter.tiefe_radius > 127
            || !(1..=64).contains(&self.parameter.fenster_radius)
            || self.parameter.glaettung > 20
        {
            return Err(fehler(
                "Ungültige Fusionsparameter oder Speicher-/Threadgrenze",
            ));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stufe {
    Entwickeln,
    Ausrichten,
    Schaerfe,
    FusionPyramide,
    FusionTiefe,
    Schreiben,
    /// Verfahren Gewichtet, je fertiger Kachel.
    FusionGewichtet,
    /// Verfahren Tiefenkarte, je fertiger Kachel.
    FusionTiefenkarte,
}
pub trait Fortschritt: Sync {
    fn stufe(&self, stufe: Stufe, erledigt: u64, gesamt: u64);
    fn abgebrochen(&self) -> bool;
    fn hinweis(&self, _text: &str) {}
}
impl Fortschritt for AtomicBool {
    fn stufe(&self, _: Stufe, _: u64, _: u64) {}
    fn abgebrochen(&self) -> bool {
        self.load(Ordering::Relaxed)
    }
}
/// Gemessener Befund; Rohclipping ist bei TIFF/JPEG ausdrücklich unbekannt.
#[derive(Debug, Serialize)]
pub struct Befund {
    /// Nur bei Tiefendiagnose: immer `false`, das reguläre Bild kommt aus der Pyramide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiefenbild_regulaer: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiefe: Option<crate::tiefe::Abdeckung>,
    pub lichter_ausgabe_prozent: f64,
    pub roh: Vec<serde_json::Value>,
    pub prior_konflikte: usize,
    pub kritisch: bool,
}
#[derive(Debug, Serialize)]
pub struct Geometrie {
    pub rahmen: Rahmen,
    pub quelle_masse: [usize; 2],
    pub beschnitt_referenz_px: [f64; 4],
    pub registrierung: Registrierung,
}
#[derive(Debug, Serialize)]
pub struct Laufzeit {
    pub gesamt_sekunden: f64,
}
#[derive(Debug, Serialize)]
pub struct Stapelergebnis {
    pub bild: PathBuf,
    pub sidecar: PathBuf,
    pub befund: Befund,
    pub geometrie: Geometrie,
    pub laufzeit: Laufzeit,
    pub rahmen: Rahmen,
    pub kritisch: bool,
    pub laufzeit_sekunden: f64,
}
fn abbruch(f: &dyn Fortschritt) -> Result<(), StaplerFehler> {
    if f.abgebrochen() {
        Err(StaplerFehler::Abgebrochen)
    } else {
        Ok(())
    }
}

fn eingang_pruefen(
    r: &Reihe,
    o: &Optionen,
    f: &dyn Fortschritt,
    ziel: &Path,
) -> Result<fs::File, StaplerFehler> {
    o.pruefen()?;
    abbruch(f)?;
    if r.bilder.is_empty() {
        return Err(fehler("Leere Reihe"));
    }
    for p in &r.bilder {
        if o.eingabe_rec709 && crate::reihe::ist_roh(p) {
            return Err(fehler(
                "--eingabe-rec709 gilt für entwickelte TIFF/JPEG/PNG, nicht für RAW",
            ));
        }
        if !p.is_file() {
            return Err(fehler("Quelldatei fehlt"));
        }
    }
    if ziel
        .symlink_metadata()
        .is_ok_and(|m| !m.is_dir() || m.file_type().is_symlink())
    {
        return Err(fehler("Ziel muss ein echter Ordner sein"));
    }
    fs::create_dir_all(ziel)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(ziel.join(".stapeln.lock"))?;
    lock.try_lock()
        .map_err(|_| fehler("Ziel wird bereits von einem Stapellauf verwendet"))?;
    for name in [
        "fertig",
        "stapel.tiff",
        "stapel.json",
        "stapel-pyramide.tiff",
        "stapel-pyramide.json",
        "stapel-tiefe.tiff",
        "stapel-tiefe.json",
        "stapel-kombination.tiff",
        "stapel-kombination.json",
        "maske-kombination.png",
        "maske-unsicher.png",
        "tiefe16.tiff",
        "tiefe.json",
    ] {
        if ziel.join(name).symlink_metadata().is_ok() {
            return Err(fehler("Ausgabe bereits belegt; neuen Zielordner wählen"));
        }
    }
    Ok(lock)
}

pub fn stapeln(
    r: &Reihe,
    o: &Optionen,
    f: &mut dyn Fortschritt,
    ziel: &Path,
) -> Result<Stapelergebnis, StaplerFehler> {
    let _lock = eingang_pruefen(r, o, f, ziel)?;
    let start = Instant::now();
    let arbeit = ziel.join(".arbeit");
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(o.threads)
        .build()
        .map_err(|e| fehler(&format!("Threadpool: {e}")))?;
    let hashes = pool.install(|| {
        r.bilder
            .par_iter()
            .map(|p| {
                abbruch(f)?;
                eingabe::hash(p)
            })
            .collect::<Result<Vec<_>, _>>()
    })?;
    cache::vorbereiten(&arbeit, r, o, &hashes)?;
    crate::messung::zeit("Hash_Cache", start);
    let phase = Instant::now();
    let (thumbs, native, factor, exif, reports, originale) =
        pool.install(|| entwickeln(r, o, f, &arbeit))?;
    crate::messung::zeit("Entwickeln", phase);
    let phase = Instant::now();
    // Eigener Pool: Die Registrierung misst die Bildpaare parallel, so viele wie
    // Threadzahl und Speicherbudget neben den Vorschauen zulassen.
    let ausricht_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(ausricht_workers(&thumbs, o))
        .build()
        .map_err(|e| fehler(&format!("Threadpool: {e}")))?;
    let (reg, frame, profil_verwendet) = ausricht_pool
        .install(|| ausrichten::ausrichten(r, o, &thumbs, native, factor, &exif, &*f))?;
    crate::messung::zeit("Ausrichten", phase);
    drop(thumbs);
    let identitaet_geprueft = profil_verwendet
        && !exif.model.is_empty()
        && exif.lens_model.is_some()
        && r.profil.as_ref().is_some_and(|p| {
            ["kamera", "objektiv"]
                .iter()
                .all(|k| p.zusatz.get(*k).and_then(|v| v.as_str()).is_some())
        });
    if profil_verwendet && !identitaet_geprueft {
        f.hinweis("Profil ausdrücklich gewählt; Kamera-/Objektividentität mangels vollständiger EXIF-/Profilangaben nicht unabhängig geprüft");
    }

    if r.profil.is_some() && !o.ausrichten {
        f.hinweis("Ausrichten aus: Profil und bildbasierte Ausrichtung nicht verwendet");
    } else if r.profil.is_some() && !profil_verwendet {
        f.hinweis("Profil passt nicht vollständig zu Reihe/Kamera/Objektiv; bildbasierte ECC-Kette verwendet");
    }
    ausrichtung_melden(r, &reg, profil_verwendet, &*f);
    let aktiv: Vec<usize> = (0..r.bilder.len())
        .filter(|i| !reg.verworfen.contains(i))
        .collect();
    f.stufe(
        Stufe::Ausrichten,
        r.bilder.len() as u64,
        r.bilder.len() as u64,
    );
    abbruch(f)?;
    let auftrag = Warpauftrag {
        aktiv: &aktiv,
        r,
        o,
        pool: &pool,
        originale: &originale,
        reg: &reg,
        frame,
        native,
        verzerren: !((r.bilder.len() == 1 && !profil_verwendet) || !o.ausrichten),
    };
    if o.verfahren.eigenes_bild() {
        return methoden::stapeln(
            &auftrag,
            methoden::Lauf {
                ziel,
                arbeit: &arbeit,
                start,
                hashes: &hashes,
                exif: &exif,
                reports,
                profil_verwendet,
                identitaet_geprueft,
            },
            &*f,
        );
    }
    let phase = Instant::now();
    let quellen = ausgerichtet_ablegen(&auftrag, &*f, |aligned, i| {
        let step = Instant::now();
        cache::pyramide_bereinigen(&arbeit, i, aligned.breite, aligned.hoehe)?;
        let p = pyramide::speichern(aligned, &arbeit, i)?;
        crate::messung::zeit("Pyramide", step);
        Ok(p)
    })?;
    crate::messung::zeit("Warp_Pyramiden", phase);
    let phase = Instant::now();
    let mut basis_optionen = o.clone();
    basis_optionen.parameter.lichthof_waechter = false;
    let fusion = crate::fusion_pyramide::fusion_mit_pool(&quellen, &basis_optionen, f, &pool)?;
    crate::messung::zeit("FusionPyramide_gesamt", phase);
    let p_bild = fusion.bild;
    let mut t_fusion = if o.verfahren.mit_tiefe() {
        f.stufe(Stufe::FusionTiefe, 0, 1);
        let phase = Instant::now();
        let t = pool.install(|| {
            crate::fusion_tiefe::fusion_mit_entscheidung(
                &quellen,
                &p_bild,
                &fusion.entscheidung,
                o,
                f,
                &arbeit,
            )
        })?;
        crate::messung::zeit("FusionTiefe_gesamt", phase);
        f.stufe(Stufe::FusionTiefe, 1, 1);
        Some(t)
    } else {
        None
    };
    // Der Wächter verändert ausschließlich den Pyramidenzweig. Die Tiefendiagnose behält ihre
    // ursprüngliche Führung und Entscheidung, auch bei aktivem Schalter.
    let guarded = if o.parameter.lichthof_waechter {
        let phase = Instant::now();
        let result = crate::fusion_pyramide::fusion_mit_pool(&quellen, o, f, &pool)?;
        crate::messung::zeit("FusionPyramide_Waechter", phase);
        Some(result)
    } else {
        None
    };
    let waechter_ersetzungen = guarded.as_ref().map_or(0, |p| p.waechter_ersetzungen);
    let p_bild = guarded.map_or(p_bild, |p| p.bild);
    // Die Tiefendiagnose ist experimentell. Das reguläre Bild kommt aus der Pyramide,
    // `pyramide,tiefe` schreibt zusätzlich das Tiefenbild.
    if o.verfahren.mit_tiefe() {
        f.hinweis("Tiefendiagnose ist experimentell; reguläres Bild aus der Pyramide, zusätzliches Tiefenbild bei --verfahren pyramide,tiefe");
    }
    let k_fusion = if o.verfahren.mit_kombination() {
        let t = t_fusion
            .as_ref()
            .ok_or_else(|| fehler("Kombination benötigt die Tiefendiagnose"))?;
        let phase = Instant::now();
        let k = pool
            .install(|| crate::kombination::fusion(&p_bild, &t.bild, &t.tiefe, &t.textur, o, f))?;
        crate::messung::zeit("FusionKombination_gesamt", phase);
        Some(k)
    } else {
        None
    };
    let qualitaet = if o.verfahren.mit_kombination() {
        Some(pool.install(|| crate::kombination::referenz(&quellen, f, &o.ausgabe))?)
    } else {
        None
    };
    // Die Kombination ergab keinen belastbaren Gewinn gegenüber der Pyramide; sie bleibt
    // als reproduzierbarer Vergleich, das reguläre Bild kommt aus der Pyramide.
    if o.verfahren.mit_kombination() {
        f.hinweis("Kombination ist nur ein diagnostischer Vergleich; reguläres Bild aus der Pyramide, stapel-kombination.tiff zum Vergleich.");
    }
    let b = &p_bild;
    let eigener_befund = qualitaet
        .as_ref()
        .map(|r| pool.install(|| crate::kombination::messen(r, b, &o.ausgabe)))
        .transpose()?;
    let phase = Instant::now();
    abbruch(f)?;
    // Vor dem Befund auf die ganze Reihe umrechnen, damit `stapel.json` dieselbe
    // Indexspanne und denselben Randkontakt nennt wie `tiefe.json` und `stapel-tiefe.json`.
    if let Some(t) = &mut t_fusion {
        tiefe_auf_quellen(&mut t.tiefe, &aktiv, r.bilder.len());
    }
    let mut befund =
        pool.install(|| fusionsbefund(b, o, reports, fusion.prior_konflikte, reg.kritisch));
    befund.tiefe = t_fusion.as_ref().map(|t| t.tiefe.befund());
    let geometrie = geometriebefund(frame, native, reg);
    let bild = ziel.join("stapel.tiff");
    let sidecar = ziel.join("stapel.json");
    f.stufe(Stufe::Schreiben, 0, 1);
    abbruch(f)?;
    pool.install(|| crate::ausgabe::schreiben_mit_json(&arbeit.join("stapel.tiff"), b, &exif, &o.ausgabe, || {
        serde_json::json!({
            "version":env!("CARGO_PKG_VERSION"),"exif_drehung":true,"verfahren":{"name":"pyramide","kombination_status":if o.verfahren.mit_kombination(){Some("nur_diagnose")}else{None},"kombination_parameter":if o.verfahren.mit_kombination(){Some(serde_json::json!({"z_min":0.1,"textur":"SML > 0","tiefensprung_radius":o.parameter.tiefe_radius,"max_indexspanne":o.parameter.k_tiefe,"oeffnen_radius":1,"mindestflaeche":64,"laplace_stufen":4,"ueberblend_radius":8,"maske":"0=Pyramide,255=Tiefe, Zwischenwerte=Mischung im Feinband"}))}else{None},"angefordert":o.verfahren,"tiefe_status":if o.verfahren.mit_tiefe() {Some("experimentell; Bildlieferant_Pyramide")} else {None},"tiefe_parameter":if o.verfahren.mit_tiefe() {Some(crate::fusion_tiefe::parameter(o))} else {None},"regel":if o.parameter.kontur_korrektur {"feinprior-quellzeuge-v5"} else {"feinprior-pixel-v4"},"parameter":o.parameter},
            "ausgabekurve":ausgabekurve(o),
            "optionen":o,"quellen":r.bilder,"quellen_sha256":hashes,
            "profil_sha256":r.profil.as_ref().map(|p|serde_json::to_vec(p).map(|s|format!("{:x}",Sha256::digest(s)))).transpose().ok().flatten(),
            "profil_verwendet":profil_verwendet,"profil_identitaet_geprueft":identitaet_geprueft,"rahmen_geltung":if profil_verwendet {"alle_profilschritte_mit_ecc_reserve"} else {"nur_diese_reihe"},
            "geometrie":geometrie,"befund":befund,"eigene_qualitaet":eigener_befund,"waechter_ersetzungen":waechter_ersetzungen,
            "laufzeit_sekunden":start.elapsed().as_secs_f64()
        })
    }))?;
    abbruch(f)?;
    if let Some(t) = &t_fusion {
        t.tiefe.schreiben(&arbeit, r)?;
        if o.verfahren.mit_tiefenbild() {
            pool.install(|| {
                crate::ausgabe::schreiben(
                    &arbeit.join("stapel-tiefe.tiff"),
                    &t.bild,
                    &exif,
                    &o.ausgabe,
                )
            })?;
            let mut side: serde_json::Value =
                serde_json::from_slice(&fs::read(arbeit.join("stapel.json"))?)?;
            side["verfahren"]["name"] = serde_json::json!("tiefe");
            side["eigene_qualitaet"] = qualitaet
                .as_ref()
                .map(|r| pool.install(|| crate::kombination::messen(r, &t.bild, &o.ausgabe)))
                .transpose()?
                .unwrap_or(serde_json::Value::Null);
            side["verfahren"]["regel"] = serde_json::json!("pyramidenindex-guided-tiefe-v2");
            side["befund"]["lichter_ausgabe_prozent"] = serde_json::json!(
                pool.install(|| fusionsbefund(&t.bild, o, Vec::new(), 0, false))
                    .lichter_ausgabe_prozent
            );
            side["befund"]["tiefe"] = serde_json::to_value(t.tiefe.befund())?;
            crate::reihe::json_schreiben(&arbeit.join("stapel-tiefe.json"), &side)?;
        }
        abbruch(f)?;
        for name in ["tiefe16.tiff", "tiefe.json"] {
            veroeffentlichen(&arbeit.join(name), &ziel.join(name), Rueckfall::Umbenennen)?;
        }
        if o.verfahren.mit_tiefenbild() {
            veroeffentlichen(
                &arbeit.join("stapel.tiff"),
                &ziel.join("stapel-pyramide.tiff"),
                Rueckfall::Kopieren,
            )?;
            veroeffentlichen(
                &arbeit.join("stapel.json"),
                &ziel.join("stapel-pyramide.json"),
                Rueckfall::Kopieren,
            )?;
            for name in ["stapel-tiefe.tiff", "stapel-tiefe.json"] {
                veroeffentlichen(&arbeit.join(name), &ziel.join(name), Rueckfall::Umbenennen)?;
            }
        }
    }
    if let Some(k) = &k_fusion {
        pool.install(|| crate::kombination::masken(k, &arbeit))?;
        pool.install(|| {
            crate::ausgabe::schreiben(
                &arbeit.join("stapel-kombination.tiff"),
                &k.bild,
                &exif,
                &o.ausgabe,
            )
        })?;
        let mut side: serde_json::Value =
            serde_json::from_slice(&fs::read(arbeit.join("stapel.json"))?)?;
        side["verfahren"]["name"] = serde_json::json!("kombination");
        side["verfahren"]["regel"] = serde_json::json!("laplace-kombination");
        side["eigene_qualitaet"] = qualitaet
            .as_ref()
            .map(|r| pool.install(|| crate::kombination::messen(r, &k.bild, &o.ausgabe)))
            .transpose()?
            .unwrap_or(serde_json::Value::Null);
        side["befund"]["lichter_ausgabe_prozent"] = serde_json::json!(
            pool.install(|| fusionsbefund(&k.bild, o, Vec::new(), 0, false))
                .lichter_ausgabe_prozent
        );
        side["maske_tiefe_anteil_prozent"] = serde_json::json!(
            100.0 * k.maske.iter().map(|v| *v as f64).sum::<f64>() / k.maske.len() as f64
        );
        crate::reihe::json_schreiben(&arbeit.join("stapel-kombination.json"), &side)?;
        for name in [
            "stapel-kombination.tiff",
            "stapel-kombination.json",
            "maske-kombination.png",
            "maske-unsicher.png",
        ] {
            veroeffentlichen(&arbeit.join(name), &ziel.join(name), Rueckfall::Umbenennen)?;
        }
        if !o.verfahren.mit_tiefenbild() {
            veroeffentlichen(
                &arbeit.join("stapel.tiff"),
                &ziel.join("stapel-pyramide.tiff"),
                Rueckfall::Kopieren,
            )?;
            veroeffentlichen(
                &arbeit.join("stapel.json"),
                &ziel.join("stapel-pyramide.json"),
                Rueckfall::Kopieren,
            )?;
        }
    }
    veroeffentlichen(&arbeit.join("stapel.tiff"), &bild, Rueckfall::Umbenennen)?;
    veroeffentlichen(&arbeit.join("stapel.json"), &sidecar, Rueckfall::Umbenennen)?;
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(ziel.join("fertig"))?
        .sync_all()?;
    // Ab hier ist das Ergebnis vollständig. Ein Aufräumfehler entwertet es nicht.
    if let Err(e) = cache::aufraeumen(&arbeit, &originale, &quellen) {
        f.hinweis(&format!("Ergebnis fertig; Arbeitsdateien aufräumen: {e}"));
    }
    f.stufe(Stufe::Schreiben, 1, 1);
    crate::messung::zeit("Befund_Schreiben_Aufraeumen", phase);
    crate::messung::zeit("Gesamt", start);
    Ok(Stapelergebnis {
        bild,
        sidecar,
        rahmen: frame,
        kritisch: befund.kritisch,
        befund,
        geometrie,
        laufzeit: Laufzeit {
            gesamt_sekunden: start.elapsed().as_secs_f64(),
        },
        laufzeit_sekunden: start.elapsed().as_secs_f64(),
    })
}
/// Hinweise zur Ausrichtung: verworfene Aufnahmen (nicht gestapelt), Aufnahmen mit
/// Profilwert statt Messung, Aufnahmen über der Grenze der Reihe mit angewendeter
/// Messung (zusammengefasst), überbrückte Messungen und Aufnahmen, deren Messung
/// scheiterte und die wie ihre Vorgängerin liegen. Nummern zählen in der ganzen Reihe.
fn ausrichtung_melden(r: &Reihe, reg: &Registrierung, profil: bool, f: &dyn Fortschritt) {
    let name = |i: usize| {
        r.bilder
            .get(i)
            .and_then(|p| p.file_name())
            .map_or_else(String::new, |n| format!(" ({})", n.to_string_lossy()))
    };
    let prozent = |v: f64| {
        format!("{v:+.1}")
            .replace('.', ",")
            .replace('-', "\u{2212}")
    };
    let mut ueber: Vec<(usize, f64)> = Vec::new();
    for (j, w) in reg.wanderung.iter().enumerate() {
        let i = j + 1;
        let grund = w.grund.as_deref().unwrap_or("Grenze verletzt");
        let massstab = prozent(w.massstab_prozent);
        if reg.verworfen.contains(&i) {
            f.hinweis(&format!(
                "Aufnahme {}{}: Sprung gegenüber der vorigen Aufnahme ({grund}, Maßstab {massstab} %); nicht gestapelt",
                i + 1,
                name(i)
            ));
        } else if w.angewendet {
            match w.grund.as_deref() {
                None => {}
                Some(ausrichten::UEBER_GRENZE) => ueber.push((i, w.massstab_prozent)),
                Some(g) => f.hinweis(&format!("Aufnahme {}{}: {g}", i + 1, name(i))),
            }
        } else if profil {
            f.hinweis(&format!(
                "Aufnahme {}{}: Ausrichtung außerhalb der Grenzen ({grund}, Maßstab {massstab} %); Profilwert verwendet",
                i + 1,
                name(i)
            ));
        } else {
            let korrelation = format!("{:.2}", w.korrelation).replace('.', ",");
            f.hinweis(&format!(
                "Aufnahme {}{}: Ausrichtung nicht gesichert ({grund}, Korrelation {korrelation}); wie die vorige Aufnahme ausgerichtet",
                i + 1,
                name(i)
            ));
        }
    }
    if let (Some(erste), Some(letzte)) = (ueber.first(), ueber.last()) {
        let staerkste =
            ueber
                .iter()
                .map(|(_, m)| *m)
                .fold(0.0_f64, |a, m| if m.abs() > a.abs() { m } else { a });
        let welche = if ueber.len() == 1 {
            format!("Aufnahme {}{}", erste.0 + 1, name(erste.0))
        } else {
            format!(
                "{} Aufnahmen zwischen {} und {}",
                ueber.len(),
                erste.0 + 1,
                letzte.0 + 1
            )
        };
        f.hinweis(&format!(
            "{welche}: Lage über der Grenze der Reihe (Maßstab bis {} %, starke Fokusatmung); gemessene Ausrichtung verwendet, hochskaliert",
            prozent(staerkste)
        ));
    }
}
/// Tiefenindex einer Fusion über die aktiven Aufnahmen auf die Nummern der ganzen
/// Reihe umrechnen (linear zwischen benachbarten aktiven Aufnahmen), damit
/// `tiefe16.tiff` auch nach verworfenen Aufnahmen die Quellreihenfolge trägt.
fn tiefe_auf_quellen(t: &mut crate::tiefe::Tiefenkarte, aktiv: &[usize], gesamt: usize) {
    if aktiv.len() == gesamt || aktiv.is_empty() {
        return;
    }
    let letzte = aktiv.len() - 1;
    for v in &mut t.index {
        if !v.is_finite() {
            continue;
        }
        let x = v.clamp(0.0, letzte as f32);
        let unten = (x.floor() as usize).min(letzte);
        let oben = (unten + 1).min(letzte);
        let anteil = x - unten as f32;
        *v = aktiv[unten] as f32 + anteil * (aktiv[oben] as f32 - aktiv[unten] as f32);
    }
    t.quellen = gesamt;
}
/// Alles, was das Verzerren der Quellen in den gemeinsamen Rahmen braucht.
struct Warpauftrag<'a> {
    /// Nullbasierte Indizes der Aufnahmen, die gestapelt werden (ohne verworfene).
    aktiv: &'a [usize],
    r: &'a Reihe,
    o: &'a Optionen,
    pool: &'a rayon::ThreadPool,
    originale: &'a [Ebene],
    reg: &'a Registrierung,
    frame: Rahmen,
    native: [usize; 2],
    /// false: Einzelbild ohne Profil oder Ausrichten aus; Quellen bleiben unverändert.
    verzerren: bool,
}
/// Liest die entwickelten Originale der aktiven Aufnahmen, richtet sie aus und übergibt
/// jedes Bild an `ablage` (Pyramide für Pyramide, Vollbild für Gewichtet und Tiefenkarte) mit seinem Index in der
/// ganzen Reihe. Reihenfolge = Quellreihenfolge, verworfene Aufnahmen fehlen.
fn ausgerichtet_ablegen(
    a: &Warpauftrag,
    f: &dyn Fortschritt,
    ablage: impl Fn(Bild, usize) -> Result<Vec<Ebene>, StaplerFehler> + Sync,
) -> Result<Vec<Vec<Ebene>>, StaplerFehler> {
    let mut quellen = Vec::new();
    let workers = datei_workers(a.native, a.aktiv.len(), a.o, 48);
    for indizes in a.aktiv.chunks(workers) {
        let result = a.pool.install(|| {
            indizes
                .par_iter()
                .map(|&i| {
                    let original = a.originale.get(i).ok_or_else(|| fehler("Quellindex"))?;
                    abbruch(f)?;
                    let step = Instant::now();
                    let b = original.lesen()?;
                    crate::messung::zeit("Original_Lesen", step);
                    let step = Instant::now();
                    let aligned = if a.verzerren {
                        let aligned = geometrie::warp_mit_pool(
                            &b,
                            a.reg.transformationen[i],
                            a.frame,
                            a.pool,
                        )?;
                        drop(b);
                        aligned
                    } else {
                        b
                    };
                    crate::messung::zeit("Warp", step);
                    ablage(aligned, i)
                })
                .collect::<Result<Vec<_>, StaplerFehler>>()
        })?;
        for ablage in result {
            quellen.push(ablage);
            f.stufe(Stufe::Schaerfe, quellen.len() as u64, a.aktiv.len() as u64);
        }
    }
    Ok(quellen)
}
fn ausgabekurve(o: &Optionen) -> serde_json::Value {
    serde_json::json!({
        "name":match o.ausgabe.tonwert { crate::Tonwert::WieEingabe => "rec709", crate::Tonwert::Srgb16 => "srgb", crate::Tonwert::Linear16 => "linear" },
        "primaerfarben":"sRGB", "weisspunkt":"D65",
        "weiches_knie":o.ausgabe.tonwert != crate::Tonwert::WieEingabe,
        "rec709_gamma":if o.ausgabe.tonwert == crate::Tonwert::WieEingabe { Some([0.45, 4.5]) } else { None }
    })
}
fn fusionsbefund(
    b: &Bild,
    o: &Optionen,
    roh: Vec<serde_json::Value>,
    konflikte: usize,
    kritisch: bool,
) -> Befund {
    let lights = b
        .rgb
        .par_iter()
        .filter(|p| {
            crate::ausgabe::tonwert(**p, &o.ausgabe)
                .iter()
                .any(|v| *v as f64 >= 65535.0 * 0.995)
        })
        .count();
    Befund {
        tiefenbild_regulaer: o.verfahren.mit_tiefe().then_some(false),
        tiefe: None,
        lichter_ausgabe_prozent: 100.0 * lights as f64 / b.rgb.len() as f64,
        roh,
        prior_konflikte: konflikte,
        kritisch,
    }
}
fn geometriebefund(frame: Rahmen, native: [usize; 2], reg: Registrierung) -> Geometrie {
    Geometrie {
        rahmen: frame,
        quelle_masse: native,
        beschnitt_referenz_px: [
            frame.ursprung[0] + (native[0] - 1) as f64 / 2.0,
            frame.ursprung[1] + (native[1] - 1) as f64 / 2.0,
            (frame.breite - 1) as f64 / frame.massstab,
            (frame.hoehe - 1) as f64 / frame.massstab,
        ],
        registrierung: reg,
    }
}
type Entwicklung = (
    Vec<Bild>,
    [usize; 2],
    f64,
    Exif,
    Vec<serde_json::Value>,
    Vec<Ebene>,
);
fn entwickeln(
    r: &Reihe,
    o: &Optionen,
    f: &dyn Fortschritt,
    arbeit: &Path,
) -> Result<Entwicklung, StaplerFehler> {
    let mut thumbs = Vec::new();
    let mut native = [0, 0];
    let mut factor = 1.0;
    let mut exif = Exif::default();
    let mut reports = Vec::new();
    let mut originale = Vec::new();
    let mut next = 0;
    let mut batch = 1;
    while next < r.bilder.len() {
        let end = (next + batch).min(r.bilder.len());
        let results = r.bilder[next..end]
            .par_iter()
            .enumerate()
            .map(|(offset, p)| {
                abbruch(f)?;
                let (b, e, report) = cache::quelle(
                    p,
                    &arbeit.join(format!("original-{:04}.f32", next + offset)),
                    o,
                    r.bilder.len(),
                )?;
                // Vorschau gleich hier im Worker: parallel zu den anderen Quellen, und
                // das volle Bild wird sofort frei.
                let masse = [b.breite, b.hoehe];
                let mut small = b;
                let mut faktor = 1.0;
                while small.breite.max(small.hoehe) > 2048 {
                    small = pyramide::halb(&small);
                    faktor *= 2.0;
                }
                Ok((masse, small, faktor, e, report))
            })
            .collect::<Result<Vec<_>, StaplerFehler>>()?;
        for (offset, (masse, small, faktor, e, report)) in results.into_iter().enumerate() {
            let i = next + offset;
            let [breite, hoehe] = masse;
            if i == 0 {
                native = masse;
                exif = e;
            } else if native != masse {
                let name = |p: &Path| {
                    p.file_name()
                        .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into())
                };
                return Err(fehler(&format!(
                    "Unterschiedliche Bildmaße: {} hat {} × {} px, {} hat {} × {} px. Alle Aufnahmen einer Reihe brauchen dieselbe Größe und dieselbe Lage (hoch oder quer); abweichende Aufnahmen abhaken",
                    name(&r.bilder[i]),
                    breite,
                    hoehe,
                    name(&r.bilder[0]),
                    native[0],
                    native[1]
                )));
            }
            // Decoder-Spitzen können nur geschätzt werden. Reserviert RGB/RAW/Warp,
            // globale Rekonstruktion und sämtliche 2048er Ausrichtungsansichten.
            let thumb_pixels = (breite * hoehe).min(2048 * 2048);
            let required =
                breite * hoehe * 72 + thumb_pixels * r.bilder.len() * 12 + 128 * 1024 * 1024;
            if required > o.speicher_mb as usize * 1024 * 1024 {
                return Err(speicher::zu_wenig(
                    &format!(
                        "Das Einlesen von {} Aufnahmen mit {} × {} px",
                        r.bilder.len(),
                        breite,
                        hoehe
                    ),
                    required,
                    o,
                ));
            }
            originale.push(Ebene {
                pfad: arbeit.join(format!("original-{i:04}.f32")),
                breite,
                hoehe,
            });
            reports.push(report);
            factor = faktor;
            thumbs.push(small);
            f.stufe(Stufe::Entwickeln, (i + 1) as u64, r.bilder.len() as u64);
        }
        next = end;
        let raw = r.bilder.iter().any(|p| crate::reihe::ist_roh(p));
        batch = datei_workers(native, r.bilder.len(), o, if raw { 72 } else { 48 });
    }
    Ok((thumbs, native, factor, exif, reports, originale))
}

/// Phasenweise Reserve: RAW weiterhin 72 Byte/Originalpixel. TIFF/JPEG und
/// Float-Warp/Pyramiden benötigen weder Bayer-Puffer noch gleichzeitige
/// Fusionskarten: 48 Byte/Originalpixel decken Eingabe, Konvertierung und
/// Ausgabepuffer konservativ ab. Dazu alle tatsächlichen Vorschauen und 128 MiB.
/// Das Budget gilt für die Summe aller gleichzeitig bearbeiteten Quellen.
fn datei_workers(native: [usize; 2], anzahl: usize, o: &Optionen, bytes: usize) -> usize {
    let pixel = native[0] * native[1];
    // Die Vorschau wird durch wiederholtes Halbieren erzeugt. Ihre echte
    // Fläche ist häufig deutlich kleiner als die bisher reservierten 2048².
    // Die Reserve je Quelle wird zusätzlich zur Vorschaufläche berücksichtigt.
    let [mut w, mut h] = native;
    while w.max(h) > 2048 {
        w = w.div_ceil(2);
        h = h.div_ceil(2);
    }
    let reserve = w * h * anzahl * 12 + 128 * 1024 * 1024;
    let budget = o.speicher_mb as usize * 1024 * 1024;
    (budget.saturating_sub(reserve) / (pixel * bytes).max(1))
        .max(1)
        .min(o.threads)
        .min(4)
}

/// Gleichzeitige ECC-Paarmessungen beim Ausrichten. Eine Messung hält zwei Graubilder
/// der Vorschau (f64) samt Pyramide (×4/3) und Stichproben: großzügig 32 Byte je
/// Vorschaupixel. Reserviert sind die Vorschauen selbst (12 Byte/Pixel) und 128 MiB.
fn ausricht_workers(thumbs: &[Bild], o: &Optionen) -> usize {
    let pixel = thumbs.first().map_or(0, |b| b.breite * b.hoehe);
    let reserve = pixel * thumbs.len() * 12 + 128 * 1024 * 1024;
    let budget = o.speicher_mb as usize * 1024 * 1024;
    (budget.saturating_sub(reserve) / (pixel * 32).max(1))
        .max(1)
        .min(o.threads.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometrie::Residuum;
    use std::sync::Mutex;

    struct Melder(Mutex<Vec<String>>);
    impl Fortschritt for Melder {
        fn stufe(&self, _: Stufe, _: u64, _: u64) {}
        fn abgebrochen(&self) -> bool {
            false
        }
        fn hinweis(&self, text: &str) {
            if let Ok(mut h) = self.0.lock() {
                h.push(text.to_owned());
            }
        }
    }

    /// Die parallele Ausrichtung bleibt im Speicherbudget: knappes Budget eine
    /// Messung, großes Budget so viele wie Threads.
    #[test]
    fn ausricht_workers_folgt_budget_und_threads() {
        let vorschau = Bild {
            breite: 2048,
            hoehe: 1365,
            rgb: vec![[0.0; 3]; 2048 * 1365],
        };
        let thumbs = vec![vorschau; 4];
        let mut o = Optionen {
            threads: 16,
            speicher_mb: 300,
            ..Optionen::default()
        };
        // Reserve ≈ 4·33,5 MB + 128 MiB ≈ 262 MB: Rest reicht für eine Messung (89 MB).
        assert_eq!(ausricht_workers(&thumbs, &o), 1);
        o.speicher_mb = 64 * 1024;
        assert_eq!(ausricht_workers(&thumbs, &o), 16);
        o.speicher_mb = 1024;
        let n = ausricht_workers(&thumbs, &o);
        assert!((2..16).contains(&n), "{n}");
    }

    /// Fehlt eine Aufnahme mitten in der Reihe, zählt der Tiefenindex trotzdem in der
    /// ganzen Reihe: aktiv = [0, 1, 3, 4], Index 2 der Fusion ist Aufnahme 3.
    /// Negativkontrolle: Ein Fehler um eins (`aktiv[unten + 1]`) ergäbe 4 statt 3.
    #[test]
    fn tiefenindex_springt_ueber_eine_fehlende_aufnahme_in_der_mitte() {
        let mut t = crate::tiefe::Tiefenkarte {
            breite: 7,
            hoehe: 1,
            index: vec![0.0, 1.0, 1.5, 2.0, 3.0, f32::NAN, 9.0],
            zuverlaessigkeit: vec![1.0; 7],
            quellen: 4,
        };
        tiefe_auf_quellen(&mut t, &[0, 1, 3, 4], 5);
        assert_eq!(t.quellen, 5);
        assert_eq!(&t.index[..5], &[0.0, 1.0, 2.0, 3.0, 4.0]);
        assert!(t.index[5].is_nan());
        // Außerhalb begrenzt auf die letzte aktive Aufnahme.
        assert_eq!(t.index[6], 4.0);
        // Ohne verworfene Aufnahme unverändert.
        let mut u = crate::tiefe::Tiefenkarte {
            breite: 3,
            hoehe: 1,
            index: vec![0.0, 1.5, 4.0],
            zuverlaessigkeit: vec![1.0; 3],
            quellen: 5,
        };
        tiefe_auf_quellen(&mut u, &[0, 1, 2, 3, 4], 5);
        assert_eq!(u.index, [0.0, 1.5, 4.0]);
    }

    /// Hinweisnummern zählen in der ganzen Reihe (einsbasiert), auch hinter einer
    /// verworfenen Aufnahme; Aufnahmen über der Grenze der Reihe werden zusammengefasst.
    #[test]
    fn ausrichtungshinweise_zaehlen_in_der_ganzen_reihe() {
        let residuum = |m: f64, k: f64, angewendet: bool, grund: Option<&str>| Residuum {
            massstab_prozent: m,
            verschiebung_px: [0.0, 0.0],
            rotation_grad: 0.0,
            korrelation: k,
            angewendet,
            grund: grund.map(str::to_owned),
        };
        let reg = Registrierung {
            transformationen: vec![Aehnlichkeit::default(); 6],
            wanderung: vec![
                residuum(-1.0, 0.99, true, None),
                residuum(-40.0, 0.95, false, Some(geometrie::GRENZE_VERLETZT)),
                residuum(-31.0, 0.99, true, Some(ausrichten::UEBER_GRENZE)),
                residuum(-32.0, 0.4, false, Some(geometrie::GRENZE_VERLETZT)),
                residuum(-33.0, 0.99, true, Some(ausrichten::UEBER_GRENZE)),
            ],
            kritisch: true,
            maximum_massstab_prozent: 40.0,
            maximum_verschiebung_px: 0.0,
            trend_verschiebung_px_je_bild: [0.0; 2],
            verworfen: vec![2],
        };
        let r = Reihe {
            bilder: (0..6)
                .map(|i| PathBuf::from(format!("b{i}.tiff")))
                .collect(),
            startschritt: None,
            inkrement: None,
            profil: None,
        };
        let m = Melder(Mutex::new(Vec::new()));
        ausrichtung_melden(&r, &reg, false, &m);
        let h = m.0.into_inner().unwrap_or_default();
        assert_eq!(h.len(), 3, "{h:?}");
        assert!(h[0].starts_with("Aufnahme 3 (b2.tiff)") && h[0].contains("nicht gestapelt"));
        assert!(h[1].starts_with("Aufnahme 5 (b4.tiff)") && h[1].contains("wie die vorige"));
        assert!(
            h[2].starts_with("2 Aufnahmen zwischen 4 und 6") && h[2].contains("\u{2212}33,0 %"),
            "{h:?}"
        );
    }
}
