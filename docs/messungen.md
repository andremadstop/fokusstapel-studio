# Messungen

**Deutsch** · [English](measurements.md)

Kennzahlen der drei Methoden an echten Fokusreihen, jeweils mit der Werkseinstellung (Gewichtet 16/10, Tiefenkarte 8/4, Pyramide 8/4). Die Reihen selbst liegen nicht im Repo; wie man dieselben Messungen an eigenen Reihen wiederholt, steht [unten](#selbst-messen).

## Reihen

| Reihe | Aufnahmen | Motiv | Besonderheit |
|---|---|---|---|
| 1 | 18 RAW, 26 MP | Pflanze vor dunklem Grund, Nachtaufnahme, f/8 | dunkler, verrauschter Grund |
| 2 | 18 RAW, 26 MP | wie Reihe 1, andere Ansicht | Belichtung der Aufnahmen bis ±10 % |
| 3 | 31 RAW, 26 MP | Makro | starke Fokusatmung (Maßstab ändert sich um rund 30 %), letzte Aufnahme nicht ausrichtbar |

Ergebnisrahmen nach dem Ausrichten: 6256 × 4172 px.

## Bildkennzahlen

| Reihe, Methode | Schärfe rel. | Lichthof-Index | Grund gegen Quellmittel | Lichter ≥ 98 % |
|---|---|---|---|---|
| **Reihe 1** | | | | |
| Gewichtet 16/10 | 0,920 | 0,021 | −0,9 … +1,1 % | 0,0069 % |
| Tiefenkarte 8/4 | 0,982 | 0,022 | −0,3 … +0,8 % | 0,0069 % |
| Pyramide 8/4 | 0,814 | 0,045 | −3,6 % ¹ | 0,0070 % |
| **Reihe 2** | | | | |
| Gewichtet 16/10 | 0,936 | 0,062 | −0,3 … +0,8 % | 0,0139 % |
| Tiefenkarte 8/4 | 0,987 | 0,068 | +0,0 … +1,1 % | 0,0135 % |
| Pyramide 8/4 | 0,914 | 0,123 | −2,5 % ¹ | 0,0135 % |
| **Reihe 3** | | | | |
| Gewichtet 16/10 | 0,939 | 0,036 | +1,5 … +2,2 % | 3,83 % |
| Tiefenkarte 8/4 | 0,993 | 0,038 | −2,7 … +0,2 % | 3,93 % |
| Pyramide 8/4 | 0,975 | 0,067 | −2,7 % ¹ | 3,91 % |

¹ Für die Pyramide: Median der dunkelsten 30 % des Bildes gegen dieselbe Größe im Quellmittel.

In keinem Ergebnis gibt es schwarze Flecken im Motiv (`studio_pruefstand flecken`).

Was die Spalten messen (Hilfsgrößen, keine Wahrnehmungsmessung):

- **Schärfe rel.:** Das Bild wird in 8 × 8 Regionen geteilt, je Region die Laplace-Varianz der Luminanz bestimmt (nach Glättung mit σ = 1 px) und um Helligkeitsunterschiede bereinigt. Angegeben ist der Median über die Motivregionen von „Wert ÷ bester Wert der Region“. 1,0 heißt: überall das schärfste Bild der Messung. Werte sind nur innerhalb einer Reihe vergleichbar; Gewichtet und Pyramide stammen aus einer gemeinsamen Messung, Tiefenkarte aus einer zweiten an denselben Reihen.
- **Lichthof-Index:** An den 0,5 % stärksten Kanten wird ein Profil quer zur Kante gelegt: mittlere Aufhellung der dunklen Seite 4–40 px neben der Kante über ihrem Grund 52–64 px entfernt, geteilt durch den Kantenkontrast. Median über die Kanten, die in allen verglichenen Bildern auswertbar sind (12 700–14 600 Kanten je Reihe). Kleiner ist besser.
- **Grund gegen Quellmittel:** mittlere Helligkeit in fünf Flecken von 150 × 150 px im glatten Hintergrund (vier Ecken, oben Mitte) gegen das Mittel der ausgerichteten Aufnahmen; kleinster und größter Wert. Ziel: höchstens 3 % darunter.
- **Lichter ≥ 98 %:** Anteil der Pixel, bei denen ein Kanal mindestens 98 % des 16-Bit-Wertebereichs erreicht.

## Laufzeit und Arbeitsspeicher

**26 MP**, 18 bzw. 31 Aufnahmen, Rahmen 6256 × 4172 px, ganze Pipeline ab RAW (Einlesen, Ausrichten, Verschmelzen, Schreiben). Gemessen unter Fremdlast, die Zeiten sind deshalb nur grob. Arbeitsspeicher = Spitze des Prozesses (`VmHWM`).

| Methode | Reihe 1 (18 Aufnahmen) | Reihe 3 (31 Aufnahmen) |
|---|---|---|
| Gewichtet 16/10 | 63 s · 3,2 GiB | 212 s · 3,3 GiB ² |
| Tiefenkarte 8/4 | 48 s · 3,3 GiB | 114 s · 3,2 GiB |
| Pyramide 8/4 | 109 s · 3,7 GiB | 162 s · 3,9 GiB |

² lief parallel zu einer zweiten Messung; Gewichtet mit 8/8 bzw. 22/14 brauchte ohne diese Last 96–99 s.

**45 MP**: Aufnahmen auf 8256 × 5504 px hochskaliert (16-Bit-TIFF, je 272 MB), über die Kommandozeile `fokusstapel-studio stapeln`, Ausgabe 8250 × 5498 px.

| Lauf | Speicherbudget | Laufzeit | Arbeitsspeicher |
|---|---|---|---|
| Gewichtet 16/10, 12 Aufnahmen | aus freiem Speicher | 282 s | 5,4 GiB |
| Tiefenkarte 8/4, 12 Aufnahmen | aus freiem Speicher | 140 s | 5,5 GiB |
| Pyramide 8/4, 12 Aufnahmen | aus freiem Speicher | 303 s | 5,3 GiB |
| Pyramide 8/4, 40 Aufnahmen | 14 745 MiB (Rechner mit 32 GB) | 1049 s ³ | 5,7 GiB |
| Pyramide 8/4, 40 Aufnahmen | 7 200 MiB | 569 s | 4,5 GiB |

³ parallel zu einem vollen Testlauf. Arbeitsdateien auf der Platte bei 40 Aufnahmen: bis 48,5 GB, danach entfernt.

Das Speicherbudget beträgt 60 % des freien Arbeitsspeichers (1–32 GiB). Reicht es nicht, nennt die Meldung den Bedarf; festlegen lässt es sich mit `FOKUSSTAPEL_SPEICHER_MB=WERT` (ganze MiB). Die Pyramide rechnet immer in Kacheln von höchstens 256 px Kantenlänge; Kachelgröße und Threadzahl ändern das Ergebnis nicht (Test `kacheln_und_threads_sind_bitgleich` in `crates/fokus-stapler/tests/fusion_pyramide.rs`).

## Selbst messen

Der Prüfstand ist ein Beispielprogramm der Engine. Er liest die Quellbilder nur, legt aber Ergebnisse und Messdaten im Datenordner ab.

```sh
cargo build --release -p fokus-stapler --example studio_pruefstand
target/release/examples/studio_pruefstand lauf QUELLORDNER DATENORDNER [--alt NAME=TIFF]
```

`lauf` rechnet jede Methode mit 8/4 und 16/10, jeden Lauf als eigenen Prozess mit Wanduhr und Spitzen-RAM, und misst danach alle Ergebnisse. Mit `--alt` kommen weitere, früher gerechnete Stapel in die Messung. Ergebnis: `DATENORDNER/messung/messung.json` mit allen Kennzahlen, dazu 100-%-Ausschnitte. Fertige Läufe (mit Protokoll `<Lauf>.json`) überspringt `lauf` beim nächsten Aufruf; den Ergebnisordner eines abgebrochenen Laufs vorher entfernen.

Einzelne Teilbefehle:

```sh
studio_pruefstand stapeln QUELLE ZIEL gewichtet|tiefenkarte|pyramide RADIUS GLAETTUNG
studio_pruefstand messen ZIEL REFERENZ.tiff NAME=TIFF…
studio_pruefstand flecken [--liste] TIFF…
```

Der Grund von Gewichtet und Tiefenkarte lässt sich an eigenen Reihen mit einem Test prüfen; er scheitert, wenn ein Fleck des glatten Grunds mehr als 3 % unter dem Quellmittel liegt:

```sh
FOKUS_GRUND_ECHT=REIHE[:REIHE…] cargo test --release -p fokus-stapler --test grund_echt -- --ignored --nocapture
```

Immer an Kopien der Reihen arbeiten: Die App legt ihren Arbeitsordner `.fokusstapel-studio/` im Quellordner an.
