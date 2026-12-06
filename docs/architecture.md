# Architecture

Six crates in one Cargo workspace. The user interface only knows the core. Method, radius and smoothing reach the engine only through `fokus_stapler::methoden_parameter`, never directly the internal procedures. For everything else the core uses other public parts of the engine: image reader and limits (`reihe`), aligned sources for retouching (`pipeline::ausgerichtet`), `stapeln` and its findings, EXIF and output (`Ausgabe`, `Tonwert`), publishing without overwriting (`atomar`) and the message for a full disk.

## Dependencies

```
                 studio-app  (window, binary fokusstapel-studio)
                 │      │       │
                 │      │       └──────────────┐
                 ▼      ▼                      ▼
        studio-kern   fokus-gestaltung ──▶ fokus-texte
                 │      (style, components)   (formatters, glossary, messages)
                 ▼
        fokus-stapler  (engine: RAW, alignment, three methods, output)
                 │
                 ▼
        fokus-qualitaet (geometry, calibration, test metrics)
```

| Crate | Purpose |
|---|---|
| `studio-app` | window with egui/eframe: menu, keyboard, source image list, image view, settings, output list, retouch brush, batch processing view |
| `studio-kern` | everything without a user interface: session, preview and sharpness values, rendering in the background, export, retouch, batch processing |
| `fokus-stapler` | stacking engine: RAW development, alignment, the weighted, depth map and pyramid procedures, output; the controls go through `methoden_parameter` (`Methode`, `MethodenParameter`, `optionen()`); plus its own command line for development and tests |
| `fokus-qualitaet` | metrics and geometry for alignment and the test bench |
| `fokus-gestaltung` | colour sets, spacing, fonts, building blocks (values in `stil.rs`, explained in [`style.md`](style.md)) |
| `fokus-texte` | a single text source: number and time format, glossary, message catalogue |

## Data flow when rendering

```
source folder ──read──▶ session ──active images + method/radius/smoothing──▶ methoden_parameter::optionen()
 (never modified)       (sitzung.json)                                              │
                                                                                    ▼
output list ◀── ergebnisse/<nnn>/ ◀── stapel.tiff, stapel.json, vorschau.png ◀── engine
     │                                 tiefe16.tiff (always for depth map, otherwise if available)
     ├──▶ comparison (before/after)
     ├──▶ retouch (brush from an aligned source image or another result, layer in retusche/)
     └──▶ export (TIFF 16 / PNG 16 / JPEG, EXIF from the first source image) ──▶ user's target
```

Computation (preview, rendering, export, batch processing, loading and saving the retouch) runs in background threads; the user interface receives progress and results as messages and stays responsive.

## Files

Session and results are kept in the working folder `<source-folder>/.fokusstapel-studio/`; if the source folder is read-only, under `$XDG_DATA_HOME/fokusstapel-studio/sitzungen/<hash>/`.

## External building blocks

User interface with egui/eframe on wgpu (Vulkan), RAW decoder rawler (LGPL-2.1, unmodified as a library), image files with `image` and `tiff`, parallelisation with rayon. Full list with licences: [CREDITS.md](../CREDITS.md).
