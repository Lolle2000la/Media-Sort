# AGENTS.md

Concise index for Media Sort. Detailed domain guidance lives verbatim in standard Agent Skills under `.agents/skills/<name>/SKILL.md` so sessions only load what they need. Load a skill via your `skill` tool or by reading the file directly.

## Build & verify

```bash
cargo build --workspace
cargo test --workspace
cargo fmt --all --
cargo clippy --workspace --all-targets -- -D warnings

# Benchmarks (divan; baseline vs optimized thumbnail/preview variants)
cargo bench -p benchmarks                          # all benches
cargo bench -p benchmarks --bench image_thumbnails # single bench file

# Documentation Website (Astro / Node.js 24 LTS)
cd website
npm ci
npm run render-demos  # Renders all demo flows to website/public/demos/
npm run build
```

Clang is required (libmpv-sys needs `libclang`). `cmake` + `nasm` (x86/x86_64 only) are required to build the vendored libjpeg-turbo (static, via `turbojpeg-sys`). On MSVC the vendored libjpeg-turbo defaults to the static CRT (`WITH_CRT_DLL=FALSE`, i.e. `/MTd` in debug builds), which collides with rustc's dynamic CRT and emits the benign `LNK4098 defaultlib 'LIBCMTD' conflicts` linker warning; `/NODEFAULTLIB:LIBCMTD`/`LIBCMT` in `.cargo/config.toml` (and mirrored in release.yml's Windows `RUSTFLAGS` and in all three of ci.yml's test-job compiler steps — the retried test-binary build, the test run and the doctests — since the env var REPLACES config rustflags) silences it — no CRT-managed memory crosses the boundary in this workspace's turbojpeg usage, and a future dependency that truly needs the static CRT would then fail at link time instead of warning. AVIF decode uses dav1d (`avif-native` image feature): on Linux/macOS install the system library (`libdav1d-dev` / `brew install dav1d`, found via pkg-config); if not found it falls back to a vendored meson+ninja source build (neither Windows workflow uses it any more: `ci.yml`'s x64 test job, its `dav1d-arm64` smoke job and `release.yml`'s two Windows legs all call one shared composite action, `.github/actions/build-dav1d-windows`, which prebuilds the same static library from a commit-pinned GitHub archive, pinned in `scripts/ci-pins.env` so one bump moves both, and points `system-deps` at it, because `dav1d-sys`'s build script cannot report a failed clone or compile and fetches from code.videolan.org — the action names `cl` explicitly on x64 so meson does not wrap whatever `ccache` is on the runner's PATH, pins dav1d 1.5.5 rather than the 1.5.0/1.5.4 the crate uses because 1.5.5 is the first tag whose msvc `stdatomic.h` survives MSVC 14.52's `error C7780` on `__has_include_next`, and publishes the archive meson installed as `dav1d.lib`, because the classic naming scheme calls an MSVC static library `libdav1d.a` while `cargo:rustc-link-lib=dav1d` makes `link.exe` look for `dav1d.lib` — the actual cause of the `LNK1181` this all started from — and `-Dnamingscheme=platform` does not help for a plain `library()` call). On `aarch64-pc-windows-msvc` the prebuild uses `clang-cl` as the C compiler (not `cl`) — the action names `cl` only when `CC` is unset, so the caller's export survives — because dav1d's meson needs `gas-preprocessor.pl` for MSVC ARM64 assembly under `cl`, which isn't installed — `clang-cl`'s integrated assembler handles dav1d's `.S` files and the `gaspp` path is skipped; `release.yml` exports it for its aarch64 matrix entry and `ci.yml`'s `dav1d-arm64` job does the same on every run, which is what keeps a tag from being the first ARM64 execution. `avif-native` is enabled on every shipped target (`media-sort-backend`/`benchmarks` request it unconditionally): Windows prebuilds it from the pinned archive (`clang-cl` on aarch64, see above), Linux/macOS prefer the system library (falling back to the vendored build if absent). `native_image_extensions()` in `media-sort-core` still lists `avif` unconditionally so the scanner sees AVIF even in a build without a native decoder (the backend can fall back to the ffmpeg pipe).

## Pre-commit hooks

Hooks run `cargo fmt --all --` and `cargo clippy --fix --allow-dirty --allow-staged --all-targets -- -D warnings`. Formatter and clippy always scan the whole workspace, not just staged files. If clippy fails the commit is rejected.

## Workspace layout

Five app crates in `crates/` with strict dependency order, plus a benchmark crate:

```
media-sort-gui       (iced 0.14, winit, wgpu — the app binary)
  ├─ iced-automation     (generic iced app automation & video rendering)
  ├─ media-sort-backend  (filesystem, media decoding)
  │    └─ media-sort-core    (settings, i18n, undo/redo, no system deps)
  └─ iced-mpv             (iced subscription/widgets for mpv video playback)
       └─ mpv-utils          (libmpv wrapper, worker protocol, rotation utils — no iced)

benchmarks           (divan benches for thumbnail/preview pipelines, see below)

packaging/           (per-OS release metadata: linux/, macos/, windows/; appimage/ = the
                     self-contained AppImage payload build, see "AppImage packaging")

website/             (Astro, Starlight docs template, React components)
```

`media-sort-core` must never depend on `media-sort-backend`, `iced-automation`, `iced-mpv`, `mpv-utils` or `media-sort-gui`. `mpv-utils` must never depend on `iced-mpv` or any iced crate — it is the dependency-light entry point for non-GUI consumers (benchmarks, tests). `media-sort-core` also carries ICU4X collation (`icu_collator`/`icu_locale_core` with compiled data) + `sys-locale` for locale-aware natural filename sorting (`natural_sort.rs`, used by the GUI folder tree and media grid) — pure Rust, so it still has no system deps.

## Code style

**No `mod.rs` files.** Prefer `parent.rs` + `parent/` directory over `parent/mod.rs`. Example: `state.rs` + `state/audio.rs` instead of `state/mod.rs` + `state/audio.rs`. This avoids the ambiguity of two possible locations for the module root and keeps filenames meaningful in editor tabs.

## libmpv

The GUI binary links libmpv at build time and loads it at runtime. The system must have `libmpv-dev` (or equivalent) installed to compile. Without it `cargo build` fails on the `libmpv-sys` crate.

The libmpv wrapper itself lives in `mpv-utils` (no iced/wgpu dependency): `MpvContext` (software render context, frame capture, `query_supported_extensions()`), the `VideoCommand`/`VideoEvent` worker protocol, `rotate_rgba` and `detect_video_rotation`/`Rotation`. `iced-mpv` layers the iced subscription, `VideoState` state machine and widgets on top and re-exports the `mpv-utils` items (`iced_mpv::MpvContext`, `iced_mpv::rotate_rgba`, ...). `media-sort-backend` and `benchmarks` depend on `mpv-utils` directly and compile without the iced/wgpu stack.

At startup the app queries mpv for supported formats via `demuxer-lavf-list` and builds the media type registry dynamically. Video/audio support depends entirely on the installed mpv version.

## Core rules

- **Git & commits:** Use conventional commits (`feat:`, `fix:`, `chore:`). Never commit `.Image-Sort-master/` (local-only legacy WPF copy, gitignored). See `media-sort-releasing`.
- **GUI settings & config schema:** Adding, changing, or removing a GUI setting must update `website/src/content/docs/*/config/settings.mdx` in all locales. Any TOML schema change must update `website/src/content/docs/*/advanced/config-file.mdx` in all locales. See `media-sort-website-and-docs` and `media-sort-state-and-ui`.
- **User-facing strings:** Add entries to all three locale files (`resources/locale/{en,de,ja}/main.ftl`). See `media-sort-website-and-docs` and `media-sort-state-and-ui`.
- **Keep docs honest:** Update `AGENTS.md` and the relevant `.agents/skills/<name>/SKILL.md` when modules, dependencies, build steps, settings, or workflows change. Do not recreate `docs/` (removed with the Rust rewrite; docs live in `website/`).
- **Legacy section references:** Code comments referencing `AGENTS.md` section titles map directly to the table below.

## On-demand skills

`.agents/skills/` follows the open Agent Skills standard (discovered by OpenCode, Claude Code, Codex, and others). Load with the `skill` tool or read the path directly:

| Skill | Original `AGENTS.md` sections | Load when |
|-------|-------------------------------|-----------|
| [`media-sort-architecture`](.agents/skills/media-sort-architecture/SKILL.md) | Architecture pattern, Module overview, Media entry model, Key dependencies | Navigating crates, TEA flow, modules, or dependencies |
| [`media-sort-pipelines`](.agents/skills/media-sort-pipelines/SKILL.md) | Video pipeline, Audio player, GIF handling, Document pipeline, Media type classification, Per-format decode pipeline | Working on video/audio/GIF/PDF/comic/EPUB/Office/LOK decoding or thumbnails |
| [`media-sort-state-and-ui`](.agents/skills/media-sort-state-and-ui/SKILL.md) | Settings, Configuration, Folder tree, Filesystem watcher, Caching, Internationalization, `build.rs`, Platform-specific code, Linux desktop integration / Wayland window icon | Editing settings, theme, watcher, folder tree, caches, i18n, or OS integration |
| [`media-sort-snap`](.agents/skills/media-sort-snap/SKILL.md) | Snap packaging (Linux) | Touching `snap/`, `gpu-2404`, Snap CI, or Store publishing |
| [`media-sort-flatpak`](.agents/skills/media-sort-flatpak/SKILL.md) | Flatpak (Flathub) | Touching `flatpak/`, portals, PulseAudio feature, or Flatpak CI/bumps |
| [`media-sort-appimage`](.agents/skills/media-sort-appimage/SKILL.md) | AppImage packaging (Linux) | Touching `packaging/appimage/`, `versions.env`, `verify.sh`, or AppImage CI/bumps |
| [`media-sort-releasing`](.agents/skills/media-sort-releasing/SKILL.md) | Releasing, Update mechanism, Dev vs release builds, Git | Cutting releases, editing `release.sh`/updater/CI workflows/caching, or release notes |
| [`media-sort-testing-and-bench`](.agents/skills/media-sort-testing-and-bench/SKILL.md) | Tests, Test coverage, Benchmarks crate | Adding/running tests, fixtures, or divan benchmarks |
| [`media-sort-website-and-docs`](.agents/skills/media-sort-website-and-docs/SKILL.md) | Maintaining documentation | Editing `website/`, demo video renders, canonical repo transform, or locales |
| [`media-sort-dependencies`](.agents/skills/media-sort-dependencies/SKILL.md) | Dependency updates (Renovate) | Changing `renovate.json`, dependency bump policy, `minimumReleaseAge`, or `dotnet-sdk` cap |

## Operational Capabilities & Environment

### Environment-Aware Execution Protocol
1. **Tool Introspection:** At the start of a task, inspect your active environment schema to identify any available specialized tools (e.g., semantic search providers, codebase indexers, memory managers, or specific file-parsing utilities).
2. **Conditional Prioritization:** - **If matching tools exist:** You must prioritize them over generic terminal commands (`bash`, `sh`) or custom manual scripts to achieve the task efficiently.
   - **If no matching tools exist:** Fall back freely to standard shell commands, core utilities, or manual file discovery methods to complete the objective.
3. **No Redundant Execution:** Do not manually replicate a task via command-line tools (like raw `grep` or manual script compilation) if an explicit environment tool is already configured and exposed to your context to handle it.
