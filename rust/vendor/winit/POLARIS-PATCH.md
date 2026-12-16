# winit 0.30.13, patched for Polaris

Copied from crates.io (`winit` 0.30.13, Apache-2.0; the license file is kept here) and used
through `[patch.crates-io]` in `rust/Cargo.toml`, next to the `cosmic-text` patch.

Upstream winit 0.30 never emits dropped-file events on Wayland (its Wayland backend binds no
`wl_data_device`), which forced Polaris's window through XWayland just to receive files dragged
onto it. The change adds the receiving side of Wayland drag and drop:

- `src/platform_impl/linux/wayland/seat/dnd.rs` (new): binds the seat's `wl_data_device` through
  smithay-client-toolkit's `DataDeviceManagerState`, accepts `text/uri-list` offers with the Copy
  action only, reads the list off a calloop source (capped at 16 MiB), and reports
  `HoveredFile`/`DroppedFile`/`HoveredFileCancelled` like the X11 backend. Drag position is
  reported as `CursorMoved` because `wl_pointer` gets no events during a drag.
- `state.rs` and `seat/mod.rs`: the manager state, per-seat data devices, and
  `sctk::delegate_data_device!(WinitState)`.

No public API changes. The approach follows the `wl_data_device` patch for winit 0.30 described
in storytold/photocraft#386 (Apache-2.0) and emilk/egui#8805; the code here is written against
0.30.13 and smithay-client-toolkit 0.19.2.

Examples, tests and benches of the original crate are left out (their `[[example]]`/`[[test]]`
sections are stripped from `Cargo.toml`). To update: copy the new release's `src`, `Cargo.toml`,
`build.rs` and license file, strip the target sections again, and re-apply the three edits above.
