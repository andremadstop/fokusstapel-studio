//! Temporäre Ausgaben im Zielordner; Hardlinks veröffentlichen ohne Überschreiben.
//!
//! Dateisysteme ohne Hardlinks (vfat, exFAT, etwa eine SD-Karte) melden `EPERM` bzw.
//! „nicht unterstützt“. Dann wird ohne Ersetzen umbenannt (`RENAME_NOREPLACE`, wo der
//! Kern es nicht kennt: Ziel prüfen, dann umbenennen) oder, wenn die Quelle bleiben muss,
//! in eine neu angelegte Datei kopiert. Ein vorhandenes Ziel wird nie überschrieben.
use crate::StaplerFehler;
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

/// Was geschieht, wenn das Dateisystem keine Hardlinks kennt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rueckfall {
    /// Umbenennen: Die Quelle verschwindet (für Dateien, die danach nicht mehr gebraucht
    /// werden).
    Umbenennen,
    /// In eine neu angelegte Zieldatei kopieren: Die Quelle bleibt (für Dateien, die
    /// unter mehreren Namen veröffentlicht oder danach noch gelesen werden).
    Kopieren,
}

/// Veröffentlicht `quelle` unter `ziel`, ohne ein vorhandenes Ziel zu überschreiben:
/// erst per Hardlink (atomar), auf Dateisystemen ohne Hardlinks per `rueckfall`.
///
/// Die Prüfung auf ein vorhandenes Ziel vor dem einfachen Umbenennen (nur, wenn der Kern
/// `RENAME_NOREPLACE` für das Dateisystem ablehnt) ist nicht atomar; den Zielordner
/// beschreibt während eines Laufs aber nur dieser Lauf (Sperre der Engine bzw. eigener
/// Ergebnisordner).
///
/// # Errors
/// Ziel vorhanden (`AlreadyExists`) oder Dateifehler.
pub fn veroeffentlichen(quelle: &Path, ziel: &Path, rueckfall: Rueckfall) -> io::Result<()> {
    veroeffentlichen_mit(quelle, ziel, rueckfall, verknuepfen)
}

/// Hardlink; in Tests lässt sich ein Dateisystem ohne Hardlinks vortäuschen.
fn verknuepfen(quelle: &Path, ziel: &Path) -> io::Result<()> {
    #[cfg(test)]
    if OHNE_HARDLINKS.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(io::Error::from_raw_os_error(
            rustix::io::Errno::PERM.raw_os_error(),
        ));
    }
    fs::hard_link(quelle, ziel)
}

/// Nur in Tests: Jeder Hardlink scheitert wie auf vfat mit `EPERM`.
#[cfg(test)]
pub(crate) static OHNE_HARDLINKS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Fehler, mit denen Dateisysteme ohne Hardlinks `link()` ablehnen.
fn ohne_hardlinks(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
    )
}

pub(crate) fn veroeffentlichen_mit(
    quelle: &Path,
    ziel: &Path,
    rueckfall: Rueckfall,
    link: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    match link(quelle, ziel) {
        Ok(()) => Ok(()),
        Err(e) if ohne_hardlinks(&e) => match rueckfall {
            Rueckfall::Umbenennen => umbenennen_ohne_ersetzen(quelle, ziel),
            Rueckfall::Kopieren => kopieren_ohne_ersetzen(quelle, ziel),
        },
        Err(e) => Err(e),
    }
}

fn vorhanden(ziel: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "{} ist schon vorhanden und wird nicht überschrieben",
            ziel.display()
        ),
    )
}

fn umbenennen_ohne_ersetzen(quelle: &Path, ziel: &Path) -> io::Result<()> {
    use rustix::{
        fs::{renameat_with, RenameFlags, CWD},
        io::Errno,
    };
    match renameat_with(CWD, quelle, CWD, ziel, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(Errno::EXIST) => Err(vorhanden(ziel)),
        // Dateisystem oder Kern kennt die Kennung nicht: prüfen, dann umbenennen.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
            if ziel.symlink_metadata().is_ok() {
                return Err(vorhanden(ziel));
            }
            fs::rename(quelle, ziel)
        }
        Err(e) => Err(e.into()),
    }
}

