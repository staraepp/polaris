# cosmic-text 0.15.0, patched for Polaris

Copied from crates.io (`cosmic-text` 0.15.0, MIT OR Apache-2.0, by the Pop!_OS / System76 team; the
license files are kept here) and used through `[patch.crates-io]` in `rust/Cargo.toml`.

The only change: `set_smoothing` in `src/lib.rs` and one `.embolden(...)` line in `src/swash.rs`. With
smoothing on, glyph outlines are thickened by 0.018 px per px of font size when rasterized, as
macOS font smoothing does. iced otherwise draws text thinner and greyer-edged than Chrome, which
reads as blurry on 1x displays. The strength was measured by comparing the ink in the same text
rendered by Chrome and by Polaris.

Tests and benches of the original crate are left out. To update: copy the new release's `src`,
`Cargo.toml` and license files, drop the `[[test]]`/`[[bench]]` sections and re-apply the two edits.
