# Design guide

**The source of the values is `crates/fokus-gestaltung/src/stil.rs`**; this document explains them.
The test `ds_16_leitfaden_nennt_jedes_token` (in `tore.rs`) compares the constant names of
both files: whoever adds or renames a token changes both.

The codes in parentheses (DS-01 … DS-16 for design, BF-01 … BF-05 for accessibility,
TXT-… for texts) are rule numbers. The gate tests in `tore.rs` and the gallery tests carry
them in their names, so that a failing test points to the rule here.

## 1. Layers

1. **Raw colours** (`stil::roh`): named after their hue (`SCHIEFER_900`, `POLLEN`). Only colour sets
   refer to them.
2. **Colour set** (`stil::Farbsatz`, sets `DUNKEL` and `HELL`): one role per meaning.
3. **Role constants** for existing code: the roles of the default set `DUNKEL`. New
   components read `stil::farben(ctx)` and thereby follow the theme.

Outside `stil.rs` there are no colour, spacing, font or radius literals (DS-01,
gate tests `ds_01_…`, `ds_03_…`, `ds_05_…`).

## 2. Colour roles

| Constant | Role | Dark | Light | Rule |
|---|---|---|---|---|
| `HINTERGRUND` | window background, side panels | SCHIEFER_900 | PAPIER_GRUND | |
| `FLAECHE` | cards, windows, calm message area | SCHIEFER_850 | PAPIER_HELL | |
| `FLAECHE_ERHABEN` | control at rest, box | SCHIEFER_800 | PAPIER_ERHABEN | |
| `RAHMEN` | borders of controls, status graphics | SCHIEFER_500 | PAPIER_RAHMEN | BF-04 ≥ 3 : 1 |
| `TRENNER` | purely decorative line | SCHIEFER_700 | PAPIER_LINIE | exempt from BF-04 |
| `TEXT` | body text | PAPIER | SCHIEFER_100 | BF-03 ≥ 4.5 : 1 |
| `TEXT_LEISE` | secondary text, units | SCHIEFER_400 | SCHIEFER_600 | BF-03 ≥ 4.5 : 1 |
| `AKZENT` | running, selected, focus | POLLEN | POLLEN_TIEF | |
| `SCHAERFE` | sharpness display, sharpness bar | FUCHSIE | FUCHSIE_TIEF | |
| `FORTSCHRITT` | fill of progress bars with text on top | FUCHSIE_TIEF | FUCHSIE_ZART | text on top ≥ 4.5 : 1; fill against track only 2.2–2.7 : 1, acceptable because the text carries the number |
| `ZUSTAND_OK` | checked, done | SALBEI | SALBEI_TIEF | |
| `ZUSTAND_WARNUNG` | quality at risk, attention | POLLEN | POLLEN_TIEF | |
| `ZUSTAND_HALT` | run stopped, action needed | ROST | ROST_TIEF | |
| `MELDUNG_GRUND` | message area with a persistent message | WEINROT | LACHS_HELL | |

Set roles without their own constant (only via `farben(ctx)`): `flaeche_hover`, `flaeche_vertieft`,
`text_auf_akzent` (text on accent fill, BF-03), `text_auf_schaerfe`, `zustand_hinweis`.

Image-related roles apply in both sets, because the image has its own brightness:
`BILD_UNGETOENT` (image without tint), `BILD_GRUND`, `BILD_TEXT` and `BILD_HILFSLINIE`
(only on `BILD_PLATTE`, DS-15), `BILD_PLATTE`, `BILD_ABDUNKELN`, `DIAGRAMM`.
`mit_deckkraft(token, alpha)` derives
masks from a token.

**Status colours only for states** (DS-06). Every status display also carries a symbol and
a word (BF-05).

`AKZENT` and `ZUSTAND_WARNUNG` share the raw colour POLLEN in the dark set; they differ only
in their role.

### Raw colours

Dark: `SCHIEFER_950` (recess), `SCHIEFER_900`, `SCHIEFER_850`, `SCHIEFER_800`, `SCHIEFER_700`,
`SCHIEFER_500` (border), `SCHIEFER_400`, `PAPIER`. Light: `PAPIER_GRUND`, `FUCHSIE_ZART`, `PAPIER_HELL`,
`PAPIER_ERHABEN`, `PAPIER_LINIE`, `PAPIER_RAHMEN`, `SCHIEFER_600`, `SCHIEFER_100`. Hues with a
deep variant for light: `FUCHSIE`/`FUCHSIE_TIEF`, `POLLEN`/`POLLEN_TIEF`, `SALBEI`/`SALBEI_TIEF`,
`ROST`/`ROST_TIEF`, `EISBLAU`/`EISBLAU_TIEF`, plus `WEINROT`, `LACHS_HELL`, `WEISS`, `SCHWARZ`.

