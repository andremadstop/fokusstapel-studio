# Gestaltungsleitfaden

**Quelle der Werte ist `crates/fokus-gestaltung/src/stil.rs`**; dieses Dokument erklärt sie.
Der Test `ds_16_leitfaden_nennt_jedes_token` (in `tore.rs`) vergleicht die Konstantennamen
beider Dateien: Wer ein Token anlegt oder umbenennt, ändert beide.

Die Kürzel in Klammern (DS-01 … DS-16 für Gestaltung, BF-01 … BF-05 für Barrierefreiheit,
TXT-… für Texte) sind Regelnummern. Die Prüftore in `tore.rs` und die Galerie-Tests tragen
sie im Namen, damit ein roter Test auf die Regel hier zeigt.

## 1. Ebenen

1. **Rohfarben** (`stil::roh`): nach Farbton benannt (`SCHIEFER_900`, `POLLEN`). Nur Farbsätze
   verweisen darauf.
2. **Farbsatz** (`stil::Farbsatz`, Sätze `DUNKEL` und `HELL`): eine Rolle je Bedeutung.
3. **Rollen-Konstanten** für den Bestand: die Rollen des Betriebssatzes `DUNKEL`. Neue
   Komponenten lesen `stil::farben(ctx)` und folgen damit dem Thema.

Außerhalb von `stil.rs` gibt es keine Farb-, Abstands-, Schrift- oder Radiusliterale (DS-01,
Prüftore `ds_01_…`, `ds_03_…`, `ds_05_…`).

## 2. Farbrollen

| Konstante | Rolle | Dunkel | Hell | Regel |
|---|---|---|---|---|
| `HINTERGRUND` | Fenstergrund, Seitenleisten | SCHIEFER_900 | PAPIER_GRUND | |
| `FLAECHE` | Karten, Fenster, ruhige Meldungsfläche | SCHIEFER_850 | PAPIER_HELL | |
| `FLAECHE_ERHABEN` | Bedienelement in Ruhe, Kasten | SCHIEFER_800 | PAPIER_ERHABEN | |
| `RAHMEN` | Grenzen von Bedienelementen, Zustandsgrafik | SCHIEFER_500 | PAPIER_RAHMEN | BF-04 ≥ 3 : 1 |
| `TRENNER` | reine Zierlinie | SCHIEFER_700 | PAPIER_LINIE | von BF-04 ausgenommen |
| `TEXT` | Fließtext | PAPIER | SCHIEFER_100 | BF-03 ≥ 4,5 : 1 |
| `TEXT_LEISE` | Nebentext, Einheiten | SCHIEFER_400 | SCHIEFER_600 | BF-03 ≥ 4,5 : 1 |
| `AKZENT` | läuft gerade, gewählt, Fokus | POLLEN | POLLEN_TIEF | |
| `SCHAERFE` | Schärfeanzeige, Schärfebalken | FUCHSIE | FUCHSIE_TIEF | |
| `FORTSCHRITT` | Füllung von Fortschrittsbalken mit Text darauf | FUCHSIE_TIEF | FUCHSIE_ZART | Text darauf ≥ 4,5 : 1; Füllung gegen Spur nur 2,2–2,7 : 1, zulässig, weil der Text die Zahl trägt |
| `ZUSTAND_OK` | geprüft, fertig | SALBEI | SALBEI_TIEF | |
| `ZUSTAND_WARNUNG` | Qualität gefährdet, Aufmerksamkeit | POLLEN | POLLEN_TIEF | |
| `ZUSTAND_HALT` | Lauf steht, Handgriff nötig | ROST | ROST_TIEF | |
| `MELDUNG_GRUND` | Meldungsfläche mit stehender Meldung | WEINROT | LACHS_HELL | |

Satzrollen ohne eigene Konstante (nur über `farben(ctx)`): `flaeche_hover`, `flaeche_vertieft`,
`text_auf_akzent` (Text auf Akzent-Füllung, BF-03), `text_auf_schaerfe`, `zustand_hinweis`.

Bildnahe Rollen gelten in beiden Sätzen, weil das Bild seine eigene Helligkeit hat:
`BILD_UNGETOENT` (Bild ohne Einfärbung), `BILD_GRUND`, `BILD_TEXT` und `BILD_HILFSLINIE`
(nur auf `BILD_PLATTE`, DS-15), `BILD_PLATTE`, `BILD_ABDUNKELN`, `DIAGRAMM`.
`mit_deckkraft(token, alpha)` leitet
Masken aus einem Token ab.

**Zustandsfarben nur für Zustände** (DS-06). Jede Zustandsanzeige trägt zusätzlich Symbol und
Wort (BF-05).

`AKZENT` und `ZUSTAND_WARNUNG` teilen im Dunkel-Satz den Rohton POLLEN; getrennt sind sie nur
in der Rolle.

### Rohfarben

Dunkel: `SCHIEFER_950` (Vertiefung), `SCHIEFER_900`, `SCHIEFER_850`, `SCHIEFER_800`, `SCHIEFER_700`,
`SCHIEFER_500` (Rahmen), `SCHIEFER_400`, `PAPIER`. Hell: `PAPIER_GRUND`, `FUCHSIE_ZART`, `PAPIER_HELL`,
`PAPIER_ERHABEN`, `PAPIER_LINIE`, `PAPIER_RAHMEN`, `SCHIEFER_600`, `SCHIEFER_100`. Töne mit
tiefer Variante für Hell: `FUCHSIE`/`FUCHSIE_TIEF`, `POLLEN`/`POLLEN_TIEF`, `SALBEI`/`SALBEI_TIEF`,
`ROST`/`ROST_TIEF`, `EISBLAU`/`EISBLAU_TIEF`, dazu `WEINROT`, `LACHS_HELL`, `WEISS`, `SCHWARZ`.

