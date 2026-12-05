# Auf wessen Schultern

| Projekt | Lizenz | Wie es steckt |
|---|---|---|
| [egui / eframe](https://github.com/emilk/egui) | MIT / Apache-2.0 | Oberfläche |
| [rawler](https://github.com/dnglab/dnglab) | LGPL-2.1 | RAW-Dekoder |
| [image](https://github.com/image-rs/image), [tiff](https://github.com/image-rs/image-tiff) | MIT / Apache-2.0 | Bilddateien lesen und schreiben |
| [rayon](https://github.com/rayon-rs/rayon) | MIT / Apache-2.0 | Parallelisierung |
| [serde](https://serde.rs), serde_json, sha2 | MIT / Apache-2.0 | Sitzungsdateien, Prüfsummen |
| [chrono](https://github.com/chronotope/chrono) | MIT / Apache-2.0 | Ortszeit in Meldungen |
| egui-Standardschriften (epaint_default_fonts) | OFL-1.1 / Ubuntu-font-1.0 | Ersatzschriften von egui, über eframe mitgebaut |
| [Atkinson Hyperlegible Next](https://www.brailleinstitute.org/freefont/) | OFL-1.1 | Schrift der Oberfläche |

Die vollständige Liste aller Crates steht unten. `cargo deny check` (Regeln in `deny.toml`) prüft Lizenzen und Quellen: erlaubt sind permissive Lizenzen, LGPL-2.1 nur für rawler, freie Schriftlizenzen nur für die egui-Standardschriften, Quellen nur crates.io.

rawler wird unverändert als Cargo-Bibliothek gebaut und statisch gelinkt. Wer rawler austauschen will, ändert die Version in `crates/fokus-stapler/Cargo.toml` und baut neu; der Quelltext des ganzen Programms liegt in diesem Repo.

<!-- Ab hier erzeugt von werkzeuge/credits.py, nicht von Hand ändern. -->

## Alle Crates

Stand von `Cargo.lock`, Zielplattform `x86_64-unknown-linux-gnu`: 323 fremde Crates, davon 276 im Programm und 47 nur zum Bauen (build.rs, Makros) oder in Tests. Neu erzeugen mit `python3 werkzeuge/credits.py`.

### Im Programm

| Lizenz | Anzahl | Crates |
|---|---|---|
| Apache-2.0 OR MIT | 188 | accesskit 0.25.1, accesskit_atspi_common 0.21.0, accesskit_consumer 0.39.1, accesskit_unix 0.24.0, addr2line 0.27.1, ahash 0.8.12, allocator-api2 0.2.21, arboard 3.7.0, arrayvec 0.7.8, as-raw-xcb-connection 1.0.1, ash 0.38.0+1.3.281, async-broadcast 0.7.2, async-channel 2.5.0, async-executor 1.14.0, async-io 2.6.0, async-lock 3.4.2, async-process 2.5.0, async-signal 0.2.14, async-task 4.7.1, atomic-waker 1.1.2, atspi 0.29.0, atspi-common 0.13.0, atspi-proxies 0.13.0, backtrace 0.3.77, bit-set 0.10.0, bit-vec 0.9.1, bitflags 2.13.2, bitstream-io 4.10.0, block-buffer 0.10.4, blocking 1.7.0, cfg-if 1.0.5, chrono 0.4.45, color 0.3.3, concurrent-queue 2.5.0, cpufeatures 0.2.17, crc32fast 1.5.3, crossbeam-deque 0.8.8, crossbeam-epoch 0.9.21, crossbeam-utils 0.8.23, crypto-common 0.1.7, dary_heap 0.3.9, digest 0.10.7, downcast-rs 1.2.1, ecolor 0.37.0, eframe 0.37.0, egui 0.37.0, egui-wgpu 0.37.0, egui-winit 0.37.0, egui_glow 0.37.0, either 1.19.0, emath 0.37.0, enumflags2 0.7.12, epaint 0.37.0, equivalent 1.0.3, errno 0.3.14, euclid 0.22.14, event-listener 5.4.2, event-listener-strategy 0.5.4, fastrand 2.5.0, fdeflate 0.3.7, fearless_simd 0.4.1, fixedbitset 0.5.7, flate2 1.1.10, font-types 0.12.7, futures-core 0.3.34, futures-io 0.3.34, futures-lite 2.6.1, futures-task 0.3.34, futures-util 0.3.34, getrandom 0.3.4, getrandom 0.4.3, gimli 0.34.0, glifo 0.3.0, gpu-allocator 0.28.0, guillotiere 0.7.0, half 2.7.1, hashbrown 0.15.5, hashbrown 0.16.1, hashbrown 0.17.1, hex 0.4.3, iana-time-zone 0.1.65, image 0.25.10, indexmap 2.14.2, itertools 0.14.0, itertools 0.15.0, itoa 1.0.18, jxl-bitstream 1.1.0, jxl-coding 1.0.1, jxl-color 0.11.0, jxl-frame 0.13.3, jxl-grid 0.6.2, jxl-image 0.13.0, jxl-jbr 0.2.1, jxl-modular 0.11.3, jxl-oxide 0.12.6, jxl-oxide-common 1.0.0, jxl-render 0.12.4, jxl-threadpool 1.0.0, jxl-vardct 0.11.1, khronos-egl 6.0.0, kurbo 0.13.1, lazy_static 1.5.1, libc 0.2.191, linebender_resource_handle 0.1.1, lock_api 0.4.14, log 0.4.34, md5 0.8.1, memmap2 0.9.12, multiversion 0.8.1, naga 30.0.1, naga-types 30.0.1, no_std_io2 0.9.4, nohash-hasher 0.2.0, num 0.4.3, num-bigint 0.4.8, num-complex 0.4.6, num-integer 0.1.47, num-iter 0.1.46, num-rational 0.4.2, num-traits 0.2.19, object 0.40.0, once_cell 1.21.4, ordered-stream 0.2.0, parking 2.2.1, parking_lot 0.12.5, parking_lot_core 0.9.12, peniko 0.6.1, percent-encoding 2.3.2, petgraph 0.8.3, pin-project-lite 0.2.17, piper 0.2.5, png 0.18.1, polling 3.11.0, pollster 1.0.1, polycool 0.4.0, presser 0.3.1, proc-macro2 1.0.107, profiling 1.0.18, quick-error 2.0.1, quote 1.0.47, rayon 1.12.0, rayon-core 1.13.0, read-fonts 0.41.0, renderdoc-sys 1.1.0, rle-decode-fast 1.0.3, rustc-demangle 0.1.28, rustc-hash 1.1.0, rustc-hash 2.1.3, scoped-tls 1.0.1, scopeguard 1.2.0, serde 1.0.229, serde_core 1.0.229, serde_json 1.0.154, serde_spanned 0.6.9, sha2 0.10.9, signal-hook-registry 1.4.8, siphasher 1.0.4, skrifa 0.44.0, smallvec 1.16.4, smol_str 0.2.2, static_assertions 1.1.0, syn 3.0.9, target-features 0.1.6, thiserror 1.0.69, thiserror 2.0.21, toml 0.8.23, toml_datetime 0.6.11, toml_edit 0.22.27, toml_write 0.1.2, type-map 0.5.1, typenum 1.20.1, unicode-properties 0.1.4, unicode-segmentation 1.13.3, unicode-width 0.2.2, uuid 1.29.0, vello_common 0.2.0, vello_cpu 0.2.0, web-time 1.1.0, weezl 0.1.12, wgpu 30.0.1, wgpu-core 30.0.1, wgpu-core-deps-windows-linux-android 30.0.1, wgpu-hal 30.0.1, wgpu-naga-bridge 30.0.1, wgpu-types 30.0.1, wl-clipboard-rs 0.9.4, x11rb 0.13.2, x11rb-protocol 0.13.2 |
| MIT | 44 | calloop 0.13.0, calloop-wayland-source 0.3.0, dlib 0.5.3, endi 1.1.1, fax 0.2.7, generic-array 0.14.7, glutin-winit 0.5.0, harfrust 0.12.0, libflate 2.3.2, libflate_lz77 2.3.0, libm 0.2.16, nom 8.0.0, ordered-float 5.5.1, os_pipe 1.2.3, phf 0.14.0, phf_shared 0.14.0, simd-adler32 0.3.10, slab 0.4.12, smithay-client-toolkit 0.19.2, tiff 0.11.3, tracing 0.1.44, tracing-core 0.1.36, tree_magic_mini 3.2.2, wayland-backend 0.3.17, wayland-client 0.31.15, wayland-csd-frame 0.3.0, wayland-cursor 0.31.14, wayland-protocols 0.32.13, wayland-protocols-plasma 0.3.12, wayland-protocols-wlr 0.3.12, wayland-sys 0.31.11, winnow 0.7.15, winnow 1.0.4, x11-dl 2.21.0, xcursor 0.3.11, xkbcommon-dl 0.4.2, zbus 5.19.0, zbus-lockstep 0.5.2, zbus_names 4.3.5, zbus_xml 5.2.1, zcheapstr 1.1.0, zmij 1.0.23, zvariant 5.15.1, zvariant_utils 4.2.0 |
| Apache-2.0 | 9 | accesskit_winit 0.34.1, codespan-reporting 0.13.1, gethostname 1.1.0, glutin 0.32.3, glutin_egl_sys 0.7.1, glutin_glx_sys 0.6.1, spirv 0.4.0+sdk-1.4.341.0, unicode-general-category 1.1.0, winit 0.30.13 |
| Apache-2.0 OR MIT OR Zlib | 9 | bytemuck 1.25.2, cursor-icon 1.2.0, glow 0.17.0, miniz_oxide 0.8.9, miniz_oxide 0.9.1, raw-window-handle 0.6.2, xkeysym 0.2.1, zune-core 0.5.3, zune-jpeg 0.5.15 |
| Apache-2.0 OR Apache-2.0 WITH LLVM-exception OR MIT | 4 | linux-raw-sys 0.12.1, linux-raw-sys 0.4.15, rustix 0.38.44, rustix 1.1.5 |
| MIT OR Unlicense | 4 | byteorder 1.5.0, byteorder-lite 0.1.0, memchr 2.8.3, termcolor 1.4.1 |
| Zlib | 4 | adler32 1.2.0, foldhash 0.1.5, foldhash 0.2.0, zlib-rs 0.6.8 |
| Apache-2.0 OR BSD-3-Clause | 2 | moxcms 0.8.1, pxfm 0.1.30 |
| BSD-3-Clause | 2 | alloc-no-stdlib 2.0.4, alloc-stdlib 0.2.4 |
| (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | 1 | epaint_default_fonts 0.37.0 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 1 | unicode-ident 1.0.27 |
| 0BSD OR Apache-2.0 OR MIT | 1 | adler2 2.0.1 |
| Apache-2.0 AND MIT | 1 | dpi 0.1.2 |
| Apache-2.0 OR BSD-2-Clause OR MIT | 1 | zerocopy 0.8.63 |
| Apache-2.0 OR BSD-3-Clause OR MIT | 1 | num_enum 0.7.6 |
| Apache-2.0 OR GPL-2.0-only | 1 | self_cell 1.3.0 |
| BSD-3-Clause OR MIT | 1 | brotli-decompressor 5.0.3 |
| ISC | 1 | libloading 0.8.9 |
| LGPL-2.1 | 1 | rawler 0.8.0 |

### Nur zum Bauen (build.rs, Makros) oder in Tests

| Lizenz | Anzahl | Crates |
|---|---|---|
| Apache-2.0 OR MIT | 32 | async-recursion 1.2.0, async-trait 0.1.92, autocfg 1.5.1, cc 1.10.0, document-features 0.2.12, egui_kittest 0.37.0, enumflags2_derive 0.7.12, enumn 0.1.14, find-msvc-tools 0.1.15, futures-macro 0.3.34, glob 0.3.4, jobserver 0.1.35, kittest 0.5.0, litrs 1.0.1, multiversion-macros 0.8.1, pkg-config 0.3.34, proc-macro-crate 3.5.0, rustc_version 0.4.1, rustversion 1.0.23, semver 1.0.28, serde_derive 1.0.229, serde_repr 0.1.21, serde_spanned 1.1.2, shlex 2.0.1, syn 2.0.119, thiserror-impl 1.0.69, thiserror-impl 2.0.21, toml 1.1.8+spec-1.1.0, toml_datetime 1.1.2+spec-1.1.0, toml_edit 0.25.17+spec-1.1.0, toml_parser 1.1.5+spec-1.1.0, version_check 0.9.5 |
| MIT | 10 | cfg_aliases 0.2.2, phf_generator 0.14.0, phf_macros 0.14.0, quick-xml 0.41.0, tracing-attributes 0.1.31, wayland-scanner 0.31.11, xml-rs 0.8.29, zbus-lockstep-macros 0.5.2, zbus_macros 5.19.0, zvariant_derive 5.15.1 |
| Apache-2.0 | 2 | gl_generator 0.14.0, khronos_api 3.1.0 |
| Apache-2.0 OR BSD-2-Clause OR MIT | 1 | zerocopy-derive 0.8.63 |
| Apache-2.0 OR BSD-3-Clause OR MIT | 1 | num_enum_derive 0.7.6 |
| Apache-2.0 OR MIT OR Zlib | 1 | bytemuck_derive 1.12.1 |
