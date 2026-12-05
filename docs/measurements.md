# Measurements

[Deutsch](messungen.md) · **English**

Metrics of the three methods on real focus series, each with its default setting (weighted 16/10, depth map 8/4, pyramid 8/4). The series themselves are not in the repository; how to repeat the same measurements on your own series is described [below](#measuring-yourself).

## Series

| Series | Shots | Subject | Notes |
|---|---|---|---|
| 1 | 18 RAW, 26 MP | plant against a dark background, night shot, f/8 | dark, noisy background |
| 2 | 18 RAW, 26 MP | as series 1, different view | exposure of the shots varies by up to ±10 % |
| 3 | 31 RAW, 26 MP | macro | strong focus breathing (scale changes by about 30 %), last shot cannot be aligned |

Result frame after alignment: 6256 × 4172 px.

## Image metrics

| Series, method | Relative sharpness | Halo index | Background vs. source mean | Highlights ≥ 98 % |
|---|---|---|---|---|
| **Series 1** | | | | |
| Weighted 16/10 | 0.920 | 0.021 | −0.9 … +1.1 % | 0.0069 % |
| Depth map 8/4 | 0.982 | 0.022 | −0.3 … +0.8 % | 0.0069 % |
| Pyramid 8/4 | 0.814 | 0.045 | −3.6 % ¹ | 0.0070 % |
| **Series 2** | | | | |
| Weighted 16/10 | 0.936 | 0.062 | −0.3 … +0.8 % | 0.0139 % |
| Depth map 8/4 | 0.987 | 0.068 | +0.0 … +1.1 % | 0.0135 % |
| Pyramid 8/4 | 0.914 | 0.123 | −2.5 % ¹ | 0.0135 % |
| **Series 3** | | | | |
| Weighted 16/10 | 0.939 | 0.036 | +1.5 … +2.2 % | 3.83 % |
| Depth map 8/4 | 0.993 | 0.038 | −2.7 … +0.2 % | 3.93 % |
| Pyramid 8/4 | 0.975 | 0.067 | −2.7 % ¹ | 3.91 % |

¹ For the pyramid: median of the darkest 30 % of the image against the same quantity in the source mean.

No result has black specks in the subject (`studio_pruefstand flecken`).

What the columns measure (proxies, not a perceptual measurement):

- **Relative sharpness:** the image is divided into 8 × 8 regions; for each region the Laplacian variance of the luminance is computed (after smoothing with σ = 1 px) and corrected for brightness differences. The value is the median over the subject regions of "value ÷ best value of the region". 1.0 means the sharpest image of the measurement everywhere. Values are comparable only within one series; weighted and pyramid come from one joint measurement, depth map from a second one on the same series.
- **Halo index:** at the strongest 0.5 % of edges, a profile is taken across the edge: mean brightening of the dark side 4–40 px from the edge above its background 52–64 px away, divided by the edge contrast. Median over the edges that can be evaluated in all compared images (12,700–14,600 edges per series). Lower is better.
- **Background vs. source mean:** mean brightness in five 150 × 150 px patches of smooth background (four corners, top centre) against the mean of the aligned shots; smallest and largest value. Target: at most 3 % below.
- **Highlights ≥ 98 %:** share of pixels with at least one channel at 98 % or more of the 16-bit range.

## Run time and memory

**26 MP**, 18 and 31 shots, frame 6256 × 4172 px, whole pipeline from RAW (reading, alignment, merging, writing). Measured while the machine was busy with other work, so the times are only rough. Memory = peak of the process (`VmHWM`).

| Method | Series 1 (18 shots) | Series 3 (31 shots) |
|---|---|---|
| Weighted 16/10 | 63 s · 3.2 GiB | 212 s · 3.3 GiB ² |
| Depth map 8/4 | 48 s · 3.3 GiB | 114 s · 3.2 GiB |
| Pyramid 8/4 | 109 s · 3.7 GiB | 162 s · 3.9 GiB |

² ran in parallel with a second measurement; weighted with 8/8 and 22/14 took 96–99 s without that load.

**45 MP**: shots upscaled to 8256 × 5504 px (16-bit TIFF, 272 MB each), run through the command line `fokusstapel-studio stack`, output 8250 × 5498 px.

| Run | Memory budget | Run time | Memory |
|---|---|---|---|
| Weighted 16/10, 12 shots | from free memory | 282 s | 5.4 GiB |
| Depth map 8/4, 12 shots | from free memory | 140 s | 5.5 GiB |
| Pyramid 8/4, 12 shots | from free memory | 303 s | 5.3 GiB |
| Pyramid 8/4, 40 shots | 14,745 MiB (32 GB machine) | 1049 s ³ | 5.7 GiB |
| Pyramid 8/4, 40 shots | 7,200 MiB | 569 s | 4.5 GiB |

³ in parallel with a full test run. Working files on disk with 40 shots: up to 48.5 GB, removed afterwards.

The memory budget is 60 % of free memory (1–32 GiB). If it is not enough, the message states how much is needed; it can be set with `FOKUSSTAPEL_SPEICHER_MB=VALUE` (whole MiB). The pyramid always works in tiles of at most 256 px edge length; tile size and thread count do not change the result (test `kacheln_und_threads_sind_bitgleich` in `crates/fokus-stapler/tests/fusion_pyramide.rs`).

## Measuring yourself

The test bench is an example program of the engine. It only reads the source images but writes results and measurement data to the data folder.

```sh
cargo build --release -p fokus-stapler --example studio_pruefstand
target/release/examples/studio_pruefstand lauf SOURCE_FOLDER DATA_FOLDER [--alt NAME=TIFF]
```

`lauf` runs every method with 8/4 and 16/10, each run as its own process with wall-clock time and peak memory, and then measures all results. `--alt` adds further, previously computed stacks to the measurement. Result: `DATA_FOLDER/messung/messung.json` with all metrics, plus 100 % crops. Finished runs (with a protocol `<run>.json`) are skipped on the next call; remove the result folder of an interrupted run first.

Individual subcommands:

```sh
studio_pruefstand stapeln SOURCE TARGET gewichtet|tiefenkarte|pyramide RADIUS SMOOTHING
studio_pruefstand messen TARGET REFERENCE.tiff NAME=TIFF…
studio_pruefstand flecken [--liste] TIFF…
```

The background of weighted and depth map can be checked on your own series with a test; it fails if a patch of smooth background is more than 3 % below the source mean:

```sh
FOKUS_GRUND_ECHT=SERIES[:SERIES…] cargo test --release -p fokus-stapler --test grund_echt -- --ignored --nocapture
```

Always work on copies of the series: the app creates its working folder `.fokusstapel-studio/` inside the source folder.