## 3. Abstände, Höhen, Radien

- Skala `stil::abstand` auf dem 4-Punkt-Raster: `XXS` 2 · `XS` 4 · `S` 8 · `M` 12 · `L` 16 ·
  `XL` 24 · `XXL` 32 (DS-03). Mehr Abstand bedeutet höhere Wichtigkeit.
- Ränder über `stil::rand(waagrecht, senkrecht)` aus Werten der Skala. `SKALA` listet alle Werte
  für Tests. `STRICH` (1) ist die Rahmenstärke; Rand plus Strich ergibt einen Skalenwert
  (Meldungsfläche: `S - STRICH`).
- Zielhöhen (DS-04): `HOEHE_KLEIN` 24 (Mindestmaß WCAG 2.5.8), `HOEHE` 36 (Standard, egui
  `interact_size.y`), `HOEHE_HAUPT` 44 (Hauptaktion des Schritts).
- Radien: `RADIUS_KLEIN` 4 · `RADIUS` 8 (Bedienelemente) · `RADIUS_GROSS` 12 (Fenster, Karten).
- Dichte (DS-14): eine Stufe, `item_spacing` = `S`, Knopf-Innenrand `M` × `S`.
- Übergänge: `DAUER_UEBERGANG` = 1/12 s (egui-Standard), keine Zieranimation (DS-12).

## 4. Schrift

Atkinson Hyperlegible Next 400/700 (OFL), Symbole aus Ubuntu, Noto Emoji und emoji-icon-font der
egui-Schriften (Feature `monochrome_emoji_fonts`; ohne sie zeigte die App Tofu, DS-11).

| Konstante | Größe | Verwendung |
|---|---|---|
| `SCHRIFT_KLEIN` | 14 | Unterzeilen, Einblendungen auf dem Bild, Monospace |
| `SCHRIFT` | 17 | Fließtext, Knöpfe |
| `SCHRIFT_BETONT` | 20 | Zwischenüberschrift |
| `SCHRIFT_TITEL` | 24 | Überschrift (`TextStyle::Heading`, fett) |
| `SCHRIFT_KENNZAHL` | 28 | große Kennzahl |

`SCHRIFT_FERN` (64) steht bewusst außerhalb der fünf Stufen: große Ziffern mit kurzer Einheit,
nie Fließtext.

`TYPOSKALA` listet die fünf Stufen für Tests. `stil::zahl(groesse)` setzt den fetten Schnitt (Familie `FETT`) für Zahlen und Überschriften. Kein Kursiv, keine
Versalien. egui 0.37 schaltet keine OpenType-Merkmale ein; für gleich breite Ziffern gibt es
`stil::tabellenzahl` (Abschnitt 6).

## 5. Symbole (DS-11)

Nur Zeichen, für die eine der Schriften eine Glyphe hat. Das Prüftor
`ds_11_jedes_symbol_hat_eine_glyphe` scheitert, sobald ein Symbol im Quelltext Tofu ergäbe.
Stufen: ℹ Hinweis · ⚠ Warnung · ⛔ Halt; behoben ✔; Aufklappen ⏵/⏷. Tastenkürzel schreiben wir
aus („Pfeil links/rechts“) statt als Pfeilzeichen.

## 6. Komponenten (DS-08, DS-09)

Katalog in `crates/fokus-gestaltung/src/komponenten.rs`. Alle Zustände zeigen die Galerie-Tests
`galerie_schnappschuesse_hell_dunkel_960_1920` und `galerie_knopfzustaende_hover_und_gedrueckt`;
ihre Pixelreferenzen liegen unter `crates/fokus-gestaltung/tests/snapshots/galerie-*.png` und `knopf-*.png`. Die
Galerie ist ein Test, keine Ansicht in der App.

| Komponente | Zustände in der Galerie |
|---|---|
| Knopf primär / sekundär / zerstörerisch (`knopf_primaer`, `knopf_sekundaer`, `knopf_zerstoererisch`) | normal, Hover, gedrückt, deaktiviert mit Begründung (`mit_grund`) |
| Stufenzeile (`stufe`, `stufenfarbe`) | Hinweis, Warnung, Halt, behoben |
| Statuspunkt (`punkt`, immer mit Text) | OK, Warnung, Halt, getrennt |
| Fortschritt (`fortschritt`, Text über dem Balken) | leer, läuft, fertig |
| Leerer Zustand (`leer`) | Text und Knopf (DS-10) |

Weitere Bausteine: `navigation::ansichten` (Ansichtsumschalter) und `bild::ansicht` (GPU-Kacheln, Einpassen, 100 %, Zoom,
Verschieben und 200-%-Lupe). Die Galerie `navigation-*.png` prüft beide Themen bei 960 und
1920 Pixeln.

`stil::tabellenzahl` nutzt die Monospace-Familie für Zähler und Kennzahlen, weil die fette
Atkinson-Schrift verschieden breite Ziffern hat. Statuszeichen sind ○, • und ✔, immer mit Wort.

## 7. Kontrast (BF-03, BF-04)

`stil::kontrast(a, b)` rechnet nach WCAG 2.2. Der Test `bf_03_bf_04_kontraste_in_beiden_saetzen`
prüft in beiden Sätzen jede Textrolle gegen jede Fläche auf ≥ 4,5 : 1 und `RAHMEN`, Akzent,
Schärfe sowie die Zustandsfarben gegen die Flächen auf ≥ 3 : 1.
