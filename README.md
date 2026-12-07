# fokusstapel-studio

**English** · [Deutsch](README.de.md)

![Window with a focus series of five shots and two results](docs/bilder/fenster-en.jpg)

Focus stacking for Linux: the app merges a focus series (same subject, plane of focus moved from shot to shot) into one image that is sharp from front to back. Use it in a window or from the command line.

## What the app does

- **Input:** RAW via [rawler](https://github.com/dnglab/dnglab) (`cr3`, `cr2`, `nef`, `arw`, `orf`, `rw2`, `raf`, `dng`, `pef`), plus TIFF, JPEG and PNG. RGB stays linear until output.
- **Alignment:** every shot is registered to a reference with a similarity transform (shift, rotation, scale). The scale term corrects the change in magnification while focusing (focus breathing); the result is cropped to the common image area. Can be switched off.
- **Three methods**, each with the controls radius and smoothing:
  - **Weighted:** every pixel is a blend of all shots, weighted by local contrast. Blending happens in a Laplacian pyramid, and the result stays within the range of the source values. Soft; good for smooth surfaces and hair.
  - **Depth map:** the sharpest shot is found for each pixel; uncertain areas (textureless background) take the depth of their surroundings, and the map is smoothed. Good for clear edges; the depth map is kept as a 16-bit TIFF (`tiefe16.tiff`) in the result folder under `.fokusstapel-studio/ergebnisse/<nnn>/`.
  - **Pyramid:** the shots are decomposed into Laplacian pyramids, and per band and location sharpness decides which shot contributes. Lots of detail, even where edges cross. Default.
- **Brightness matching:** before blending, vignetting and exposure differences between the shots are evened out in the background, so it does not turn blotchy or darker. An exposure correction in stops is available as well.
- **Full resolution:** processing runs in tiles with a memory budget derived from free RAM; even series with 45 MP per image are processed ([measurements](docs/measurements.md)).
- **Comparison:** every result stays as a card in the output list. A before/after divider shows the result next to the source image, plus 100 %, fit and a 200 % loupe.
- **Retouch:** a brush paints from an aligned shot or another result into the active result, with size, hardness, undo and redo. Non-destructive: the rendered image stays unchanged.
- **Batch processing:** several folders, or one folder split by time gap or a fixed number of images, run one after another with the same settings, in the window or from the command line.
- **Saving:** 16-bit TIFF, 16-bit PNG or JPEG (quality 1–100), with the EXIF data of the first shot.
- **Language:** German or English, taken from the environment (`LC_ALL`, `LC_MESSAGES`, `LANG`) or chosen under View → Language.

Source images are never modified, moved or deleted.

## Command line

```sh
fokusstapel-studio                     # window
fokusstapel-studio FOLDER              # window with this folder
fokusstapel-studio stack FOLDER… [options]
fokusstapel-studio --help | --version
```

Example: two series with the pyramid method as JPEG into a target folder.

```sh
fokusstapel-studio stack series-1 series-2 --method pyramid --radius 8 --smoothing 4 \
    --output jpeg --quality 92 --target ~/Pictures/stacked
```

| Option | Values |
|---|---|
| `--method` | `weighted`, `depthmap`, `pyramid` (default) |
| `--radius`, `--smoothing` | 1–64 and 0–20; if omitted, the method's default (weighted 16/10, otherwise 8/4) |
| `--output`, `--quality` | `tiff` (default), `png`, `jpeg`; JPEG quality 1–100 |
| `--exposure` | correction in stops, e.g. `0.5` |
| `--no-align` | do not align the shots |
| `--split` | `time=SECONDS` or `count=N`: split one folder into several series |
| `--target` | target folder; if omitted, the series' working folder (`<folder>/.fokusstapel-studio/`) |

The German names work as well (`stapeln`, `--methode gewichtet|tiefenkarte|pyramide`, `--glaettung`, `--ausgabe`, …). One line per series on stderr; exit code 0: all done, 1: at least one series failed, 2: wrong invocation.

## Build and install

Requirements: Linux (Wayland or X11), Rust 1.95 or later, a Vulkan driver (Mesa is enough), and for building the development packages of Wayland, xkbcommon and X11 (on Debian/Ubuntu: `libwayland-dev libxkbcommon-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev pkg-config`). Memory: about 3–4 GiB for a series with 26 MP per image, 5–6 GiB at 45 MP.

```sh
cargo run --release -p studio-app -- /path/to/focus-series
```

Installing with a menu entry: [Usage → Install](docs/usage.md#install).

## More

- [Usage and keyboard shortcuts](docs/usage.md)
- [Measurements](docs/measurements.md)
- [Architecture](docs/architecture.md)
- [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Changes](CHANGELOG.md) · [Credits and licences](CREDITS.md)

## Customisation

Built for my own needs. Requests are welcome as an [issue](https://github.com/andremadstop/fokusstapel-studio/issues/new/choose); customisation or further development for your own use case is possible on request: kontakt@souverain-systems.de.

## Credits

fokusstapel-studio stands on the work of others. Thank you:

- **Libraries:** [egui/eframe](https://github.com/emilk/egui) for the interface, [rawler](https://github.com/dnglab/dnglab) for reading RAW files, [image](https://github.com/image-rs/image) and [tiff](https://github.com/image-rs/image-tiff) for image files, [rayon](https://github.com/rayon-rs/rayon) for parallel work, and the [Atkinson Hyperlegible Next](https://www.brailleinstitute.org/freefont/) font by the Braille Institute. The full list with licences is in [CREDITS.md](CREDITS.md).
- **Methods from research:** Laplacian pyramid (Burt & Adelson, 1983), pyramid fusion (Burt & Kolczynski, 1993), fusion weights after exposure fusion (Mertens, Kautz & Van Reeth, 2007), guided filter (He, Sun & Tang, 2010), ECC alignment (Evangelidis & Psarakis, 2008), the Q<sup>AB/F</sup> fusion metric (Xydeas & Petrović, 2000) and Lanczos resampling.
- **Other free focus stackers** worth a look: [stackrr](https://github.com/bj4rnee/stackrr), [focus-stack](https://github.com/PetteriAimonen/focus-stack), [ShineStacker](https://github.com/lucalista/shinestacker) and [ChimpStackr](https://github.com/noah-peeters/ChimpStackr).
- **Tools:** written with the help of Claude Code and OpenAI Codex.

## Licence

[EUPL-1.2](LICENSE), rights holder Andre Stiebitz. The RAW decoder rawler is licensed under LGPL-2.1 and is linked unmodified as a library; details in [CREDITS.md](CREDITS.md).
