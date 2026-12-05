# Architektur

Sechs Crates in einem Cargo-Workspace. Die Oberfläche kennt nur den Kern. Methode, Radius und Glättung gehen nur über `fokus_stapler::methoden_parameter` an die Engine, nie direkt an die internen Verfahren. Für alles andere nutzt der Kern weitere öffentliche Teile der Engine: Bildleser und Grenzen (`reihe`), ausgerichtete Quellen für die Retusche (`pipeline::ausgerichtet`), `stapeln` und Befund, EXIF und Ausgabe (`Ausgabe`, `Tonwert`), Veröffentlichen ohne Überschreiben (`atomar`) und die Meldung bei vollem Datenträger.

## Abhängigkeiten

```
                 studio-app  (Fenster, Binärdatei fokusstapel-studio)
                 │      │       │
                 │      │       └──────────────┐
                 ▼      ▼                      ▼
        studio-kern   fokus-gestaltung ──▶ fokus-texte
                 │      (Stil, Komponenten)   (Formatierer, Glossar, Meldungen)
                 ▼
        fokus-stapler  (Engine: RAW, Ausrichten, drei Methoden, Ausgabe)
                 │
                 ▼
        fokus-qualitaet (Geometrie, Kalibrierung, Prüfmetriken)
```

| Crate | Aufgabe |
|---|---|
| `studio-app` | Fenster mit egui/eframe: Menü, Tastatur, Quellbildliste, Bildansicht, Einstellungen, Ausgabeliste, Retusche-Pinsel, Ansicht der Stapelverarbeitung |
| `studio-kern` | alles ohne Oberfläche: Sitzung, Vorschau und Schärfewerte, Rendern im Hintergrund, Export, Retusche, Stapelverarbeitung |
| `fokus-stapler` | Stapel-Engine: RAW-Entwicklung, Ausrichtung, die Verfahren Gewichtet, Tiefenkarte und Pyramide, Ausgabe; die Regler gehen über `methoden_parameter` (`Methode`, `MethodenParameter`, `optionen()`); dazu eine eigene Kommandozeile für Entwicklung und Tests |
| `fokus-qualitaet` | Messgrößen und Geometrie für Ausrichtung und Prüfstand |
| `fokus-gestaltung` | Farbsätze, Abstände, Schrift, Bausteine (Werte in `stil.rs`, erklärt in [`stil.md`](stil.md)) |
| `fokus-texte` | eine Textquelle: Zahlen- und Zeitformat, Glossar, Meldungsverzeichnis |

## Datenfluss beim Rendern

```
Quellordner ──lesen──▶ Sitzung ──aktive Bilder + Methode/Radius/Glättung──▶ methoden_parameter::optionen()
 (nie ändern)          (sitzung.json)                                            │
                                                                                 ▼
Ausgabeliste ◀── ergebnisse/<nnn>/ ◀── stapel.tiff, stapel.json, vorschau.png ◀── Engine
     │                                  tiefe16.tiff (Tiefenkarte immer, sonst wenn verfügbar)
     ├──▶ Vergleich (Vorher/Nachher)
     ├──▶ Retusche (Pinsel aus ausgerichtetem Quellbild oder anderem Ergebnis, Ebene in retusche/)
     └──▶ Export (TIFF 16 / PNG 16 / JPEG, EXIF aus erstem Quellbild) ──▶ Ziel des Benutzers
```

Rechenarbeit (Vorschau, Rendern, Export, Stapelverarbeitung, Laden und Sichern der Retusche) läuft in Hintergrund-Threads; die Oberfläche bekommt Fortschritt und Ergebnisse als Nachrichten und bleibt bedienbar.

## Dateien

Sitzung und Ergebnisse liegen im Arbeitsordner `<quellordner>/.fokusstapel-studio/`, bei schreibgeschütztem Quellordner unter `$XDG_DATA_HOME/fokusstapel-studio/sitzungen/<hash>/`.

## Bausteine von außen

Oberfläche mit egui/eframe über wgpu (Vulkan), RAW-Dekoder rawler (LGPL-2.1, unverändert als Bibliothek), Bilddateien mit `image` und `tiff`, Parallelisierung mit rayon. Vollständige Liste mit Lizenzen: [CREDITS.md](../CREDITS.md).
