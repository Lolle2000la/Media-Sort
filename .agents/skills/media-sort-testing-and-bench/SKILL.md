---
name: media-sort-testing-and-bench
description: Integration and GUI test layout, fixtures, test commands, and divan benchmarks crate (image, preview, video, and perf candidates).
---

# Media Sort Testing & Benchmarks

> Moved verbatim from root `AGENTS.md`. See root `AGENTS.md` for the full index of companion skills.

## Tests

Tests live in `crates/*/tests/` as integration test files (not `#[cfg(test)]` modules). Run a single crate's tests:

```bash
cargo test -p media-sort-backend
cargo test -p media-sort-core
```

Run a single test file:

```bash
cargo test -p media-sort-backend --test filesystem_tests
```

Test fixtures are in `crates/media-sort-backend/tests/fixtures/`.

## Test coverage

Integration tests live in:
- `crates/media-sort-core/tests/core_tests.rs`
- `crates/media-sort-backend/tests/` — `filesystem_tests.rs`, `metadata_tests.rs`, `audio_tests.rs`
- `crates/media-sort-backend/tests/fixtures/` — test media files

The GUI crate has `#[cfg(test)]` unit tests in `app.rs`, `state.rs`, `thumbnails.rs`, and `update/tests.rs` (with `update/tests/{file_operations,filesystem_watcher,keyboard_and_modals,navigation_and_selection,search_and_filter,settings_and_ui}.rs` submodules) but **no integration test files** under `crates/media-sort-gui/tests/`. GUI tests use instantiated `AppState` with `SettingsStore::default()`.

To run the existing tests:
```bash
cargo test -p media-sort-core
cargo test -p media-sort-backend
cargo test -p media-sort-gui          # runs #[cfg(test)] modules only
```

## Benchmarks crate

`crates/benchmarks` (divan) measures the thumbnail/preview pipelines against fixtures in `resources/MockState/`. It replicates the production code paths as `baseline_*` variants (they copy the logic, they do not call the GUI) and compares them against optimized variants in `src/variants.rs`. Video variants use `mpv-utils` directly (no iced/wgpu in the build) and skip gracefully when libmpv is unavailable:

- `benches/image_thumbnails.rs` — 128px grid thumbnails. Baseline: `load_image` + `img.thumbnail()`. Variants: fast_image_resize, single-read EXIF, zune-jpeg, turbojpeg scaled decode (1/8 / 1/4 DCT scaling + fast_image_resize). Turbojpeg is ~2× faster.
- `benches/preview.rs` — full-image preview decode. Baseline: full-res RGBA. Variants: downscale to a 1920×1440 box (fast_image_resize, zune, turbojpeg scaled).
- `benches/video_thumbnails.rs` — mpv poll-loop baseline vs. polling tweaks vs. `ffmpeg` subprocess extraction (ffmpeg is ~2.4× faster than the mpv loop — now the production default with mpv fallback).
- `benches/format_thumbnails.rs` / `benches/format_previews.rs` — per-format coverage for every `image` crate `default-formats` format (png, jpeg, gif, bmp, ico, tiff, webp, qoi, tga, hdr, exr, pnm, farbfeld; avif). Fixtures are generated at runtime into `target/media-sort-fixtures` by `src/fixture_gen.rs` (never committed) — a persistent cache validated by a `VERSION` marker (bump `FIXTURE_VERSION` when generation parameters change). Generation runs in parallel (rayon) with per-process temp + rename promotion so concurrent nextest test processes cannot corrupt a shared fixture; JPEG uses the turbojpeg encoder. CI restores the dir via an actions/cache step keyed on `fixture_gen.rs` + the source image. Known decoder gaps: the image crate's AVIF *decode* requires the `avif-native` feature (dav1d; `avif` alone is encode-only — enabled workspace-wide), and its DDS decoder is DXT-only (uncompressed DDS undecodable).
- `benches/perf_candidates.rs` — incremental perf candidates (A ffmpeg cache, B `resize_rgba` thread_local Resizer reuse, C `decode_image_dimensions` header-only, D `detect_media_type` HashMap, E `filtered_entries` pre-lowercased cache, F `settings.save` dirty-flag coalescing, G bounded ffmpeg concurrency burst, H `is_animated_gif` cached field). Each "baseline" variant records the *prior* production cost so the bench keeps demonstrating the win after the production change lands; the corresponding `_optimized` variant reflects the post-change cost. New optimization candidates should be added under a fresh group letter here, not folded into the format-specific bench files. Correctness tests for each group run via `cargo test -p benchmarks`.
