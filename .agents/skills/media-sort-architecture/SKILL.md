---
name: media-sort-architecture
description: Media Sort TEA architecture, crate module overview, MediaEntry model, and key dependencies.
---

# Media Sort Architecture & Module Map

> Moved verbatim from root `AGENTS.md`. See root `AGENTS.md` for the full index of companion skills.

## Architecture pattern (iced / The Elm Architecture)

The GUI follows iced's TEA pattern with a unidirectional data flow:

- **Model** — `AppState` (`crates/media-sort-gui/src/state.rs:14`) holds all UI state
- **Messages** — `Message` enum (`crates/media-sort-gui/src/message.rs:8`) with nested sub-enums: `FolderMessage`, `MediaMessage`, `SettingsMessage`, plus a direct `Video(iced_mpv::PlayerMessage)` variant (the player's own message type carries both events and user intents — there is no separate `VideoMessage` enum)
- **Update** — `app::update()` (`crates/media-sort-gui/src/app.rs`) delegates to `update/` (`update.rs` plus domain submodules `update/{preview,file_ops,audio,image,thumbnails,metadata,scroll,media,folder,filesystem,drag_drop,keyboard,settings,video}.rs`), returning `Task<Message>` for side effects. Undo/Redo (`MediaMessage::Undo`/`Redo`) feed `AppState::start_async_media_scan(select_idx)`, which kicks off the same `scan_media_entries` background scan as `open_folder` rather than blocking the UI thread on a synchronous rescan; `poll_background_channels` drains and finally re-selects the entry at `pending_select_index`. Tests that need `entries` populated before asserting drain the async scan via the `drain_async_scan` helper in `update/tests.rs` (loops `poll_background_channels` until `scan_receiver` is `None`). There is no synchronous scan path in production or tests.
- **View** — `app::view()` delegates to `main_layout_view()` which composes 10 view sub-modules. `media_grid_view` is **virtualized**: only the cards within the current scroll viewport (±5 cards of buffer, computed via the shared `viewport_window` helper from `state.media_grid.scroll`, mirroring `subscriptions/thumbnail_tracker::update_viewport`) are constructed per frame, with leading/trailing `space()` of the same width padding the row so the scrollable's offset math is unchanged. `viewport_window` clamps both bounds to the filtered-list length so a stale scroll snapshot (folder switch to a smaller folder, or a search query shrinking the list, before the next `on_scroll` event) can never slice past the entry list — `open_folder` also resets `scroll.offset_x` to 0 for the same reason. Per-card `iced::widget::Id`s (and the equivalent per-folder-node IDs in `folder_tree_view`) were dropped — none were ever read elsewhere, so this also removes the per-frame `Box::leak` memory leak.
- **Subscription** — `app::subscription()` (`crates/media-sort-gui/src/app.rs`) merges 5 streams into `Message`:

| Stream | Source | Purpose |
|--------|--------|---------|
| Tick | `iced::time::every(16ms)` | Main loop tick; handles deferred exit + settings save |
| Keyboard | `subscriptions::keyboard` | Raw key events via `winit`, routed in `update/keyboard.rs` against typed `KeyAction` bindings |
| Events | `iced::event::listen()` | Window resize/move/close, mouse drag (divider resize) |
| Video | `iced_mpv::VideoPlayer::subscription_with` | mpv worker thread events (frame ready, playback progress, etc.); omitted in headless demo export via `app::demo_subscription` |
| Filesystem | `subscriptions::filesystem` | OS watcher events (adds/removes/renames) for the watched directory set, feeding `Message::FileSystemChanged` (see the Filesystem watcher section); also omitted from `demo_subscription` |

Note: `app::update()` (`crates/media-sort-gui/src/app.rs`) delegates to the `update` module (`crates/media-sort-gui/src/update.rs`), which holds the `#[cfg(test)] mod tests` unit tests (`update/tests.rs` + `update/tests/*` submodules).

## Module overview

### media-sort-core (no system deps)

| Module | Purpose |
|--------|---------|
| `actions/` | `ReversibleAction` trait + `MoveAction`, `RenameAction`, `DeleteAction`, `CopyAction`. **Symlink policy:** all action constructors refuse symbolic-link sources (`ActionError::SourceIsSymlink`), checked via the shared `path_utils::is_symlink` helper BEFORE and AFTER `canonicalize()` — `canonicalize()` would resolve the link and silently act on its TARGET (drag & drop accepts arbitrary OS paths), and the post-canonicalize re-check closes the swap window. `CopyAction::execute()` re-checks the source immediately before `fs::copy` (which follows links). Destination folders are always canonicalized at construction, so actions into a symlinked folder land in the real target directory. `MoveAction` refuses an existing destination (`TargetExists`), enforced at construction AND inside `execute()`/`rollback()` — `rename(2)` silently replaces, and Undo/Redo must not clobber a file that appeared at the old path since the move; destination checks use `symlink_metadata()` so dangling symlinks count as existing. Create-folder input is validated with `RenameAction::validate_stem` (rejects `/`, `\\`, `.`, `..`, OS-illegal chars). |
| `history.rs` | Undo/redo with `done`/`undone` stacks of `Box<dyn ReversibleAction>` |
| `l10n.rs` | Fluent-backed localization, auto-detects system locale, `tr()` for lookups |
| `media_type.rs` | `MediaType` enum (`Image`/`Video`/`Audio`/`Document`, with `MediaType::iter()` via `strum::EnumIter`), `DocumentKind` (`Pdf`/`Comic`/`Epub`/`Spreadsheet`/`Office`/`Markdown`/`PlainText`), global `MediaRegistry` (`OnceLock`), extension lists |
| `models.rs` | `MediaEntry`, `FolderNode` (with `FolderKind` icon classification: `Default`/`Git`/`Symlink`/`Locked`, plus `symlink_target` for display), `PinnedFolder` data types |
| `natural_sort.rs` | `NaturalCollator`: ICU4X-backed locale-aware natural filename sorting for the GUI folder tree and media grid (OS locale via `sys-locale`, independent of UI language). The lightweight ASCII `natural_cmp` page-ordering comparator lives with its only consumer in `media-sort-backend` (`media/document/comic/natural_sort.rs`) |
| `path_utils.rs` | Cross-platform path comparison utilities, `is_symlink` (single source of truth for the symlink-refusal policy), `atomic_write` (unique-temp + fsync + rename — used by the settings store), `unique_temp_path` (shared by the settings store and the updater; pid + counter keeps two app instances from racing on a shared temp name) |
| `settings/` | `SettingsStore` + sub-modules: `advanced`, `general`, `keybindings` (`KeyBindings` + typed `KeyAction` / `KeyActionSection` / `KeyActionSubsection` enums), `metadata_panel`, `pinned_folders`, `window_position` |
| `build.rs` | Auto-generates `locales_codegen.rs` from `resources/locale/` (see below) |

### media-sort-backend

| Module | Purpose |
|--------|---------|
| `cache.rs` | `CanonicalFileKey` (canonical path + byte length + mtime nanos) and `BoundedLru<K, V>` (bounded wrapper over `lru::LruCache` with `insert_with_evict`) |
| `process.rs` | Shared subprocess helpers (`new_hidden_command` applying `CREATE_NO_WINDOW` on Windows, `run_command_capped` with timeout + bounded stdout/stderr, `find_executable_on_path`, `path_starts_with_dash`, `is_sandboxed`), used by `ffmpeg_pipe.rs`, `poppler_pipe.rs`, `platform.rs`, and tests |
| `filesystem/scanner.rs` | `walkdir`-based media file discovery (`scan_media_files`), plus `classify_media()` (unified extension + `MediaRegistry` + single-pass GIF header classification) and `scan_media_entries()` |
| `filesystem/trash.rs` | Delete-to-trash: the `trash` crate, or — inside a Flatpak sandbox, where the platform remaps `$XDG_DATA_HOME` and the crate's home trash would be invisible to the desktop — `org.freedesktop.portal.Trash` (`filesystem/trash/portal.rs`), falling back to the real home trash (`trash_into_home_trash`, `$HOME/.local/share/Trash`) or `<mount_root>/.Trash-<uid>` when the portal refuses the file; repairs `0755` trash directory permissions to `0700` and resolves both absolute and mount-relative `.trashinfo` paths on restore |
| `filesystem/watcher.rs` | `notify`-based OS watcher: `watch_directories()` watches any set of directories non-recursively, classifies events into `Added`/`Removed`/`Modified`/`Renamed` (drops `Access` noise) and debounces bursts through a private 100 ms debounce thread — `notify-debouncer-mini` was rejected because it reduces every event to `(path, Any)` and would destroy the kind information the GUI routing relies on. Each debounced burst is delivered as ONE channel message (a 500-file copy = 1 message), and consumers treat a batch as "something changed, re-scan", never as a complete diff. **Rename classification:** backends that pair both sides (inotify) emit one event with two paths → `Renamed(from, to)`; Windows delivers the two sides as separate single-path `Name(From)`/`Name(To)` events and macOS (kqueue — the workspace pins the `macos_kqueue` notify feature) emits `Name(Any)` with the old path only for renames of watched entries (child create/delete/rename on a non-recursive watch arrive as directory-level `Modify(Data)` → `Modified(dir)` in notify 9), so a single-path side is classified by existence — the side that still exists is `Added` (destination), the vanished side is `Removed` (source). The existence check runs at flush time (100 ms+ after the event; create-then-delete windows can misclassify — fine for a refresh heuristic). |
| `media/format_pipeline.rs` | Per-format thumbnail/preview dispatch (private, shared by `thumbnail.rs` + `image_decoder.rs`), including case-insensitive `.ico`/`.ICO` handling and unified `SpecialImageFormat` (`Svg`/`Ico`) dispatch |
| `media/image_decoder.rs` | Full-resolution image loading via `image` crate; `load_preview()` (capped preview decode) |
| `media/svg.rs` | Pure-Rust `SVG`/`SVGZ` dimension reading and rasterization via `resvg` (bounded SVGZ decompression via `flate2`; blocks external/local file `<image>` refs) |
| `media/audio_decoder.rs` | `AudioPlayer` using `rodio` output + `symphonia` decoding. With the `pulse` feature, `audio_decoder/pulse.rs` writes to PulseAudio directly instead of a cpal device (the Flatpak enables it; see the Flatpak section) |
| `media/document.rs` + `media/document/` | Document thumbnails, paged/structured previews (`DocumentPreview`), and metadata extraction across `pdf.rs` (`poppler_pipe` fast path + cached `Arc<Pdf>` / `hayro::RenderCache` worker), `poppler_pipe.rs` (host `pdftoppm`/`pdfinfo` outside sandbox), `comic.rs` + `comic/{window_cache,zip_cbz,tar_cbt,sevenz_cb7,rar_cbr,comic_info,natural_sort}.rs` (pure-Rust `zip`/`sevenz-rust2`/`tar`/`rarchive`, O(1) TAR seek & index/window caches), `epub.rs` + `epub/{archive,container,cover,index,markdown,opf,xml}.rs` (`EPUB_INDEX_CACHE` in `epub/index.rs`), `office.rs` + `office/{archive,xml,rtf,thumbnail,spreadsheet,oxide,odt,odp,metadata}.rs` (`calamine` + `office_oxide` + ODF/RTF + `soffice_pipe`), `text.rs`, `os_preview.rs` (macOS QuickLook / Windows Shell / Linux XDG thumbnail cache), `soffice_pipe.rs` (RAII `ManagedTempDir`/`SofficeRuntime`/`SofficeSessionGuard`/`StagedConversion`/`ProfileLockGuard` persistent profile + dual `DiskPdfCache`s headless LibreOffice PDF bridge outside sandbox), and `lok_worker.rs` + `lok_worker/{protocol,dynlib,lok_ffi,child,supervisor}.rs` (isolated `--lok-worker` LibreOfficeKit subprocess with RAII `DynamicLib`/`LoadedDynamicLib`, `LokInstance`/`LokDocumentGuard` using raw-pointer `n_size`-checked `read_vtable_member` FFI, `ManagedTempDir`, `ChildSpawnGuard`, `WorkerProcess`, and `LokClient`) |
| `media/thumbnail.rs` | Thumbnail generation (dispatches into `format_pipeline`) |
| `metadata.rs` | `MetadataError`, shared `build_file_section()` / `merge_sections()`, and unified `extract_metadata(path, media_type)` dispatching to `metadata/{image,audio,video,document}_meta.rs` |
| `metadata/image_meta.rs` | EXIF extraction via `kamadak-exif` |
| `metadata/audio_meta.rs` | Audio tags via `id3`/`metaflac`/`mp4ameta` |
| `metadata/video_meta.rs` | Video metadata extraction |
| `metadata/document_meta.rs` | Document metadata (`File` + `Document` sections: `Kind`, pages/chapters/sheets/slides, PDF/EPUB/Office/ComicInfo/text fields) |
| `platform.rs` | Cross-platform OS hand-off (`open_externally`, `reveal_in_file_manager`, `is_safe_http_url`, `open_url`) plus `desktop_portal.rs` and `windows_shell.rs` |
| `platform/desktop_portal.rs` | Linux sandbox integration: `in_flatpak()` (the single Flatpak check, re-exported by `filesystem/trash/portal.rs`) and the `org.freedesktop.portal.OpenURI` actions that hand a file to the host's default handler / file manager, which the sandbox's session-bus policy makes the only route |
| `platform/windows_shell.rs` | Windows Shell integration: registers/unregisters the "Open with Media Sort" Explorer context-menu entries in the registry |

### mpv-utils (no iced dependency)

| Module | Purpose |
|--------|---------|
| `mpv_context.rs` | `MpvContext` (software render context, frame capture, `skip_frame()`, `query_supported_extensions()`), `MpvError`. Asks libmpv for its log messages and forwards them to `tracing` (`warn`/`error` by default, `info` — the chosen hwdec, the decoder, why an attempt failed — behind `RUST_LOG=debug`): libmpv hides them otherwise, and a Flatpak has no mpv CLI to run. Under verbose logging (`RUST_LOG=debug`/`trace`, or `MEDIA_SORT_MPV_TERMINAL`) mpv also writes to stderr at `msg-level=all=info`, because the event queue cannot be drained while a synchronous libmpv call blocks — which is precisely the "no frames" failure. `MEDIA_SORT_MPV_HWDEC` overrides the hardware decoder (default `nvdec-copy,vaapi-copy,d3d11va-copy,dxva2-copy,videotoolbox-copy`, avoiding FFmpeg 8.1's `vulkan-copy`; a pre-0.36 libmpv, whose `hwdec` is still an `OPT_STRING`, gets the single `auto-copy` instead — `resolve_hwdec` reads `mpv_client_api_version()`), and the worker logs a `video frame report` every five seconds at debug level (`video_size`, `rendered`, `delivered`, `dropped`, `starved`, `render_avg_ms`) plus the first-frame latency — the numbers that separate "the worker cannot keep up" from "the consumer cannot" |
| `worker.rs` | `VideoCommand`/`VideoEvent` worker protocol (raw frames + `Rotation` metadata), `rotate_rgba`, `PlayerConfig`, `start_video_worker(_with)` |
| `rotation.rs` | `Rotation` enum + `detect_video_rotation` (mp4 tkhd / EXIF / mp4ameta) |

### iced-mpv (iced subscription/widgets for mpv)

| Module | Purpose |
|--------|---------|
| `state.rs` | `VideoState` (observable state + command methods, `select()` load-or-reset, `reset()`, auto-`Deactivate` on drop), `PlayerMessage`/`PlayerHandle`, `VideoEvent` domain events (`LoadFailed`, `PlayExternally`, one-shot `FrameReady`) |
| `subscription.rs` | `video_player_subscription(_with)` — spawns the worker with a `PlayerConfig` (max frame size), delivers `PlayerHandle` + raw `WorkerEvent`s as iced messages |
| `player.rs` | `VideoPlayer` — self-contained state+subscription wrapper (`subscription_with_config` etc.); `view()` (with the `ui` feature) maps `VideoAction` into your message type |
| `widget/` | `controls.rs` (`media_controls_view`, transport-agnostic `MediaControlsState` snapshot — also drives audio), `player.rs` (`video_player_view`, hides controls until the worker connects), `shader.rs` (wgpu `VideoPipeline`/`VideoPrimitive`/`video_shader_view`, `wgpu` feature) |
| `action.rs` | `VideoAction` enum — user intent emitted by the widgets |
| `testing.rs` | `testing::ready()` — test-utils helpers for driving `VideoState` without a worker |

The raw tokio command channel is hidden behind the opaque `PlayerHandle`; production callers never name `tokio::sync::mpsc::Sender<VideoCommand>`, and tests use `iced_mpv::testing::ready()` instead (enabled via the `test-utils` feature in `[dev-dependencies]`). The crate's features: `ui` (default) adds the `lucide-icons` widgets, `wgpu` (default) adds the shader stack, `test-utils` adds the test helpers — `--no-default-features` builds the subscription/state core with no wgpu dependency at all. All user intents flow through `PlayerMessage::Action(VideoAction)`; `VideoState::update` applies them and returns `VideoEvent`s the app must handle.

### iced-automation (generic, no system deps)

| Module / Sub-crate | Purpose |
|--------|---------|
| `automation.rs` | Generic iced app simulation/automation engine, bounding box queries, custom HUD wrapper views, update interceptor helper |
| `headless.rs` | Headless emulator runner, raw video screenshot loops, ffmpeg pipeline encoder |
| `macros/` | Procedural macros (`#[message]` and `#[state(Message)]`) to generate boilerplate and traits for automation |

### media-sort-gui

| Module | Purpose |
|--------|---------|
| `app.rs` | `update()`, `view()`, `theme()` (via unified `THEME_OPTIONS` shared with `view/settings_dialog.rs`), `subscription()`, helper async tasks |
| `main.rs` | Entry point: init mpv registry, load settings, launch iced application, and set up the tracing filter (`log_filter()`): `RUST_LOG` wins outright, so a bare `RUST_LOG=debug` works — while the default holds `iced_winit` at `warn`, because its info-level "Window attributes" line formats the window icon as `RgbaIcon { rgba: [262144 numbers] }`, one line per byte (~260k lines per start). Use `RUST_LOG=iced_winit=warn,debug` for debug output without it |
| `message.rs` | `Message` and sub-enum definitions |
| `demo.rs` | Consolidates both interactive demo initialization and headless video export |
| `state.rs` | `AppState` struct (including `clear_active_preview()`), media scanning via `scan_media_entries()`; folder tree logic lives in `state/folder/tree.rs`, per-folder classification in `state/folder_inspection.rs` |
| `thumbnails.rs` + `thumbnails/` | `thumbnails.rs` (`generate_thumbnail_with_options`, `ThumbnailError`) + `thumbnails/{pool,video,image,document}.rs` (bounded ffmpeg/mpv/document worker pools and image/cover-art dispatch, replacing `subscriptions/prefetch.rs`) |
| `update/` | `update.rs` + domain submodules `update/{preview,file_ops,audio,document,image,thumbnails,metadata,scroll,media,folder,filesystem,drag_drop,keyboard,settings,video}.rs` (replacing `update/tasks.rs` and overloaded `update/media.rs`); `update/keyboard.rs` enforces modal focus gating (`is_modal_open`) and `MediaType` playback/document routing; `update/tests.rs` + `update/tests/*` submodules |
| `view/` | 11 view files: `main_layout`, `folder_tree`, `folder_panel`, `media_grid`, `media_preview`, `metadata_panel`, `control_panel`, `search_bar`, `settings_dialog`, `credits_dialog`, `overlay` (modal overlay + transient `status_toast`) |

Transient user feedback (refused drops, update failures, create-folder errors) goes through `AppState.status_message` (`StatusMessage { text, expires_at }`): set via `state.set_status(...)`, rendered as a non-blocking `status_toast` stacked above modals by `view/overlay.rs`, and expired by `handle_tick` against the tick's own `Instant` (sleep-proof). `open_folder` clears it. New user-visible strings need entries in all three locale files.
| `widgets/` | Custom widgets: `document_preview`, `video_canvas`, `video_player` (controls), `video_shader` (wgpu), `rename_modal`, `create_folder_modal`, `folder_icon` |
| `subscriptions/` | `keyboard.rs`, `video_player.rs`, `filesystem.rs` (OS watcher subscription, see the Filesystem watcher section) |

### Demo video export

`media-sort-gui --export` renders all flows × locales **sequentially** (parallel rayon rendering was reverted — every render is CPU/wgpu-bound and parallel runs contend to the point of being slower overall). Rendering is sequential, but these rules still apply:

- **Locale** is passed explicitly: `DemoConfig.locale` → `DemoApp::configure_settings_for_demo()` hook → `settings.general.locale`. Never mutate `LANG`/`LC_ALL` env vars for this — they are process-global.
- **Fixture dirs** are unique per render (`demo_<pid>_<counter>` in temp), created in `init_demo`.
- **Automation clock**: `AutomationState.real_time` must be `false` for headless export so flows advance only on deterministic virtual ticks (1 per frame). Interactive demos keep `real_time = true`. If both clocks drive the automation, wall-clock load fast-forwards steps relative to rendered frames.
- **Virtual cursor**: `VIRTUAL_CURSOR` (mirrors `AutomationState.virtual_cursor` for the headless render loop's hover drawing) is `thread_local!`. The arrow is drawn by `CursorOverlay` (stacked over the UI by `wrap_view`) from a 7-vertex pointer silhouette authored in reference units (`CURSOR_POINTER_UNITS`, ≈17×30 px at 1080p once `CURSOR_UNIT_SCALE` is applied) and scaled by `render_height / 1080 × CURSOR_UNIT_SCALE` clamped to 0.75–3.5, together with the outline width, so the same code reads in a 1080p export and in a small interactive demo window; a light translucent offset drop shadow (alpha 0.22, ≈2 px) keeps the light fill visible on light themes without turning the glyph dark. A click never recolours the arrow: it draws a separate expanding ring at the tip, whose radius and alpha come from `AutomationState::click_elapsed` (`virtual_elapsed` since `click_started_at`), never wall-clock time and never `step_elapsed` — the step scheduler resets that clock too, which used to restart the ring at full opacity for one frame at every step transition — so the headless export stays frame-exact.
- Flow specs reference fixture files by absolute name (e.g. `$DEMO_ROOT/mock 5.png`) — when renumbering/renaming `resources/MockState/`, update `resources/demo_flows/*.json` accordingly.

### website (Astro + Starlight)

| Directory / File | Purpose |
| --- | --- |
| `astro.config.mjs` | Multi-language routing configuration, Starlight options, and React integration layer |
| `src/content/docs/` | Localized technical documentation manuals (`.md` and `.mdx` extensions) |
| `src/components/` | Custom interactive UI layers (e.g., React keyboard maps) embedded into manuals |

## Media entry model

`MediaEntry` (`crates/media-sort-core/src/models.rs`) is `{ path, media_type, file_name, animated }`:

- `media_type` is set by `media_sort_backend::filesystem::scanner::classify_media(path, animate_gifs=user_setting)` at scan time. For GIFs this in turn calls `image_decoder::is_animated_gif` — a **header-only scan** that counts image descriptors (0x2C) without decoding frames, since `GifDecoder` allocates `logical_screen_w * logical_screen_h * 4` (no limits) on the first frame read (a 15-byte crafted GIF could force a ~16 GiB allocation on the UI thread) — to decide whether static GIFs (`is_animated_gif == Some(false)`) get reclassified as `Image` regardless of the user setting.
- `animated` caches the raw `is_animated_gif` result (`Some(_)` for GIFs, `None` for non-GIFs) so `thumbnails::generate_thumbnail_with_options` doesn't have to re-run the header scan — that path takes `(path, media_type, animated, should_keep)` from the caller without re-running discovery. Future callers wanting an "Animated: true/false" metadata panel field can read this directly instead of re-opening the file.
- The scan-time classification runs inside `scanner::scan_media_entries(dir, animate_gifs)` (called from `state.rs::open_folder`, `start_async_media_scan`, and `begin_refresh_scan`) and is drained incrementally by `update::poll_background_channels`. `update::media::handle_media_scan_completed` receives pre-built entries from `Task::perform` callers and preserves the `animated` field.

The benchmarks crate builds the same vendored static libjpeg-turbo as the backend (cmake + nasm needed) and uses the `ffmpeg`/`ffprobe` CLIs for those variants; ffmpeg-dependent and mpv-dependent tests skip gracefully when the tools are unavailable. Correctness tests for every variant run via `cargo test -p benchmarks`.

## Key dependencies beyond Rust std

| Crate | Used for |
|-------|----------|
| `lucide-icons` | Icon font bundled at compile time via `.font()` |
| `rfd` | Native file/folder picker dialogs |
| `lru` | LRU caches |
| `wgpu` + `winit` + `ash` + `raw-window-handle` | Vulkan interop for video frames |
| `symphonia` (all codecs) + `rodio` | Audio decoding and output |
| `kamadak-exif` + `id3` + `metaflac` + `mp4ameta` | Metadata extraction |
| `resvg` + `flate2` | Pure-Rust `SVG`/`SVGZ` rendering (blocks external/local file `<image>` refs; bounded SVGZ decompression via `flate2`) |
| `hayro` | Pure-Rust PDF rendering and metadata extraction |
| `calamine` + `csv` | Spreadsheet (`.xlsx`/`.xlsm`/`.xlsb`/`.xls`/`.ods`) and CSV/TSV parsing |
| `zip` + `sevenz-rust2` + `tar` + `rarchive` + `quick-xml` | Comic archives (`.cbz`/`.cb7`/`.cbt`/`.cbr`), EPUB, and Office XML/ODF parsing |
| `notify` | Filesystem watcher |
| `walkdir` | Media file scanning |
| `trash` | Cross-platform delete-to-trash |
| `fluent` + `fluent-bundle` + `unic-langid` | i18n |