## 3. Spacing, heights, radii

- Scale `stil::abstand` on the 4-point grid: `XXS` 2 · `XS` 4 · `S` 8 · `M` 12 · `L` 16 ·
  `XL` 24 · `XXL` 32 (DS-03). More space means higher importance.
- Margins via `stil::rand(waagrecht, senkrecht)` from values of the scale. `SKALA` lists all values
  for tests. `STRICH` (1) is the border width; margin plus stroke gives a scale value
  (message area: `S - STRICH`).
- Target heights (DS-04): `HOEHE_KLEIN` 24 (minimum size WCAG 2.5.8), `HOEHE` 36 (default, egui
  `interact_size.y`), `HOEHE_HAUPT` 44 (main action of the step).
- Radii: `RADIUS_KLEIN` 4 · `RADIUS` 8 (controls) · `RADIUS_GROSS` 12 (windows, cards).
- Density (DS-14): one level, `item_spacing` = `S`, button padding `M` × `S`.
- Transitions: `DAUER_UEBERGANG` = 1/12 s (egui default), no decorative animation (DS-12).

## 4. Fonts

Atkinson Hyperlegible Next 400/700 (OFL), symbols from Ubuntu, Noto Emoji and emoji-icon-font of
the egui fonts (feature `monochrome_emoji_fonts`; without them the app showed tofu, DS-11).

| Constant | Size | Use |
|---|---|---|
| `SCHRIFT_KLEIN` | 14 | sublines, overlays on the image, monospace |
| `SCHRIFT` | 17 | body text, buttons |
| `SCHRIFT_BETONT` | 20 | subheading |
| `SCHRIFT_TITEL` | 24 | heading (`TextStyle::Heading`, bold) |
| `SCHRIFT_KENNZAHL` | 28 | large metric |

`SCHRIFT_FERN` (64) deliberately sits outside the five levels: large digits with a short unit,
never body text.

`TYPOSKALA` lists the five levels for tests. `stil::zahl(groesse)` sets the bold weight (family `FETT`) for numbers and headings. No italics, no
all caps. egui 0.37 does not enable OpenType features; for equal-width digits there is
`stil::tabellenzahl` (section 6).

## 5. Symbols (DS-11)

Only characters for which one of the fonts has a glyph. The gate test
`ds_11_jedes_symbol_hat_eine_glyphe` fails as soon as a symbol in the source code would render as tofu.
Levels: ℹ note · ⚠ warning · ⛔ stop; resolved ✔; expand ⏵/⏷. Keyboard shortcuts are written
out ("Pfeil links/rechts") instead of as arrow characters.

## 6. Components (DS-08, DS-09)

Catalogue in `crates/fokus-gestaltung/src/komponenten.rs`. All states are shown by the gallery tests
`galerie_schnappschuesse_hell_dunkel_960_1920` and `galerie_knopfzustaende_hover_und_gedrueckt`;
their pixel references are in `crates/fokus-gestaltung/tests/snapshots/galerie-*.png` and `knopf-*.png`. The
gallery is a test, not a view in the app.

| Component | States in the gallery |
|---|---|
| Button primary / secondary / destructive (`knopf_primaer`, `knopf_sekundaer`, `knopf_zerstoererisch`) | normal, hover, pressed, disabled with reason (`mit_grund`) |
| Level row (`stufe`, `stufenfarbe`) | note, warning, stop, resolved |
| Status dot (`punkt`, always with text) | OK, warning, stop, disconnected |
| Progress (`fortschritt`, text above the bar) | empty, running, done |
| Empty state (`leer`) | text and button (DS-10) |

Other building blocks: `navigation::ansichten` (view switcher) and `bild::ansicht` (GPU tiles, fit, 100 %, zoom,
panning and 200 % loupe). The gallery `navigation-*.png` checks both themes at 960 and
1920 pixels.

`stil::tabellenzahl` uses the monospace family for counters and metrics, because the bold
Atkinson font has digits of different widths. Status characters are ○, • and ✔, always with a word.

## 7. Contrast (BF-03, BF-04)

`stil::kontrast(a, b)` calculates according to WCAG 2.2. The test `bf_03_bf_04_kontraste_in_beiden_saetzen`
checks in both sets every text role against every surface for ≥ 4.5 : 1, and `RAHMEN`, accent,
sharpness and the status colours against the surfaces for ≥ 3 : 1.
