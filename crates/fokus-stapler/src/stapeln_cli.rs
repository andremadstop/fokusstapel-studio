//! Dateibefehl `stapeln` für alle Verfahren; keine Geräte- oder Netzwerkports.
use fokus_stapler::{
    methoden_parameter::{self, Methode, MethodenParameter},
    profil::Profil,
    Fortschritt, Optionen, Reihe, StaplerFehler, Stufe, Tonwert, Verfahren,
};
use std::{ffi::OsString, path::PathBuf, sync::atomic::AtomicBool};
struct Anzeige {
    abbruch: AtomicBool,
}
impl Fortschritt for Anzeige {
    fn stufe(&self, s: Stufe, e: u64, g: u64) {
        eprintln!("{s:?}: {e}/{g}");
    }
    fn abgebrochen(&self) -> bool {
        self.abbruch.abgebrochen()
    }
    fn hinweis(&self, t: &str) {
        eprintln!("{t}");
    }
}
fn hilfe() -> StaplerFehler {
    StaplerFehler::Eingabe("stapeln <Ordner|Liste.txt> --ziel <Ordner> --verfahren pyramide|gewichtet|tiefenkarte|tiefe|kombination|pyramide,tiefe|pyramide,kombination|tiefe,kombination|pyramide,tiefe,kombination [--radius N --glaettung N] [--ohne-ausrichten] [--profil Datei --start N --inkrement I] [--tonwert wie-eingabe|srgb16|linear16] [--belichtung EV] [--speicher-mb N] [--threads N] [--eingabe-linear|--eingabe-rec709] [--alpha A --k-ebene N --k-tiefe N --grit-sigma S --hintergrund-schutz 0..1 --textur-schutz true|false --kontur-korrektur --lichthof-waechter --kachel-kante N]".into())
}
pub fn run(args: &[OsString]) -> Result<(), StaplerFehler> {
    let mut r = Reihe::lesen(&PathBuf::from(args.get(1).ok_or_else(hilfe)?))?;
    let mut o = Optionen::default();
    let mut ziel = None;
    let mut tonwert_gewaehlt = false;
    let mut belichtung_gewaehlt = false;
    let mut radius: Option<u32> = None;
    let mut glaettung: Option<u32> = None;
    let mut alpha: Option<f64> = None;
    let mut i = 2;
    while i < args.len() {
        let key = args[i].to_str().ok_or_else(hilfe)?;
        if key == "--lichthof-waechter" {
            o.parameter.lichthof_waechter = true;
            i += 1;
            continue;
        }
        if key == "--kontur-korrektur" {
            o.parameter.kontur_korrektur = true;
            i += 1;
            continue;
        }
        if key == "--ohne-ausrichten" {
            o.ausrichten = false;
            i += 1;
            continue;
        }
        if key == "--eingabe-linear" {
            o.eingabe_linear = true;
            i += 1;
            continue;
        }
        if key == "--eingabe-rec709" {
            o.eingabe_rec709 = true;
            i += 1;
            continue;
        }
        i += 1;
        let value = args.get(i).ok_or_else(hilfe)?;
        let v = value.to_str().ok_or_else(hilfe)?;
        match key {
            "--ziel" => ziel = Some(PathBuf::from(value)),
            "--verfahren" => {
                o.verfahren = match v {
                    "pyramide" => Verfahren::Pyramide,
                    "tiefe" => Verfahren::Tiefe,
                    "pyramide,tiefe" => Verfahren::PyramideTiefe,
                    "kombination" => Verfahren::Kombination,
                    "pyramide,kombination" => Verfahren::PyramideKombination,
                    "tiefe,kombination" => Verfahren::TiefeKombination,
                    "pyramide,tiefe,kombination" => Verfahren::PyramideTiefeKombination,
                    "gewichtet" => Verfahren::Gewichtet,
                    "tiefenkarte" => Verfahren::Tiefenkarte,
                    _ => return Err(hilfe()),
                }
            }
            "--profil" => {
                let mut p = Profil::lesen(&PathBuf::from(value))?;
                if p.len() != 1 {
                    return Err(hilfe());
                }
                r.profil = p.pop();
            }
            "--start" => r.startschritt = Some(v.parse().map_err(|_| hilfe())?),
            "--inkrement" => r.inkrement = Some(v.parse().map_err(|_| hilfe())?),
            "--tonwert" | "--ausgabe" => {
                tonwert_gewaehlt = true;
                o.ausgabe.tonwert = match v {
                    "wie-eingabe" => Tonwert::WieEingabe,
                    "srgb16" => Tonwert::Srgb16,
                    "linear16" => Tonwert::Linear16,
                    _ => return Err(hilfe()),
                }
            }
            "--belichtung" | "--belichtung-ev" => {
                belichtung_gewaehlt = true;
                o.ausgabe.belichtung_ev = v.parse().map_err(|_| hilfe())?
            }
            "--speicher-mb" => o.speicher_mb = v.parse().map_err(|_| hilfe())?,
            "--threads" => o.threads = v.parse().map_err(|_| hilfe())?,
            "--alpha" => alpha = Some(v.parse().map_err(|_| hilfe())?),
            "--k-ebene" => o.parameter.k_ebene = v.parse().map_err(|_| hilfe())?,
            "--k-tiefe" => o.parameter.k_tiefe = v.parse().map_err(|_| hilfe())?,
            "--hintergrund-schutz" => {
                o.parameter.hintergrund_schutz = v.parse().map_err(|_| hilfe())?
            }
            "--textur-schutz" => o.parameter.textur_schutz = v.parse().map_err(|_| hilfe())?,
            "--grit-sigma" => o.parameter.grit_sigma = v.parse().map_err(|_| hilfe())?,
            "--kachel-kante" => o.kachel_kante = v.parse().map_err(|_| hilfe())?,
            "--radius" => radius = Some(v.parse().map_err(|_| hilfe())?),
            "--glaettung" => glaettung = Some(v.parse().map_err(|_| hilfe())?),
            _ => return Err(hilfe()),
        }
        i += 1;
    }
    if o.eingabe_rec709 {
        if !tonwert_gewaehlt {
            o.ausgabe.tonwert = Tonwert::WieEingabe;
        }
        if !belichtung_gewaehlt {
            o.ausgabe.belichtung_ev = 0.0;
        }
    }
    regler_anwenden(&mut o, radius, glaettung)?;
    // Ausdrückliches --alpha ist die Expertenstellschraube und gilt vor der Glättung.
    if let Some(a) = alpha {
        o.parameter.alpha = a;
    }
    let mut f = Anzeige {
        abbruch: AtomicBool::new(false),
    };
    let result = fokus_stapler::stapeln(&r, &o, &mut f, &ziel.ok_or_else(hilfe)?)?;
    println!("{}", serde_json::to_string(&result)?);
    if result.kritisch {
        std::process::exit(2);
    }
    Ok(())
}

