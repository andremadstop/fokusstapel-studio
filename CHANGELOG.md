# Changelog

All notable changes to this project. Format based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

### Changed

- The application ID is now `io.github.andremadstop.FokusstapelStudio` (reverse-DNS, as AppStream requires). Desktop file, icon, metainfo and the Wayland app ID use the new name, and the metainfo names the developer. If you installed the files from `paket/` before, delete the old `fokusstapel-studio.*` files and install the new ones.

## 0.1.0 – 2026-12-06

First public release.

### Added

- Reading RAW files via rawler (`cr3`, `cr2`, `nef`, `arw`, `orf`, `rw2`, `raf`, `dng`, `pef`) as well as TIFF, JPEG and PNG; processing in linear RGB.
- Alignment with a similarity transform (shift, rotation, scale), so it also handles the change in magnification while focusing; can be switched off.
- Three methods with radius and smoothing, each with its own default: weighted (16/10), depth map (8/4, saves the depth map as a 16-bit TIFF) and pyramid (8/4, default).
- Matching of vignetting and exposure between the shots in the background; exposure correction in stops.
- Processing at full resolution in tiles, with a memory budget derived from free RAM, adjustable with `FOKUSSTAPEL_SPEICHER_MB`.
- Window with source image list, sharpness bar per shot, image view (fit, 100 %, 200 % loupe), output list with all results and a before/after divider.
- Non-destructive retouch brush from aligned shots or other results, with size, hardness, undo and redo.
- Saving as 16-bit TIFF, 16-bit PNG or JPEG with the EXIF data of the first shot.
- Batch processing in the window and from the command line (`fokusstapel-studio stapeln` / `stack`), with splitting of a folder by time gap or number of images.
- User interface and command line in German and English.
- Desktop file, icon and AppStream metadata in `paket/`.
- Test bench for your own measurements (`crates/fokus-stapler/examples/studio_pruefstand.rs`).
- Bit-identical, repeatable results (independent of tiling and thread count); `stapel.json` next to each result records version, method, parameters and the SHA-256 of the source images.
- Run time, measured on 18 CR3 files with 26 MP on 8 cores / 16 threads: weighted 39 s, depth map 33 s, pyramid 52 s; preview and export afterwards 1.2 s. The figures in [docs/measurements.md](docs/measurements.md) are older runs, made before the speed-ups and while the machine was busy.
