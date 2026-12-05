//! Vorlieben des Benutzers außerhalb jeder Sitzung: die Liste „Zuletzt geöffnet“ und die
//! gewählte Sprache.
//!
//! Ablage `$XDG_CONFIG_HOME/fokusstapel-studio/einstellungen.json`, sonst
//! `~/.config/fokusstapel-studio/einstellungen.json`. Schreiben atomar (temporäre Datei,
//! dann umbenennen). Eine fehlende Datei ist kein Fehler, sondern der Anfangszustand.
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Höchstzahl der Einträge in „Zuletzt geöffnet“.
pub const ZULETZT_MAX: usize = 10;

/// Inhalt von `einstellungen.json`. Unbekannte Felder werden beim Lesen übergangen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vorlieben {
    /// Zuletzt geöffnete Ordner, neuester zuerst.
    #[serde(default)]
    pub zuletzt: Vec<PathBuf>,
    /// Im Menü gewählte Sprache; `None`: noch nie gewählt, dann gilt die Umgebung
    /// (`LC_ALL`, `LC_MESSAGES`, `LANG`, siehe [`fokus_texte::sprache_aus`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprache: Option<fokus_texte::Sprache>,
}

impl Vorlieben {
    /// Setzt `ordner` an den Anfang der Liste, ohne Doppelte, höchstens [`ZULETZT_MAX`].
    pub fn merken(&mut self, ordner: &Path) {
        self.zuletzt.retain(|p| p != ordner);
        self.zuletzt.insert(0, ordner.to_owned());
        self.zuletzt.truncate(ZULETZT_MAX);
    }

    /// Liest die Datei; fehlt sie, gibt es leere Vorlieben.
    ///
    /// # Errors
    /// Klartext, wenn die Datei da, aber nicht lesbar oder kein gültiges JSON ist.
    pub fn laden(pfad: &Path) -> Result<Self, String> {
        match std::fs::read(pfad) {
            Ok(daten) => serde_json::from_slice(&daten)
                .map_err(|e| format!("Vorlieben nicht lesbar ({}): {e}", pfad.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("Vorlieben nicht lesbar ({}): {e}", pfad.display())),
        }
    }

    /// Schreibt die Datei atomar und legt den Ordner bei Bedarf an.
    ///
    /// # Errors
    /// Klartext, wenn Ordner oder Datei nicht schreibbar sind.
    pub fn speichern(&self, pfad: &Path) -> Result<(), String> {
        let fehler = |e: &dyn std::fmt::Display| {
            format!("Vorlieben nicht gespeichert ({}): {e}", pfad.display())
        };
        if let Some(o) = pfad.parent() {
            std::fs::create_dir_all(o).map_err(|e| fehler(&e))?;
        }
        let text = serde_json::to_vec_pretty(self).map_err(|e| fehler(&e))?;
        let tmp = pfad.with_extension(format!("json.{}.tmp", std::process::id()));
        let geschrieben = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, pfad));
        if let Err(e) = geschrieben {
            let _ = std::fs::remove_file(&tmp);
            return Err(fehler(&e));
        }
        Ok(())
    }
}

/// Pfad der Datei aus `XDG_CONFIG_HOME` (nur absolut) oder `HOME`.
#[must_use]
pub fn pfad_aus(xdg_config: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let basis = xdg_config
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".config"))
        })?;
    Some(basis.join("fokusstapel-studio").join("einstellungen.json"))
}

/// Pfad der Datei für diesen Benutzer.
#[must_use]
pub fn standardpfad() -> Option<PathBuf> {
    pfad_aus(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "Fehlende Testvoraussetzungen brechen den Test mit Fundstelle ab"
    )]
    use super::*;

    #[test]
    fn merken_ohne_doppelte_neuester_zuerst_begrenzt() {
        let mut v = Vorlieben::default();
        for i in 0..15 {
            v.merken(Path::new(&format!("/reihe/{i}")));
        }
        v.merken(Path::new("/reihe/12"));
        assert_eq!(v.zuletzt.len(), ZULETZT_MAX);
        assert_eq!(v.zuletzt[0], Path::new("/reihe/12"));
        assert_eq!(v.zuletzt[1], Path::new("/reihe/14"));
        assert_eq!(
            v.zuletzt
                .iter()
                .filter(|p| *p == Path::new("/reihe/12"))
                .count(),
            1
        );
    }

    #[test]
    fn pfad_nur_aus_absoluten_angaben() {
        assert_eq!(
            pfad_aus(Some("/k".into()), Some("/h".into())).unwrap(),
            Path::new("/k/fokusstapel-studio/einstellungen.json")
        );
        assert_eq!(
            pfad_aus(Some("relativ".into()), Some("/h".into())).unwrap(),
            Path::new("/h/.config/fokusstapel-studio/einstellungen.json")
        );
        assert!(pfad_aus(None, Some("relativ".into())).is_none());
    }

    #[test]
    fn speichern_und_laden_ergeben_dasselbe_fehlende_datei_ist_leer() {
        let ordner = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp/studio-app-vorlieben")
            .join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&ordner);
        let datei = ordner.join("unter/einstellungen.json");
        assert_eq!(Vorlieben::laden(&datei).unwrap(), Vorlieben::default());
        let mut v = Vorlieben::default();
        v.merken(Path::new("/reihe/eins"));
        v.speichern(&datei).unwrap();
        assert_eq!(Vorlieben::laden(&datei).unwrap(), v);
        // Gewählte Sprache übersteht Speichern und Laden.
        v.sprache = Some(fokus_texte::Sprache::En);
        v.speichern(&datei).unwrap();
        assert_eq!(Vorlieben::laden(&datei).unwrap(), v);
        assert!(std::fs::read_to_string(&datei)
            .unwrap()
            .contains("\"sprache\": \"en\""));
        std::fs::write(&datei, b"{kaputt").unwrap();
        assert!(Vorlieben::laden(&datei).is_err());
        let _ = std::fs::remove_dir_all(&ordner);
    }
}
