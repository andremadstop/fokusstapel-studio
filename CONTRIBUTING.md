# Contributing

Bug reports, ideas and pull requests are welcome. For larger changes, please open an issue first so we can agree on the approach.

## Build

Requirements: Linux, Rust 1.95 or later, a Vulkan driver (Mesa is enough) and the development packages listed in the [README](README.md#build-and-install).

```sh
cargo run --release -p studio-app -- /path/to/focus-series
```

## Checks before every commit

These are the checks CI runs:

```sh
export TMPDIR=$PWD/target/tmp; mkdir -p "$TMPDIR"
cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked -- --test-threads=2 && python3 werkzeuge/credits.py --pruefen
```

- The GUI image tests (egui_kittest with wgpu) need Vulkan. A SIGSEGV in `libvulkan.so.1` is a known driver crash when several Vulkan instances start in parallel: run the tests once more. Any other failure is real.
- Snapshot images live in `crates/fokus-gestaltung/tests/snapshots/` and `crates/studio-app/tests/schnappschuesse/`. After an intended UI change, regenerate them with `UPDATE_SNAPSHOTS=true cargo test …`, look at every changed image, then run the tests again without the variable.
- If `Cargo.lock` changes: run `python3 werkzeuge/credits.py` (updates `CREDITS.md`; CI checks it with `--pruefen`) and, if installed, `cargo deny check`.

## Code style

- No `unsafe`, no `unwrap`/`expect` outside tests, no `#[allow]` without a reason in the code next to it.
- Documentation and commit messages in English. Code comments and identifiers in German like the surrounding code, with real umlauts (ä, ö, ü, ß). UI texts in German and English, both in the same catalogue (`crates/studio-app/src/texte.rs`).
- Colours, spacing and font sizes only from `crates/fokus-gestaltung/src/stil.rs`, explained in [docs/style.md](docs/style.md); tests in `tore.rs` enforce this.
- Test data is synthetic (rendered focus series with known depth). No personal data, host names or serial numbers in code, tests or commits.
- Source images of the user are never modified, moved or deleted.
- New dependencies only with a permissive licence (see `deny.toml`).

## Commits and pull requests

- One topic per commit, a short factual subject line in English.
- Notable changes go into [CHANGELOG.md](CHANGELOG.md) under "Unreleased".

## Licence of contributions

By submitting a contribution you agree that it is licensed under the [EUPL-1.2](LICENSE), like the rest of the project.
