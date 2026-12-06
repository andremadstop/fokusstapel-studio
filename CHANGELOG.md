# Änderungen

Alle nennenswerten Änderungen an diesem Projekt. Format nach [Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionen nach [Semantic Versioning](https://semver.org/lang/de/).

## Unveröffentlicht

### Geändert

- Schnelleres Stapeln, gemessen an 18 CR3 mit 24 Mpx auf 8 Kernen / 16 Threads: Gewichtet 58 → 39 s, Tiefenkarte 52 → 33 s, Pyramide 76 → 52 s.
  - Das Ausrichten nimmt die Lanczos-3-Gewichte aus einer fein abgetasteten Kerntabelle statt zwei Sinus je Stützstelle zu rechnen (Fehler der Gewichte ≤ 6,8·10⁻⁹). Die Ergebnisbilder unterscheiden sich vom vorigen Stand an weniger als 0,1 % der Pixel um höchstens eine 16-Bit-Stufe. Bei der Tiefenkarte wechseln an diesen Stellen vereinzelt Entscheidungen zwischen benachbarten Aufnahmen.
  - Die Registrierung misst die Bildpaare parallel, so viele wie Threads und Speicherbudget zulassen. Das Ergebnis ist bitgleich zur Messung nacheinander.
  - Das Einlesen dauert 15 → 11 s, bitgleich. Die Prüfsumme des Entwicklungscaches wird blockweise parallel aus dem Speicher berechnet, statt die geschriebene Datei noch einmal zu lesen und auf einem Kern zu hashen. Vorschau und EXIF-Drehung laufen parallel je Aufnahme. Beim Fortsetzen eines abgebrochenen Laufs wird jede Cache-Datei nur noch einmal gelesen.
  - Der Entwicklungscache hat dadurch Schlüsselversion 3. Ein Arbeitsordner eines älteren Stands wird nicht weiterverwendet (Meldung „neuen Zielordner wählen“).
  - Das Ausrichten in voller Auflösung rechnet die Filtergewichte in einen festen Puffer und ohne Wandlung des Stützstellen-Index in eine Gleitkommazahl; ohne libm-Aufruf für die Grenzen des Stützbereichs. Etwa 12 % schneller, bitgleich.
  - Nach dem Stapeln dauern Vorschau und Export 2,3 → 1,2 s, bitgleich: Das Ergebnis-TIFF wird streifenweise parallel gelesen, und die EXIF-Daten der ersten RAW-Aufnahme kommen nur noch aus den Metadaten, ohne die Sensordaten zu dekodieren.
- Der Fortschritt der Stufe „Ausrichten“ erreicht jetzt 100 % (zählte bisher bis n−1 von n).
- Miniaturen werden erst mit dem nächsten Bild als Textur angelegt, nicht schon bei verborgenem Fenster. Ein spät eintreffendes Ergebnis für eine inzwischen neu geschriebene Datei ersetzt die Miniatur nicht mehr.

## 0.1.0 – 2026-12-05

Erste öffentliche Version.

### Hinzugefügt

- Einlesen von RAW-Dateien über rawler (`cr3`, `cr2`, `nef`, `arw`, `orf`, `rw2`, `raf`, `dng`, `pef`) sowie TIFF, JPEG und PNG; Rechnen in linearem RGB.
- Ausrichten per Ähnlichkeitstransformation (Verschiebung, Drehung, Maßstab), also auch bei Vergrößerungsänderung beim Fokussieren; abschaltbar.
- Drei Methoden mit Radius und Glättung und je eigener Werkseinstellung: Gewichtet (16/10), Tiefenkarte (8/4, legt die Tiefenkarte als 16-Bit-TIFF ab) und Pyramide (8/4, Standard).
- Angleichen von Vignettierung und Belichtung zwischen den Aufnahmen im Hintergrund; Belichtungskorrektur in Blenden.
- Rechnen in voller Auflösung in Kacheln, Speicherbudget aus dem freien Arbeitsspeicher, festlegbar mit `FOKUSSTAPEL_SPEICHER_MB`.
- Fenster mit Quellbildliste, Schärfebalken je Aufnahme, Bildansicht (Einpassen, 100 %, 200-%-Lupe), Ausgabeliste mit allen Ergebnissen und Vorher/Nachher-Teiler.
- Nicht zerstörender Retusche-Pinsel aus ausgerichteten Aufnahmen oder anderen Ergebnissen, mit Größe, Härte, Rückgängig und Wiederholen.
- Speichern als TIFF 16 Bit, PNG 16 Bit oder JPEG mit den EXIF-Daten der ersten Aufnahme.
- Stapelverarbeitung im Fenster und per Kommandozeile (`fokusstapel-studio stapeln` / `stack`), mit Teilen eines Ordners nach Zeitabstand oder Bildzahl.
- Oberfläche und Kommandozeile auf Deutsch und Englisch.
- Desktop-Datei, Icon und AppStream-Metadaten in `paket/`.
- Prüfstand für eigene Messungen (`crates/fokus-stapler/examples/studio_pruefstand.rs`).
