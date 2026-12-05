//! Speicherbudget der Engine (`Optionen::speicher_mb`) aus dem freien Arbeitsspeicher.
//!
//! Früher stand das Budget fest auf 6000 MiB. Bei 45-MP-Kameras (8256 × 5504 px) braucht
//! Methode Pyramide allein für ihre Vollbildpuffer (112 Byte je Pixel plus 1 Byte je Aufnahme,
//! `fusion_pyramide`) bei 40 Aufnahmen rund 6,5 GB und brach deshalb ab, auch auf Rechnern mit
//! reichlich freiem Speicher. Jetzt gilt:
//!
//! 1. `Optionen::speicher_mb` ausdrücklich gesetzt (Kommandozeile `--speicher-mb`, Code):
//!    dieser Wert.
//! 2. Sonst die Umgebungsvariable [`UMGEBUNG`] (`FOKUSSTAPEL_SPEICHER_MB`), eine ganze Zahl
//!    größer 0 in MiB, unverändert, auch über den Grenzen unten (zum Erzwingen kleiner
//!    Budgets beim Prüfen und für Rechner, deren Besitzer es besser weiß).
//! 3. Sonst [`ANTEIL_PROZENT`] von `MemAvailable` aus `/proc/meminfo`, begrenzt auf
//!    [`UNTERGRENZE_MB`] … [`OBERGRENZE_MB`].
//! 4. Ist `/proc/meminfo` nicht lesbar: [`ERSATZ_MB`] (der alte feste Wert).
//!
//! Das Budget wird beim Anlegen der Optionen bestimmt, in der App also bei jedem Rendern
//! neu, und gilt für den ganzen Lauf.
use crate::{pipeline::Optionen, StaplerFehler};

/// Umgebungsvariable, die das Budget in MiB festlegt.
pub const UMGEBUNG: &str = "FOKUSSTAPEL_SPEICHER_MB";
/// Anteil des freien Speichers, den die Engine einplant. Die Bedarfsschätzungen der
/// Verfahren decken ihre großen Puffer ab, nicht den Sockel der Pipeline (Vorschauen der
/// Ausrichtung, Dekoder, Allokator; bei Reihe 1 etwa 0,9 GiB) und nicht die Oberfläche
/// der App mit ihren Bildtexturen. Die übrigen 40 % sind die Reserve dafür und für andere
/// Programme, die während eines Laufs von mehreren Minuten Speicher anfordern.
pub const ANTEIL_PROZENT: u64 = 60;
/// Untergrenze des abgeleiteten Budgets: Ein voll belegter Rechner soll kleine Reihen
/// (Kompaktkamera, Telefon, ≤ 12 MP) weiterhin rechnen; das Betriebssystem lagert dann
/// eher aus, als dass die Engine eine kleine Reihe ablehnt.
pub const UNTERGRENZE_MB: u32 = 1024;
/// Obergrenze des abgeleiteten Budgets: Ein größeres Budget ändert nichts mehr, weil
/// Kachelkante (`kachel_kante`) und gleichzeitig gelesene Dateien (höchstens 4) eigene
/// Grenzen haben. 32 GiB decken Methode Pyramide bei 100 MP × 40 Aufnahmen (rund 15 GB feste
/// Puffer) mit Reserve; mehr reserviert die Engine nicht, auch auf großen Rechnern nicht.
pub const OBERGRENZE_MB: u32 = 32 * 1024;
/// Budget, wenn `/proc/meminfo` fehlt (kein Linux, abgeschottete Umgebung).
pub const ERSATZ_MB: u32 = 6000;

/// Budget in MiB aus freiem Speicher (KiB, wie in `/proc/meminfo`) und Umgebungsvariable.
/// Reine Funktion, damit sie ohne `/proc` und ohne Umgebung prüfbar ist.
#[must_use]
pub fn budget_mb(verfuegbar_kib: Option<u64>, umgebung: Option<&str>) -> u32 {
    if let Some(mb) = umgebung
        .and_then(|t| t.trim().parse::<u32>().ok())
        .filter(|&mb| mb > 0)
    {
        return mb;
    }
    let Some(kib) = verfuegbar_kib else {
        return ERSATZ_MB;
    };
    let mb = kib / 1024 * ANTEIL_PROZENT / 100;
    u32::try_from(mb)
        .unwrap_or(u32::MAX)
        .clamp(UNTERGRENZE_MB, OBERGRENZE_MB)
}

