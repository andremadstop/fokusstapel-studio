# Änderungen

Alle nennenswerten Änderungen an diesem Projekt. Format nach [Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionen nach [Semantic Versioning](https://semver.org/lang/de/).

## 0.1.0 – 2026-12-06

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
- Bitgleich wiederholbare Ergebnisse (unabhängig von Kachelung und Threadzahl); `stapel.json` neben jedem Ergebnis hält Version, Verfahren, Parameter und die SHA-256 der Quellbilder fest.
- Laufzeit, gemessen an 18 CR3 mit 24 Mpx auf 8 Kernen / 16 Threads: Gewichtet 39 s, Tiefenkarte 33 s, Pyramide 52 s; Vorschau und Export danach 1,2 s.