/// --radius/--glaettung wie in der App über `methoden_parameter::optionen` abbilden:
/// Gewichtet und Tiefenkarte direkt, alle Pyramidenverfahren (auch die Diagnosen Tiefe und
/// Kombination, die auf der Pyramide aufbauen) wie die Methode Pyramide.
/// Ohne beide Regler bleiben die Optionen unverändert; fehlt nur einer, gilt für ihn die
/// Werkseinstellung der Methode (`MethodenParameter::werkseinstellung`, wie in der App).
/// Das Verfahren selbst bleibt das angeforderte; die Abbildung setzt sonst immer `Pyramide`.
fn regler_anwenden(
    o: &mut Optionen,
    radius: Option<u32>,
    glaettung: Option<u32>,
) -> Result<(), StaplerFehler> {
    if radius.is_none() && glaettung.is_none() {
        return Ok(());
    }
    let methode = match o.verfahren {
        Verfahren::Gewichtet => Methode::Gewichtet,
        Verfahren::Tiefenkarte => Methode::Tiefenkarte,
        _ => Methode::Pyramide,
    };
    let standard = MethodenParameter::werkseinstellung(methode);
    let p = MethodenParameter {
        methode,
        radius: radius.unwrap_or(standard.radius),
        glaettung: glaettung.unwrap_or(standard.glaettung),
    };
    let verfahren = o.verfahren;
    *o = methoden_parameter::optionen(o, &p)?;
    o.verfahren = verfahren;
    Ok(())
}
