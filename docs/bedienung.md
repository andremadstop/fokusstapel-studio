# Bedienung

Bedienablauf im Fenster und auf der Kommandozeile.

## Installieren

Voraussetzungen: Rust ab 1.95 (`rustup`), ein Vulkan-Treiber (Mesa genügt) und die Entwicklerpakete aus der [README](../README.md#bauen-und-installieren).

```sh
cargo install --locked --path crates/studio-app
install -Dm644 paket/fokusstapel-studio.desktop ~/.local/share/applications/fokusstapel-studio.desktop
install -Dm644 paket/fokusstapel-studio.svg ~/.local/share/icons/hicolor/scalable/apps/fokusstapel-studio.svg
install -Dm644 paket/fokusstapel-studio.metainfo.xml ~/.local/share/metainfo/fokusstapel-studio.metainfo.xml
update-desktop-database ~/.local/share/applications 2>/dev/null || true
```

`cargo install` legt das Programm nach `~/.cargo/bin/`. Das Verzeichnis muss im `PATH` der Desktop-Sitzung stehen, sonst findet der Startmenü-Eintrag das Programm nicht. Entfernen: `cargo uninstall studio-app` und die drei Dateien löschen.

## Öffnen

![Fenster mit einer Fokusreihe und zwei Ergebnissen](bilder/fenster.jpg)

Ordner wählen (**Strg+O**) oder Ordner bzw. Dateien ins Fenster ziehen. Die Quellbilder erscheinen links mit Miniatur, danach kommen die Schärfebalken. Der Fenstertitel nennt die offene Reihe. Beim Start: `fokusstapel-studio ORDNER`. Der Startmenü-Eintrag öffnet das Fenster ohne Ordner; einzelne Bilddateien nimmt das Programm beim Start nicht an, deshalb meldet es sich nicht als Bildbetrachter im Dateimanager an.

## Prüfen

Klick auf ein Quellbild zeigt es groß, **Bild↑/Bild↓** wechselt. Der Haken schließt ein Bild vom Rendern aus.

Der Schärfebalken ist relativ: Das schärfste Bild der Reihe füllt ihn ganz, die anderen im Verhältnis dazu. So sieht man, wo die Schärfe durch die Reihe wandert. Den gemessenen Anteil scharfer Fläche nennt der Tooltip.

## Einstellen und rendern

Rechts: Methode (Gewichtet, Tiefenkarte, Pyramide), Radius, Glättung, Ausrichten. Standard ist Pyramide mit Radius 8 und Glättung 4. Beim Wechsel der Methode springen Radius und Glättung auf deren Werkseinstellung (Gewichtet 16/10, Tiefenkarte 8/4, Pyramide 8/4), bis man einen der beiden Regler selbst bewegt; danach bleiben die eigenen Werte stehen. Belichtung und Ausgabeformat liegen unter „Mehr“; die Zeile nennt ihren Stand (etwa „Mehr · TIFF“ oder „Mehr · JPEG 92 · +0,5 EV“).

| Methode | Prinzip | Radius | Glättung |
|---|---|---|---|
| Gewichtet | Mischung aller Bilder nach lokalem Kontrast | Fenster der Kontrastmessung | Weichheit der Gewichte |
| Tiefenkarte | je Pixel das schärfste Bild | Fenster der Schärfemessung | Glättung der Tiefenkarte |
| Pyramide | Laplace-Pyramide, Detailbänder aus dem jeweils schärfsten Bild | Umgebung im Feinband | Mischweite zwischen den Bildern im Feinband |

**Strg+R** rendert die aktiven Bilder. Der Fortschritt zeigt die Stufe, Abbrechen ist jederzeit möglich. Gesperrte Knöpfe nennen per Tooltip, was fehlt.

## Vergleichen

Jedes Ergebnis wird eine Karte der Ausgabeliste unten (Miniatur, Methode, Radius, Glättung, Dauer wie „52 s“ oder „1:24 min“) und bleibt dort stehen. **Leertaste** oder der Knopf „Vorher/Nachher“ schaltet den Teiler: links das aktive Ergebnis, rechts das gewählte Quellbild, beide auf dem Bild beschriftet. **1** zeigt 100 %, **0** passt ein; der Knopf über dem Bild schaltet zwischen beidem.

![Vorher/Nachher-Teiler](bilder/vergleich.jpg)

## Retuschieren

**B**, der Knopf „Pinsel“ über dem Bild oder Bearbeiten → Pinsel schaltet den Pinsel am aktiven Ergebnis ein. Quelle ist das links gewählte Quellbild (ausgerichtet auf das Ergebnis) oder per Rechtsklick in der Ausgabeliste ein anderes Ergebnis. Größe in Bildschirmpunkten (Standard 40 pt, unabhängig vom Zoom; der Tooltip nennt die Größe in Bildpixeln) mit Regler oder **[** / **]**, Härte mit Regler (100 % = harte Kante). **Strg+Z** nimmt einen Strich zurück, **Strg+Umschalt+Z** stellt ihn wieder her. Die Retusche wird kurz nach dem letzten Strich im Hintergrund gesichert; das gerenderte Bild bleibt unverändert. „Retusche verwerfen …“ (Menü Bearbeiten) löscht alle Striche des Ergebnisses.

![Retusche mit dem Pinsel](bilder/retusche.jpg)

## Speichern

**Strg+S** speichert das aktive Ergebnis als TIFF 16 Bit, PNG 16 Bit oder JPEG mit Qualität. EXIF kommt aus dem ersten Quellbild. Standardname: `<ordnername>_<methode>-<radius>-<glaettung>.<ext>`, etwa `reihe_pyramide-8-4.tiff` (das Methodenwort ist unabhängig von der Sprache der Oberfläche), bei retuschierten Ergebnissen mit Zusatz `_r`. Gespeichert wird das retuschierte Bild samt der letzten Striche: Sind noch Striche ungesichert, schreibt der Hintergrund sie zuerst (Meldung „Retusche wird gespeichert …“, die Knöpfe zum Speichern sind solange gesperrt), danach geht es von selbst weiter. Die Oberfläche bleibt dabei bedienbar.

## Stapelverarbeitung

Stapel → Stapelverarbeitung … öffnet die Warteschlange in der Mitte. Ordner per Auswahl oder ins Fenster ziehen; ein Ordner lässt sich nach Zeitabstand oder fester Bildzahl in Reihen teilen. Alle Reihen laufen nacheinander mit denselben Einstellungen (beim Öffnen aus der offenen Sitzung übernommen). Ziel ist der Arbeitsordner jeder Reihe oder ein angegebener Ordner. Die Liste zeigt je Reihe Name, Bildzahl und Stand; wo die Reihe liegt, verrät der Tooltip auf der Bildzahl. Solange der Stapel läuft, ist Rendern im Fenster gesperrt und umgekehrt.

![Stapelverarbeitung](bilder/stapel.jpg)

Ohne Fenster:

```sh
fokusstapel-studio stapeln ORDNER… --methode pyramide --radius 8 --glaettung 4 --ausgabe tiff --ziel ORDNER
```

Ohne `--radius` und `--glaettung` gilt die Werkseinstellung der Methode (`--methode gewichtet` rechnet also mit 16/10).

Arbeitsspeicher: Die Engine plant mit 60 % des gerade freien Speichers (1–32 GiB). Reicht das nicht, sagt die Meldung, wie viel gebraucht wird und was zu tun ist; festlegen lässt sich das Budget mit `FOKUSSTAPEL_SPEICHER_MB=WERT` (ganze MiB) vor dem Aufruf, für Fenster und Kommandozeile gleich.

Weitere Optionen (`--qualitaet`, `--belichtung`, `--ohne-ausrichten`, `--teilen`), die englischen Namen und die Exitcodes: [README](../README.md#kommandozeile) und `fokusstapel-studio --hilfe`.

## Tastenkürzel

| Taste | Wirkung |
|---|---|
| Strg+O | Ordner öffnen |
| Strg+R | Rendern |
| Strg+S | Speichern |
| Strg+Q | Beenden |
| Leertaste | Vorher/Nachher |
| 1 | 100 % |
| 0 | Einpassen |
| Bild↑ / Bild↓ | Voriges / nächstes Quellbild |
| F1 | Hilfe |
| Esc | Abbrechen, Hilfe oder Dialog schließen |
| B | Pinsel an/aus |
| [ / ] | Pinsel kleiner / größer |
| Strg+Z / Strg+Umschalt+Z | Retusche rückgängig / wiederholen |

## Zeitprotokoll

Mit `FOKUSSTAPEL_PROTOKOLL=1 fokusstapel-studio ORDNER` schreibt das Programm je Hintergrundauftrag (Miniatur, Schärfe, Großbild, Export), je hochgeladener Bildkachel, je Pinselschritt und je Bild der Oberfläche über 34 ms eine Zeile mit Zeitstempel auf stderr. Die Zeilen nennen nur Dateinamen. Gedacht für Leistungsmessungen an eigenen Reihen.

## Wo was liegt

- Sitzung: `<quellordner>/.fokusstapel-studio/sitzung.json`; ist der Quellordner schreibgeschützt, unter `$XDG_DATA_HOME/fokusstapel-studio/sitzungen/`.
- Ergebnisse: `<arbeitsordner>/ergebnisse/<nnn>/` mit `stapel.tiff`, `stapel.json`, `vorschau.png`, bei der Methode Tiefenkarte zusätzlich `tiefe16.tiff` (Tiefenkarte, 16 Bit), nach einer Retusche zusätzlich `retusche/`.
- Kommandozeile (`stapeln`): Ohne `--ziel` liegt das Bild direkt im Arbeitsordner als `<ordner>_<methode>-<radius>-<glättung>.<endung>`. Den Arbeitsordner (und damit `ergebnisse/`) legt `stapeln` auch mit `--ziel` im Quellordner an.
- Eine Auswahl einzelner Dateien (oder eine geteilte Reihe der Stapelverarbeitung) hat ihren eigenen Arbeitsordner `<arbeitsordner>/auswahl-<hash>/`.
- Quellbilder werden nie verändert, verschoben oder gelöscht.
