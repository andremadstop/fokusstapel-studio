# Usage

How to work in the window and on the command line.

## Install

Requirements: Rust 1.95 or later (`rustup`), a Vulkan driver (Mesa is enough) and the development packages listed in the [README](../README.md#build-and-install).

```sh
cargo install --locked --path crates/studio-app
install -Dm644 paket/io.github.andremadstop.FokusstapelStudio.desktop ~/.local/share/applications/io.github.andremadstop.FokusstapelStudio.desktop
install -Dm644 paket/io.github.andremadstop.FokusstapelStudio.svg ~/.local/share/icons/hicolor/scalable/apps/io.github.andremadstop.FokusstapelStudio.svg
install -Dm644 paket/io.github.andremadstop.FokusstapelStudio.metainfo.xml ~/.local/share/metainfo/io.github.andremadstop.FokusstapelStudio.metainfo.xml
update-desktop-database ~/.local/share/applications 2>/dev/null || true
```

`cargo install` puts the program into `~/.cargo/bin/`. That directory must be in the `PATH` of the desktop session, otherwise the menu entry cannot find the program. To uninstall: `cargo uninstall studio-app` and delete the three files.

## Open

![Window with a focus series and two results](bilder/fenster-en.jpg)

Choose a folder (**Ctrl+O**) or drag folders or files into the window. The source images appear on the left with a thumbnail, followed by the sharpness bars. The window title names the open series. At startup: `fokusstapel-studio FOLDER`. The menu entry opens the window without a folder; the program does not accept single image files at startup, which is why it does not register as an image viewer in the file manager.

## Check

Clicking a source image shows it large; **Page Up/Page Down** switches between images. The checkbox excludes an image from rendering.

The sharpness bar is relative: the sharpest image of the series fills it completely, the others in proportion. This shows where sharpness moves through the series. The tooltip gives the measured share of sharp area.

## Settings and rendering

On the right: method (Weighted, Depth map, Pyramid), radius, smoothing, align. The default is Pyramid with radius 8 and smoothing 4. When you change the method, radius and smoothing jump to that method's defaults (Weighted 16/10, Depth map 8/4, Pyramid 8/4) until you move one of the two sliders yourself; after that your own values stay. Exposure and output format are under "More"; the row shows their current state (for example "More · TIFF" or "More · JPEG 92 · +0.5 EV").

| Method | Principle | Radius | Smoothing |
|---|---|---|---|
| Weighted | blend of all images by local contrast | window of the contrast measurement | softness of the weights |
| Depth map | the sharpest image for each pixel | window of the sharpness measurement | smoothing of the depth map |
| Pyramid | Laplacian pyramid, detail bands from the sharpest image in each case | neighbourhood in the fine band | blend width between the images in the fine band |

**Ctrl+R** renders the active images. The progress display shows the current stage; you can cancel at any time. Disabled buttons explain in a tooltip what is missing.

## Compare

Each result becomes a card in the output list at the bottom (thumbnail, method, radius, smoothing, duration such as "52 s" or "1:24 min") and stays there. **Space** or the "Before/After" button toggles the divider: on the left the active result, on the right the selected source image, both labelled on the image. **1** shows 100 %, **0** fits the image; the button above the image toggles between the two.

![Before/after divider](bilder/vergleich-en.jpg)

## Retouch

**B**, the "Brush" button above the image or Edit → Brush turns on the brush for the active result. The source is the source image selected on the left (aligned to the result) or, via right-click in the output list, another result. Size in screen points (default 40 pt, independent of zoom; the tooltip gives the size in image pixels) with the slider or **[** / **]**, hardness with the slider (100 % = hard edge). **Ctrl+Z** undoes a stroke, **Ctrl+Shift+Z** redoes it. The retouch is saved in the background shortly after the last stroke; the rendered image stays unchanged. "Discard retouch …" (Edit menu) deletes all strokes of the result.

![Retouching with the brush](bilder/retusche-en.jpg)

## Save

**Ctrl+S** saves the active result as 16-bit TIFF, 16-bit PNG or JPEG with a quality setting. EXIF comes from the first source image. Default name: `<foldername>_<method>-<radius>-<smoothing>.<ext>`, for example `reihe_pyramide-8-4.tiff` (the method word does not depend on the UI language), with the suffix `_r` for retouched results. What is saved is the retouched image including the latest strokes: if strokes are not yet saved, the background writes them first (message "Saving retouch …", the save buttons are disabled meanwhile), then it continues by itself. The user interface stays responsive.

## Batch processing

Stack → Batch processing … opens the queue in the middle. Add folders by choosing them or by dragging them into the window; a folder can be split into series by time gap or a fixed number of images. All series run one after another with the same settings (taken from the open session when the queue is opened). The target is each series' working folder or a folder you specify. The list shows name, number of images and status for each series; the tooltip on the number of images shows where the series is located. While the batch is running, rendering in the window is disabled, and vice versa.

![Batch processing](bilder/stapel-en.jpg)

Without the window:

```sh
fokusstapel-studio stack FOLDER… --method pyramid --radius 8 --smoothing 4 --output tiff --target FOLDER
```

Without `--radius` and `--smoothing` the method's defaults apply (so `--method weighted` uses 16/10).

Memory: the engine plans with 60 % of the currently free memory (1–32 GiB). If that is not enough, the message says how much is needed and what to do; the budget can be set with `FOKUSSTAPEL_SPEICHER_MB=VALUE` (whole MiB) before the call, the same for window and command line.

More options (`--quality`, `--exposure`, `--no-align`, `--split`), the German names and the exit codes: [README](../README.md#command-line) and `fokusstapel-studio --help`.

## Keyboard shortcuts

| Key | Action |
|---|---|
| Ctrl+O | Open folder |
| Ctrl+R | Render |
| Ctrl+S | Save |
| Ctrl+Q | Quit |
| Space | Before/after |
| 1 | 100 % |
| 0 | Fit |
| Page Up / Page Down | Previous / next source image |
| F1 | Help |
| Esc | Close the open question, help, view or batch panel; when nothing is open, cancel rendering |
| B | Brush on/off |
| [ / ] | Brush smaller / larger |
| Ctrl+Z / Ctrl+Shift+Z | Undo / redo retouch |

## Timing log

With `FOKUSSTAPEL_PROTOKOLL=1 fokusstapel-studio FOLDER` the program writes one line with a timestamp to stderr for each background job (thumbnail, sharpness, large image, export), each uploaded image tile, each brush step and each UI frame over 34 ms. The lines contain only file names. Intended for performance measurements on your own series.

## Where things are stored

- Session: `<source-folder>/.fokusstapel-studio/sitzung.json`; if the source folder is read-only, under `$XDG_DATA_HOME/fokusstapel-studio/sitzungen/`.
- Results: `<working-folder>/ergebnisse/<nnn>/` with `stapel.tiff`, `stapel.json`, `vorschau.png`; with the depth map method also `tiefe16.tiff` (depth map, 16 bit); after a retouch also `retusche/`.
- Command line (`stack`): without `--target` the image is placed directly in the working folder as `<folder>_<method>-<radius>-<smoothing>.<extension>`. `stack` creates the working folder (and with it `ergebnisse/`) in the source folder even when `--target` is given.
- A selection of single files (or a split series from batch processing) has its own working folder `<working-folder>/auswahl-<hash>/`.
- Source images are never modified, moved or deleted.
