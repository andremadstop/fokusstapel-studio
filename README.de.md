# fokusstapel-studio

[English](README.md) · **Deutsch**

![Fenster mit einer Fokusreihe aus fünf Aufnahmen und zwei Ergebnissen](docs/bilder/fenster.jpg)

Fokusstapeln für Linux: Die App verrechnet eine Fokusreihe (gleiches Motiv, Schärfeebene von Bild zu Bild verschoben) zu einem Bild, das von vorn bis hinten scharf ist. Bedienung im Fenster oder auf der Kommandozeile.

## Was die App kann

- **Einlesen:** RAW über [rawler](https://github.com/dnglab/dnglab) (`cr3`, `cr2`, `nef`, `arw`, `orf`, `rw2`, `raf`, `dng`, `pef`), außerdem TIFF, JPEG und PNG. RGB bleibt bis zur Ausgabe linear.
- **Ausrichten:** Jede Aufnahme wird per Ähnlichkeitstransformation (Verschiebung, Drehung, Maßstab) auf eine Referenz registriert. Der Maßstab fängt die Vergrößerungsänderung beim Fokussieren (Fokusatmung) ab; das Ergebnis ist auf die gemeinsame Bildfläche beschnitten. Abschaltbar.
- **Drei Methoden**, jede mit den Reglern Radius und Glättung:
  - **Gewichtet:** Jedes Pixel ist eine Mischung aller Aufnahmen, gewichtet nach lokalem Kontrast. Gemischt wird in einer Laplace-Pyramide, das Ergebnis bleibt in der Spanne der Quellwerte. Weich, gut bei glatten Flächen und Haaren.
  - **Tiefenkarte:** Je Pixel wird die schärfste Aufnahme bestimmt; unsichere Stellen (texturloser Grund) übernehmen die Tiefe ihrer Umgebung, die Karte wird geglättet. Gut bei klaren Kanten; die Tiefenkarte liegt als 16-Bit-TIFF (`tiefe16.tiff`) im Ergebnisordner unter `.fokusstapel-studio/ergebnisse/<nnn>/`.
  - **Pyramide:** Die Aufnahmen werden in Laplace-Pyramiden zerlegt, je Band und Stelle entscheidet die Schärfe, welche Aufnahme beiträgt. Viel Detail, auch wo sich Kanten kreuzen. Standard.
- **Helligkeit angleichen:** Vor dem Mischen werden Vignettierung und Belichtungsunterschiede zwischen den Aufnahmen im Grund ausgeglichen, damit der Hintergrund nicht fleckig oder dunkler wird. Dazu eine Belichtungskorrektur in Blenden.
- **Volle Auflösung:** Gerechnet wird in Kacheln mit einem Speicherbudget aus dem freien Arbeitsspeicher; auch Reihen mit 45 MP je Bild laufen durch ([Messungen](docs/measurements.md), englisch).
- **Vergleichen:** Jedes Ergebnis bleibt als Karte in der Ausgabeliste. Ein Vorher/Nachher-Teiler stellt Ergebnis und Quellbild gegenüber, dazu 100 %, Einpassen und eine 200-%-Lupe.
- **Retusche:** Ein Pinsel malt aus einer ausgerichteten Aufnahme oder einem anderen Ergebnis ins aktive Ergebnis, mit Größe, Härte, Rückgängig und Wiederholen. Nicht zerstörend: Das gerenderte Bild bleibt unverändert.
- **Stapelverarbeitung:** Mehrere Ordner, oder ein Ordner geteilt nach Zeitabstand bzw. fester Bildzahl, laufen nacheinander mit denselben Einstellungen, im Fenster oder per Kommandozeile.
- **Speichern:** TIFF 16 Bit, PNG 16 Bit oder JPEG (Qualität 1–100), mit den EXIF-Daten der ersten Aufnahme.
- **Sprache:** Deutsch oder Englisch, aus der Umgebung (`LC_ALL`, `LC_MESSAGES`, `LANG`) oder unter Ansicht → Sprache.

Quellbilder werden nie verändert, verschoben oder gelöscht.

## Kommandozeile

```sh
fokusstapel-studio                     # Fenster
fokusstapel-studio ORDNER              # Fenster mit diesem Ordner
fokusstapel-studio stapeln ORDNER… [Optionen]
fokusstapel-studio --hilfe | --version
```

Beispiel: zwei Reihen mit der Methode Pyramide als JPEG in einen Zielordner.

```sh
fokusstapel-studio stapeln reihe-1 reihe-2 --methode pyramide --radius 8 --glaettung 4 \
    --ausgabe jpeg --qualitaet 92 --ziel ~/Bilder/gestapelt
```

| Option | Werte |
|---|---|
| `--methode` | `gewichtet`, `tiefenkarte`, `pyramide` (Standard) |
| `--radius`, `--glaettung` | 1–64 bzw. 0–20; ohne Angabe die Werkseinstellung der Methode (gewichtet 16/10, sonst 8/4) |
| `--ausgabe`, `--qualitaet` | `tiff` (Standard), `png`, `jpeg`; JPEG-Qualität 1–100 |
| `--belichtung` | Korrektur in Blenden, z. B. `0.5` |
| `--ohne-ausrichten` | Aufnahmen nicht ausrichten |
| `--teilen` | `zeit=SEKUNDEN` oder `anzahl=N`: einen Ordner in mehrere Reihen teilen |
| `--ziel` | Zielordner; ohne Angabe der Arbeitsordner der Reihe (`<ordner>/.fokusstapel-studio/`) |

Englische Namen gehen ebenso (`stack`, `--method weighted|depthmap|pyramid`, `--smoothing`, `--output`, …). Je Reihe eine Zeile auf stderr; Exitcode 0: alles fertig, 1: mindestens eine Reihe gescheitert, 2: Aufruf falsch.

## Bauen und installieren

Voraussetzungen: Linux (Wayland oder X11), Rust ab 1.95, ein Vulkan-Treiber (Mesa genügt), zum Bauen die Entwicklerpakete von Wayland, xkbcommon und X11 (unter Debian/Ubuntu: `libwayland-dev libxkbcommon-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev pkg-config`). Arbeitsspeicher: etwa 3–4 GiB für eine Reihe mit 26 MP je Bild, 5–6 GiB bei 45 MP.

```sh
cargo run --release -p studio-app -- /pfad/zur/fokusreihe
```

Installation mit Startmenü-Eintrag: [Bedienung → Installieren](docs/usage.md#install) (englisch).

## Mehr

- [Bedienung und Tastenkürzel](docs/usage.md) (englisch)
- [Messungen](docs/measurements.md) (englisch)
- [Architektur](docs/architecture.md) (englisch)
- [Mitarbeit](CONTRIBUTING.md) · [Sicherheit](SECURITY.md) · [Änderungen](CHANGELOG.md) · [Danksagung und Lizenzen](CREDITS.md) (alle englisch)

## Anpassung

Gebaut für den eigenen Bedarf. Wünsche gern als [Issue](https://github.com/andremadstop/fokusstapel-studio/issues/new/choose); eine Anpassung oder Weiterentwicklung für eigene Anwendungen ist auf Anfrage möglich: kontakt@souverain-systems.de.

## Danksagung

fokusstapel-studio baut auf der Arbeit anderer auf. Danke an:

- **Bibliotheken:** [egui/eframe](https://github.com/emilk/egui) für die Oberfläche, [rawler](https://github.com/dnglab/dnglab) zum Lesen der RAW-Dateien, [image](https://github.com/image-rs/image) und [tiff](https://github.com/image-rs/image-tiff) für Bilddateien, [rayon](https://github.com/rayon-rs/rayon) für paralleles Rechnen und die Schrift [Atkinson Hyperlegible Next](https://www.brailleinstitute.org/freefont/) des Braille Institute. Die vollständige Liste mit Lizenzen steht in [CREDITS.md](CREDITS.md).
- **Verfahren aus der Forschung:** Laplace-Pyramide (Burt & Adelson, 1983), Pyramidenfusion (Burt & Kolczynski, 1993), Fusionsgewichte nach Exposure Fusion (Mertens, Kautz & Van Reeth, 2007), Guided Filter (He, Sun & Tang, 2010), ECC-Ausrichtung (Evangelidis & Psarakis, 2008), das Fusionsmaß Q<sup>AB/F</sup> (Xydeas & Petrović, 2000) und Lanczos-Interpolation.
- **Andere freie Fokusstapel-Programme**, die einen Blick lohnen: [stackrr](https://github.com/bj4rnee/stackrr), [focus-stack](https://github.com/PetteriAimonen/focus-stack), [ShineStacker](https://github.com/lucalista/shinestacker) und [ChimpStackr](https://github.com/noah-peeters/ChimpStackr).
- **Werkzeuge:** geschrieben mit Hilfe von Claude Code und OpenAI Codex.

## Lizenz

[EUPL-1.2](LICENSE), Rechteinhaber Andre Stiebitz. Der RAW-Dekoder rawler steht unter LGPL-2.1 und wird unverändert als Bibliothek eingebunden; Einzelheiten in [CREDITS.md](CREDITS.md).