/// `MemAvailable` in KiB aus dem Text von `/proc/meminfo`.
#[must_use]
pub fn meminfo_verfuegbar_kib(text: &str) -> Option<u64> {
    text.lines().find_map(|zeile| {
        let rest = zeile.strip_prefix("MemAvailable:")?;
        let mut teile = rest.split_whitespace();
        let wert = teile.next()?.parse().ok()?;
        (teile.next() == Some("kB")).then_some(wert)
    })
}

/// Jetzt freier Arbeitsspeicher in KiB (`MemAvailable`), `None` ohne `/proc/meminfo`.
#[must_use]
pub fn verfuegbar_kib() -> Option<u64> {
    meminfo_verfuegbar_kib(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// Budget für neue Optionen: Umgebungsvariable, sonst aus dem freien Speicher.
#[must_use]
pub fn standard_mb() -> u32 {
    budget_mb(verfuegbar_kib(), std::env::var(UMGEBUNG).ok().as_deref())
}

const MIB: usize = 1024 * 1024;

/// Fehler, wenn das Budget wirklich nicht reicht: wie viel nötig, wie viel eingeplant,
/// wie viel frei, was tun. `wofuer` beginnt groß („Methode Pyramide bei 8256 × 5504 px“).
#[must_use]
pub fn zu_wenig(wofuer: &str, bedarf_byte: usize, o: &Optionen) -> StaplerFehler {
    // Kommt das Budget aus der Umgebungsvariable, muss die Abhilfe dort ansetzen.
    let aus_umgebung = std::env::var(UMGEBUNG)
        .ok()
        .and_then(|t| t.trim().parse::<u32>().ok())
        == Some(o.speicher_mb);
    StaplerFehler::Speicher(zu_wenig_text(
        wofuer,
        bedarf_byte,
        o.speicher_mb,
        verfuegbar_kib(),
        aus_umgebung,
    ))
}

/// Text zu [`zu_wenig`], rein, mit freiem Speicher in KiB. `aus_umgebung`: Das Budget
/// stammt aus [`UMGEBUNG`]; dann nennt die Abhilfe die Variable.
#[must_use]
pub fn zu_wenig_text(
    wofuer: &str,
    bedarf_byte: usize,
    budget_mb: u32,
    verfuegbar_kib: Option<u64>,
    aus_umgebung: bool,
) -> String {
    let bedarf_mb = bedarf_byte.div_ceil(MIB);
    // Vorschlag mit derselben Reserve wie das abgeleitete Budget, auf 100 MiB gerundet.
    let vorschlag = (bedarf_mb * 100 / ANTEIL_PROZENT as usize).div_ceil(100) * 100;
    let mut text = format!(
        "{wofuer} braucht etwa {} Arbeitsspeicher, eingeplant sind {}",
        mib_text(bedarf_mb),
        mib_text(budget_mb as usize)
    );
    let frei_mb = verfuegbar_kib.map(|k| usize::try_from(k / 1024).unwrap_or(usize::MAX));
    if let Some(frei) = frei_mb {
        text.push_str(&format!(", frei sind gerade {}", mib_text(frei)));
    }
    text.push_str(". Was tun: ");
    if aus_umgebung {
        text.push_str(&format!(
            "Das Budget ist mit der Umgebungsvariable {UMGEBUNG}={budget_mb} festgelegt. "
        ));
    }
    let genug_frei = frei_mb.is_some_and(|frei| frei >= vorschlag);
    match (genug_frei, aus_umgebung) {
        (true, true) => text.push_str(&format!(
            "Es ist genug frei: den Wert auf {vorschlag} erhöhen oder die Variable entfernen \
             (dann gilt das aus dem freien Speicher abgeleitete Budget) und neu rendern."
        )),
        (true, false) => text.push_str(&format!(
            "Es ist genug frei. Das Budget mit der Umgebungsvariable {UMGEBUNG}={vorschlag} \
             erhöhen und neu rendern."
        )),
        (false, _) => text.push_str(&format!(
            "Andere Programme schließen, bis etwa {} frei sind, und neu rendern{}, weniger \
             Aufnahmen stapeln oder die Bilder verkleinert stapeln.",
            mib_text(vorschlag),
            if aus_umgebung {
                " (dabei die Variable erhöhen oder entfernen)"
            } else {
                ""
            }
        )),
    }
    text
}

/// „6,3 GiB“ ab 1 GiB, sonst „512 MiB“.
fn mib_text(mb: usize) -> String {
    if mb >= 1024 {
        let zehntel = (mb * 10).div_ceil(1024);
        format!("{},{} GiB", zehntel / 10, zehntel % 10)
    } else {
        format!("{mb} MiB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_aus_freiem_speicher_mit_grenzen() {
        // 32-GB-Rechner mit 24 GiB frei: 60 % davon.
        assert_eq!(budget_mb(Some(24 * 1024 * 1024), None), 14_745);
        // Fast voll: Untergrenze.
        assert_eq!(budget_mb(Some(512 * 1024), None), UNTERGRENZE_MB);
        // Sehr großer Rechner: Obergrenze.
        assert_eq!(budget_mb(Some(512 * 1024 * 1024), None), OBERGRENZE_MB);
        // Ohne /proc/meminfo: alter fester Wert.
        assert_eq!(budget_mb(None, None), ERSATZ_MB);
    }

    #[test]
    fn umgebung_schlaegt_ableitung_und_ist_nicht_begrenzt() {
        assert_eq!(budget_mb(Some(24 * 1024 * 1024), Some("300")), 300);
        assert_eq!(budget_mb(None, Some(" 100000 ")), 100_000);
        // Ungültig oder 0: wird übergangen, das abgeleitete Budget gilt.
        assert_eq!(budget_mb(None, Some("viel")), ERSATZ_MB);
        assert_eq!(budget_mb(None, Some("0")), ERSATZ_MB);
        assert_eq!(budget_mb(None, Some("-5")), ERSATZ_MB);
    }

    #[test]
    fn meminfo_wird_gelesen() {
        let text = "MemTotal:       65000000 kB\nMemFree:  1 kB\nMemAvailable:   52428800 kB\n";
        assert_eq!(meminfo_verfuegbar_kib(text), Some(52_428_800));
        assert_eq!(meminfo_verfuegbar_kib("MemTotal: 5 kB\n"), None);
        assert_eq!(meminfo_verfuegbar_kib("MemAvailable: 5 MB\n"), None);
        // Der echte Rechner, auf dem die Tests laufen, hat eine lesbare Angabe.
        if std::path::Path::new("/proc/meminfo").exists() {
            assert!(verfuegbar_kib().is_some_and(|k| k > 0));
        }
    }

    #[test]
    fn fehlertext_nennt_bedarf_budget_frei_und_abhilfe() {
        // Genug frei: Umgebungsvariable mit konkretem Wert vorschlagen.
        let t = zu_wenig_text(
            "Die Methode Pyramide mit 12 Aufnahmen bei 8256 × 5504 px",
            7000 * MIB,
            6000,
            Some(20 << 20),
            false,
        );
        assert!(
            t.starts_with(
                "Die Methode Pyramide mit 12 Aufnahmen bei 8256 × 5504 px braucht etwa 6,9 GiB"
            ),
            "{t}"
        );
        assert!(t.contains("eingeplant sind 5,9 GiB"), "{t}");
        assert!(t.contains("frei sind gerade 20,0 GiB"), "{t}");
        assert!(t.contains("FOKUSSTAPEL_SPEICHER_MB=11700"), "{t}");
        // Zu wenig frei: Programme schließen, weniger Aufnahmen.
        let t = zu_wenig_text(
            "Die Methode Gewichtet",
            7000 * MIB,
            4000,
            Some(6 << 20),
            false,
        );
        assert!(t.contains("frei sind gerade 6,0 GiB"), "{t}");
        assert!(
            t.contains("Andere Programme schließen, bis etwa 11,5 GiB frei sind"),
            "{t}"
        );
        assert!(!t.contains(UMGEBUNG), "{t}");
        // Budget aus der Umgebungsvariable: die Abhilfe nennt sie.
        let t = zu_wenig_text(
            "Die Methode Pyramide",
            7000 * MIB,
            500,
            Some(20 << 20),
            true,
        );
        assert!(
            t.contains("mit der Umgebungsvariable FOKUSSTAPEL_SPEICHER_MB=500 festgelegt"),
            "{t}"
        );
        assert!(
            t.contains("den Wert auf 11700 erhöhen oder die Variable entfernen"),
            "{t}"
        );
        let t = zu_wenig_text("Die Methode Pyramide", 7000 * MIB, 500, Some(6 << 20), true);
        assert!(t.contains("FOKUSSTAPEL_SPEICHER_MB=500 festgelegt"), "{t}");
        assert!(
            t.contains("Andere Programme schließen")
                && t.contains("Variable erhöhen oder entfernen"),
            "{t}"
        );
        // Ohne Angabe zum freien Speicher.
        let t = zu_wenig_text("Die Methode Tiefenkarte", 300 * MIB, 200, None, false);
        assert!(
            t.contains("braucht etwa 300 MiB") && !t.contains("frei sind gerade"),
            "{t}"
        );
    }
}