fn kopieren_ohne_ersetzen(quelle: &Path, ziel: &Path) -> io::Result<()> {
    let mut von = File::open(quelle)?;
    // `create_new` scheitert atomar an einem vorhandenen Ziel.
    let mut nach = match OpenOptions::new().write(true).create_new(true).open(ziel) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(vorhanden(ziel)),
        Err(e) => return Err(e),
    };
    let geschrieben = io::copy(&mut von, &mut nach).and_then(|_| nach.sync_all());
    if let Err(e) = geschrieben {
        // Halbe Kopie wegräumen; sie wurde eben erst von uns angelegt.
        drop(nach);
        let _ = fs::remove_file(ziel);
        return Err(e);
    }
    Ok(())
}

pub fn temp_pfad(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Nur bekannte Auftragsziele bereinigen, keine fremden *.tmp-Dateien.
/// Der Ausgabeordner darf während des Neustarts keinen anderen Entwicklerlauf bedienen.
pub fn bereinigen(path: &Path) -> Result<(), StaplerFehler> {
    let temp = temp_pfad(path);
    match fs::remove_file(&temp) {
        Ok(()) => eprintln!(
            "Liegengebliebene temporäre Ausgabe entfernt: {}",
            temp.display()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

pub(crate) struct TempDatei {
    pfad: PathBuf,
    datei: File,
}
impl TempDatei {
    pub(crate) fn neu(path: &Path) -> Result<Self, StaplerFehler> {
        let pfad = temp_pfad(path);
        let datei = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pfad)?;
        Ok(Self { pfad, datei })
    }
    pub(crate) fn datei(&self) -> &File {
        &self.datei
    }
    pub(crate) fn veroeffentlichen(&self, ziel: &Path) -> Result<(), StaplerFehler> {
        // rename würde bestehende Ziele ersetzen; hard_link scheitert dagegen atomar.
        // Ohne Hardlinks wird ohne Ersetzen umbenannt (siehe Moduldoku).
        veroeffentlichen(&self.pfad, ziel, Rueckfall::Umbenennen)?;
        Ok(())
    }
}
impl Drop for TempDatei {
    fn drop(&mut self) {
        // Nach dem Umbenennen gibt es die Datei nicht mehr; das ist kein Fehler.
        if let Err(e) = fs::remove_file(&self.pfad).or_else(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        }) {
            eprintln!(
                "Temporäre Ausgabe konnte nicht entfernt werden: {}: {e}",
                self.pfad.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordner(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("atomar-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    /// Hardlink wie auf vfat: `EPERM`.
    fn wie_vfat(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from_raw_os_error(
            rustix::io::Errno::PERM.raw_os_error(),
        ))
    }

    /// Ohne Hardlinks wird umbenannt bzw. kopiert; die Quelle verschwindet nur beim
    /// Umbenennen.
    #[test]
    fn rueckfall_ohne_hardlinks() {
        let d = ordner("rueckfall");
        for (rueckfall, quelle_bleibt) in
            [(Rueckfall::Umbenennen, false), (Rueckfall::Kopieren, true)]
        {
            let (q, z) = (d.join("q"), d.join(format!("z-{rueckfall:?}")));
            fs::write(&q, b"ergebnis").unwrap();
            veroeffentlichen_mit(&q, &z, rueckfall, wie_vfat).unwrap();
            assert_eq!(fs::read(&z).unwrap(), b"ergebnis", "{rueckfall:?}");
            assert_eq!(q.exists(), quelle_bleibt, "{rueckfall:?}");
            let _ = fs::remove_file(&q);
        }
        let _ = fs::remove_dir_all(&d);
    }

    /// Ein vorhandenes Ziel wird auch im Rückfall nie überschrieben. Negativkontrolle:
    /// ein schlichtes `rename`, wie es ohne Prüfung naheläge, hätte es ersetzt.
    #[test]
    fn rueckfall_ueberschreibt_nie() {
        let d = ordner("vorhanden");
        for rueckfall in [Rueckfall::Umbenennen, Rueckfall::Kopieren] {
            let (q, z) = (d.join("q"), d.join("z"));
            fs::write(&q, b"neu").unwrap();
            fs::write(&z, b"alt").unwrap();
            let e = veroeffentlichen_mit(&q, &z, rueckfall, wie_vfat).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{rueckfall:?}");
            assert_eq!(fs::read(&z).unwrap(), b"alt", "{rueckfall:?}");
            assert_eq!(fs::read(&q).unwrap(), b"neu", "{rueckfall:?}: Quelle weg");
        }
        // Negativkontrolle.
        fs::rename(d.join("q"), d.join("z")).unwrap();
        assert_eq!(fs::read(d.join("z")).unwrap(), b"neu");
        let _ = fs::remove_dir_all(&d);
    }

    /// Andere Fehler als fehlende Hardlinks lösen keinen Rückfall aus; mit Hardlinks
    /// bleibt die Quelle (Normalfall).
    #[test]
    fn andere_fehler_ohne_rueckfall() {
        let d = ordner("andere");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::write(&q, b"x").unwrap();
        let e = veroeffentlichen_mit(&q, &z, Rueckfall::Umbenennen, |_: &Path, _: &Path| {
            Err(io::Error::from(io::ErrorKind::NotFound))
        })
        .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert!(q.exists() && !z.exists());
        veroeffentlichen(&q, &z, Rueckfall::Umbenennen).unwrap();
        assert!(q.exists() && z.exists());
        let _ = fs::remove_dir_all(&d);
    }

    /// Ganzer Lauf ohne Hardlinks: Pyramide mit Tiefen- und Kombinationsbild (dort werden `stapel.tiff` und
    /// `stapel.json` zweimal veröffentlicht und danach noch gelesen) sowie Gewichtet und Tiefenkarte. Ohne
    /// Kopie beim doppelten Veröffentlichen scheiterte der zweite Schritt an der schon
    /// umbenannten Quelle.
    #[test]
    fn lauf_ohne_hardlinks() {
        use crate::pipeline::{Optionen, Reihe, Verfahren};
        let d = ordner("lauf");
        let (b, h) = (128_u32, 96_u32);
        let bilder: Vec<PathBuf> = (0..3_u32)
            .map(|k| {
                let p = d.join(format!("q{k}.png"));
                image::RgbImage::from_fn(b, h, |x, y| {
                    let scharf = x * 3 / b == k;
                    let (bx, by) = if scharf { (x, y) } else { (x / 4, y / 4) };
                    let v = (bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663))
                        .wrapping_mul(2_654_435_761)
                        >> 25;
                    let g = u8::try_from(40 + v % 160).unwrap_or(40);
                    image::Rgb([g, g, g])
                })
                .save(&p)
                .unwrap();
                p
            })
            .collect();
        let reihe = Reihe {
            bilder,
            startschritt: None,
            inkrement: None,
            profil: None,
        };
        OHNE_HARDLINKS.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut ergebnis = Vec::new();
        for verfahren in [
            Verfahren::PyramideTiefeKombination,
            Verfahren::Gewichtet,
            Verfahren::Tiefenkarte,
        ] {
            let ziel = d.join(format!("ziel-{verfahren:?}"));
            fs::create_dir_all(&ziel).unwrap();
            let o = Optionen {
                verfahren,
                ausrichten: false,
                ..Optionen::default()
            };
            let lauf = crate::stapeln(
                &reihe,
                &o,
                &mut std::sync::atomic::AtomicBool::new(false),
                &ziel,
            );
            ergebnis.push((verfahren, ziel, lauf.map(|_| ()).map_err(|e| e.to_string())));
        }
        OHNE_HARDLINKS.store(false, std::sync::atomic::Ordering::Relaxed);
        for (verfahren, ziel, lauf) in ergebnis {
            lauf.unwrap_or_else(|e| panic!("{verfahren:?}: {e}"));
            let mut namen = vec!["stapel.tiff", "stapel.json", "fertig"];
            match verfahren {
                Verfahren::PyramideTiefeKombination => namen.extend([
                    "stapel-pyramide.tiff",
                    "stapel-pyramide.json",
                    "stapel-tiefe.tiff",
                    "stapel-kombination.tiff",
                    "tiefe16.tiff",
                ]),
                Verfahren::Tiefenkarte => namen.push("tiefe16.tiff"),
                _ => {}
            }
            for n in namen {
                assert!(ziel.join(n).is_file(), "{verfahren:?}: {n} fehlt");
            }
            if verfahren == Verfahren::PyramideTiefeKombination {
                assert_eq!(
                    fs::read(ziel.join("stapel.tiff")).unwrap(),
                    fs::read(ziel.join("stapel-pyramide.tiff")).unwrap()
                );
            }
            assert!(
                !ziel.join(".arbeit").exists(),
                "{verfahren:?}: Arbeitsordner"
            );
        }
        let _ = fs::remove_dir_all(&d);
    }
}
