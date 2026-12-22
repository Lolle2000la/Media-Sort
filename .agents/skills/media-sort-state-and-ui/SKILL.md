---
name: media-sort-state-and-ui
description: Settings persistence, config/theme, folder tree, filesystem watcher, caches, i18n/build.rs, platform code, and Wayland icon.
---

# Media Sort State, Settings, UI & Platform

> Moved verbatim from root `AGENTS.md`. See root `AGENTS.md` for the full index of companion skills.

## Settings

`SettingsStore` (`crates/media-sort-core/src/settings/store.rs:54`) has 6 sub-structs:

- `GeneralSettings` — locale, dark mode, reopen folder, update checks, GIF animation, folder tree width, per-session pinned folders, `show_documents_by_default` (`true` by default; seeds the active-session Documents filter chip when opening a folder)
- `KeyBindings` — all user-configurable shortcuts
- `MetadataPanelSettings` — expanded state and panel width
- `PinnedFoldersSettings` — list of pinned folder paths as strings
- `WindowPosition` — left, top, width, height
- `AdvancedSettings` — `disable_hardware_decoding` (video playback only, see the video pipeline section) and `enable_libreoffice_preview` (`true` by default; enables headless LibreOffice PDF conversion for Office previews outside sandboxes)

Saves are **atomic** (temp file + rename); a symlinked config path is resolved first so the rename lands on the real target and the user's symlink stays intact.

Settings are persisted via a **dirty-flag + tick-coalesced** scheme, not eagerly. Call sites that mutate a setting call `state.settings.mark_dirty()` instead of `save()`; the 16 ms `Tick` subscription in `app.rs` (see `handle_tick`) then calls `state.settings.save_if_dirty()` once per tick, so the cost of `toml::to_string_pretty` + `std::fs::write` is amortized across at most one disk write per ~16 ms regardless of how many settings changed in that window. Crash-resilience granularity is also one tick (~16 ms of pending mutations); **force-flush** sites (`state.settings.save()` directly, not via `save_if_dirty`) remain at the three exit paths — `Message::Quit`, the `should_exit` branch of `handle_tick`, and `Message::EventOccurred(Window::CloseRequested)` — so a pending dirty state is always flushed before the process tears down. The `UI_TEST` env var swaps the config path to `ui_test_config.toml` for testing.

**Multi-instance sync (field-granular saves + reload):** `save()` never writes the whole store anymore. The store keeps a `last_saved` snapshot (`toml::Value`, set on load/save/reload); on save it diffs the current serialization against the snapshot, and merges **only the changed fields** onto the freshly-read on-disk TOML (unknown keys from future versions survive — the reload baseline is re-serialized through the known structs so unknown keys can never be mistaken for removals). An unchanged store writes nothing (no mtime bump, no clobber). `reload_from_disk()` re-reads the file and adopts external changes field-by-field, with two rules: unflushed local changes (fields differing from `last_saved`) always win over disk, and **session-scoped** subtrees — `window_position`, `general.last_opened_folder`, `general.last_selected_media` (the `SESSION_SCOPED_PATHS` const), plus `pinned_folders` when `general.session_pinned_folders` is enabled (the scope decision is read from the *merged* state, so a concurrent toggle takes effect in the same reload) — are never adopted from disk and keep their local baseline. The merge is **best-effort**: the read-merge-rename in `save()` is not locked, so two instances saving within the same instant can still lose one update (last rename wins with a stale read); the 1 Hz reload poll heals that within a second, but do not rely on it for correctness-critical data. The GUI polls `reload_from_disk` once per second in `handle_tick` (gated by `AppState.settings_reload_at` + a `custom_path` check, before `save_if_dirty` so a reload never reverts an unflushed edit, and compiled out of demo builds so parallel headless renders stay deterministic); on a change, `update/settings.rs::apply_external_settings_changes` mirrors the derived UI state — locale + localized placeholders (`apply_locale_if_changed`, shared with `SettingsMessage::ChangeLanguage`), the `metadata.panel_expanded` mirror, and pinned folders (`AppState::sync_pinned_folders_from_settings`, which runs even when the store reloaded — with per-session pins enabled the reload simply never adopts external pins, so the sync is a no-op). Plain fields (theme, keybindings, widths, hardware decoding) are read live from `state.settings` by the view/subscription layers and need no mirroring.

To add a new persisted setting:
1. Add the field to the appropriate sub-struct in `crates/media-sort-core/src/settings/`
2. Add `#[serde(default)]` (or a concrete default) so old configs remain loadable
3. If the setting has a UI toggle, call `state.settings.mark_dirty()` after mutation (the next `Tick` flushes it; the three exit paths above force-flush)
4. If the setting is exposed in the GUI view, update the **Application Settings** manual ([settings.mdx](website/src/content/docs/en/config/settings.mdx)) in all supported locales
5. If the configuration schema changes (new key/default/section), update the **Configuration File** manual ([config-file.mdx](website/src/content/docs/en/advanced/config-file.mdx)) in all supported locales
6. If the setting must NOT be shared across running instances (per-instance session state), add its dotted path to `SESSION_SCOPED_PATHS` in `settings/store.rs` (or, for a user-selectable scope like `general.session_pinned_folders`, extend the dynamic scope decision in `reload_from_disk`)

## Configuration

The `general.theme` setting accepts the iced theme names shown in the settings dialog's pick list plus `"Auto"` (the default). `"Auto"` resolves through `app::theme()`: `AppState.system_theme` (`iced::theme::Mode`) holds the OS light/dark preference, resolved once at startup via `iced::system::theme()` and kept live by the `SystemThemeChanged` message from the `iced::system::theme_changes()` subscription (cross-platform: Windows registry/`UISettings`, macOS `AppleInterfaceStyle`, Linux desktop portal `color-scheme`). `Mode::None` (not yet resolved) falls back to Light. Explicit themes ignore the system mode entirely; legacy WPF configs still migrate their `DarkMode` bool to `"Dark"`/`"Light"`.

## Folder tree

The folder tree (`state/folder/tree.rs::build_children` / `build_parent_chain` / `build_tree_nodes_data`, rendered by `view/folder_tree.rs`) classifies every node via `inspect_folder()` (`state/folder_inspection.rs`), which stores a `FolderKind` on the `FolderNode`:

- **`Git`** — the folder contains a `.git` entry (lowest priority)
- **`Symlink`** — the folder is a symlink; `symlink_target` (resolved via `canonicalize`, `read_link` fallback for dangling links) is shown next to the node name
- **`Locked`** — contents not listable (read_dir `PermissionDenied`) or not writable (unix: no `0o222` write bits on the target's metadata; Windows: readonly attribute)
- **`Default`** — plain folder

Priority at build time: `Locked` > `Symlink` > `Git` > `Default`. `widgets/folder_icon.rs::icon_for()` maps kinds to lucide glyphs (FolderLock/FolderSymlink/FolderGit2/Folder/FolderOpen); the view overrides with `FolderBookmark` for pinned roots (depth 0, index > 0) and `FolderRoot` for filesystem roots (`path.parent().is_none()` — `/` on unix, drive roots on Windows; also used for the root of the parent chain). Parent-nav (chain) nodes keep the arrow-up glyph except at the filesystem root.

**Symlinked folders are followed transparently:** `build_children` includes symlink-to-directory entries, `read_dir` on them lists the target's children, expanding/selecting works like any other node, and `open_folder` canonicalizes the path up front so the tree, scanner and watcher all operate on the real target. Move/copy destinations are canonicalized by the action constructors, so sorting into a selected symlinked folder lands in the final target. The symlink-refusal policy for *file sources* is unchanged (see the `actions/` row above). Note `is_current` uses `paths_equal` (canonicalize-based), so the symlink node through which the current folder was entered is highlighted.

**Expansion state:** `ToggleExpand` carries the clicked node's *flat index* (same disambiguation as selection) because the current root and chain nodes can share a path (e.g. pinned breadcrumbs containing the current folder); path-only matching would toggle the wrong node. `toggle_folder_expand` falls back to re-resolving the path's current index when the click index is stale. Chain nodes are built with only nested breadcrumb children; expanding them rebuilds the real child listing via the shared `rebuild_node_children`, and `rebuild_expanded_children` in `build_tree_nodes_data` re-populates nodes that `restore_expansion` re-marked as expanded (previously they rendered as expanded with no real children and, with no chevron, could never be expanded until the folder was reopened).

## Filesystem watcher

External changes (adds, renames, moves, removes made outside the app) flow from the OS into the media grid and the folder tree through a watcher pipeline:

1. **Watched set** — `AppState::watched_directories()` (`state.rs`) computes the directories whose direct children are displayed: the current folder (media grid), every expanded folder-tree node, plus the current folder's **parent** (so a rename/delete of the current folder itself stays visible on backends that deliver no self-events — Windows reports nothing for a deleted current folder unless the parent is watched). Paths are canonicalized (symlinked nodes watch their real target) and filtered to existing dirs. The set is a pure function of the tree — no cache, so it can never go stale. It is recomputed per `subscription()` call (including each 16 ms tick — a tree walk plus a `canonicalize` per dir, trivial at UI scale).
2. **Subscription** — `subscriptions/filesystem.rs` keys an iced subscription on that set (`Subscription::run_with` with the sorted dir list + a `watch_generation` counter as the hashable id): iced restarts the stream whenever the set changes (folder switch, expand/collapse), so the OS watches always mirror the screen. The generation is bumped when a watched directory was deleted and recreated at the same path — the path list is unchanged, but the OS watch on the old inode is dead, so the identity must change to force a restart. The stream calls `media_sort_backend::filesystem::watcher::watch_directories()` and forwards each debounced burst as ONE `Message::FileSystemChanged(Vec<FileSystemEvent>)` — a 500-file copy is one routing pass, not 500. `FileWatcherHandle` lives inside the stream closure — dropping it (subscription restart/replacement) stops the watcher and its debounce thread. Excluded from `demo_subscription` so parallel headless renders stay deterministic.
3. **Routing** — `update/filesystem.rs::handle_filesystem_events` decides per event kind:
   - `Added`/`Removed`/`Renamed` whose parent is the **current folder** → media refresh
   - `Added` dir / `Removed`/`Renamed` of a path in the **folder tree** (or with a parent in the watched set) → tree refresh; a `Renamed` triggers the tree rebuild only for directories (`to.is_dir()` or the source was a tree node) — a file rename changes nothing the tree displays
   - `Modified` on a **directory** that is the current folder (→ media + tree refresh) or another watched dir (→ tree refresh) — the safety net for backends that under-report children; `Modified` on a **file** (content-only) is deliberately ignored — structure is unchanged
   - the current folder itself removed → media + tree refresh plus a `watch_generation` bump (re-establishes the watch if an external tool recreated the folder at the same path); if it no longer exists, the view moves to the closest existing ancestor instead
   - the current folder itself renamed → `open_folder` on the new path (follow), but only where the backend pairs rename sides (inotify, with the parent watched); where it can't pair (Windows/macOS deliver the two sides separately), the view moves up to the closest existing ancestor like a plain deletion
   - externally renamed pinned folders get their `pinned_folders` entry (and persisted settings path) updated to the new path — **known limitation:** this only runs on the paired-rename branch (inotify); on Windows/macOS the pin stays stale
4. **Media refresh** — `AppState::start_media_refresh()` starts a *replace-mode* scan (`MediaGridState.scan_replace` + `scan_buffer`): the existing entries stay visible while the scan runs (no grid blanking), and on completion `apply_refresh_selection` (`update.rs`) swaps the entries and restores the selection **by path** — same file selected, just at its new sorted index; only when the selected file vanished does it fall back to `select_and_load_entry` on the clamped old index. If the user had no selection, none is made (an external change never silently loads entry 0). The replace path bypasses the `reopen_last_selected_media` logic (that's folder-open semantics). Because every batch triggers a full rescan (never a partial diff), the grid self-corrects even when the backend under-reports events.
5. **Coalescing** — both refresh pipelines coalesce latest-wins instead of restarting on every event: if a scan/rebuild is in flight, `pending_refresh`/`tree_refresh_pending` is set, and `poll_background_channels` starts exactly one follow-up pass when the in-flight one lands. An event storm (copying hundreds of files) therefore costs at most one extra scan/rebuild after the last event instead of one thread per batch. `open_folder`/`start_async_media_scan`/`build_folder_tree` reset the refresh state (a folder switch always starts fresh).

**Platform backend notes:** Linux uses inotify (pairs rename sides, per-child events — the most precise backend; the "follow renamed current folder" branch is effectively inotify-only). Windows uses ReadDirectoryChangesWatcher (rename sides arrive as separate `Name(From)`/`Name(To)` single-path events; self-rename/delete of the current folder needs the parent watch, which is always active). macOS uses **kqueue** (the workspace pins notify's `macos_kqueue` feature, not FSEvents): it detects new children by scanning the directory on a `NOTE_WRITE` and reports only the FIRST not-yet-known entry, never reports deletions of pre-existing files (a directory-level `Modified` is emitted instead — hence the dir-`Modified` routing), and emits `Name(Any)` with the old path for renames of watched entries. The kqueue under-reporting is why consumers must treat any batch as "something changed, re-scan" rather than a complete diff.

In-app actions (move/delete/rename/copy) also trigger watcher events, so a redundant refresh runs shortly after — harmless by design (idempotent scan, selection preserved by path), it just keeps the grid consistent with the filesystem's view.

## Caching

| Cache | Type | Capacity | Purpose |
|-------|------|----------|---------|
| `thumbnail_cache` | `LruCache<PathBuf, Handle>` | 200 | Grid thumbnails |
| `image_cache` | `LruCache<PathBuf, Handle>` | 20 | Preview images (capped at 1920×1440, see below) |
| `media_errors` | `MediaErrorTracker` | 10,000 | Tracks media files that failed to read or decode along with error details; prevents retry spam (capped so a folder of a million bad files cannot grow a ~200 MB map) |
| `MediaGridState.lower_names` | `Vec<String>` (parallel to `entries`) | unbounded | Precomputed lowercase `file_name`s consumed by `filtered_entries`; rebuilt via `rebuild_lower_names()` and MUST be called from every site that mutates `entries` (`clear`/`extend`/`retain` in `state.rs::open_folder`, `update.rs::poll_background_channels`, `update/media.rs`, `update/folder.rs`) |

When selection changes, next/previous images are preloaded into `image_cache`.

## Internationalization

Fluent `.ftl` files in `resources/locale/{en,de,ja}/`. Adding a string requires entries in all three locales. The language is auto-detected from the system locale at startup.

## build.rs — locale code generation

`crates/media-sort-core/build.rs` scans `resources/locale/` and generates `locales_codegen.rs` into `OUT_DIR`. It:
- Discovers available locales from subdirectory names
- Reads `# locale-name: <display name>` comments from each locale's `main.ftl`
- Generates `AVAILABLE_LOCALES`, `locale_display_name()`, and `load_ftl()` functions
- Emits `cargo:rerun-if-changed` for each locale file so rebuilds trigger on FTL changes

The generated code is never committed — it lives in the build output directory.

## Platform-specific code

| Feature | Windows | macOS | Linux |
|---------|---------|-------|-------|
| Open externally | `cmd /C start` | `open` | `xdg-open` (the `OpenURI` portal under Flatpak) |
| Trash | `filesystem/trash.rs` (windows impl) | `filesystem/trash.rs` (macos impl) | `filesystem/trash.rs` (freedesktop impl; `org.freedesktop.portal.Trash` under Flatpak) |
| Windows integration | `integration_with_windows` setting, `#[cfg(target_os = "windows")]` | N/A | N/A |
| Config dir | `%APPDATA%` | `~/Library/Application Support` | `$XDG_CONFIG_HOME` |
| Update mechanism | `check_for_updates_on_startup` toggle in settings | (same) | (same) |
| Window icon | `window::Settings.icon` (`packaging/windows/icon.ico`) | app bundle icon (`packaging/macos/icon.icns`) | X11: `window::Settings.icon`; Wayland: desktop-entry lookup (see below) |

## Linux desktop integration / Wayland window icon

Wayland compositors never read the window icon from the client. They resolve a toplevel's icon, display name and launcher grouping through the desktop entry whose file name (minus `.desktop`) matches the toplevel's `app_id`, which winit sets from `window::Settings.platform_specific.application_id`. An AppImage that was never "integrated" by appimaged/AppImageLauncher/Gear Lever has no such entry in the XDG data directories, so the shell falls back to a generic icon even though the AppImage ships `MediaSort.desktop` and the icon files itself.

`crates/media-sort-gui/src/linux_desktop.rs` (`application_id()`, called once from `main.rs`) closes that gap at startup:

1. If a packaged or hand-written `MediaSort.desktop` (the canonical id) exists anywhere, it wins: its name is used as the app id and nothing is written.
2. Otherwise it scans `$XDG_DATA_HOME/applications` and `$XDG_DATA_DIRS/*/applications` for a `*.desktop` file whose `Exec`/`TryExec` launches the running `$APPIMAGE` (or, when there is no AppImage, the running executable) - any integration tool, any file name; quotes, `env` prefixes and `\s` escapes are parsed. Paths inside the running AppImage's own `$APPDIR` mount are ignored - the compositor cannot see the mount, so its bundled entries must not count as "already registered" (AppImageKit's default `AppRun` prepends `$APPDIR/usr/share` to `$XDG_DATA_DIRS`). If found, its file name is adopted as the app id and nothing is written.
3. Otherwise - when no `MediaSort.desktop` exists anywhere - it writes a hidden `NoDisplay=true` desktop entry plus the app icon into `$XDG_DATA_HOME`, under a name unique to this module (`applications/mediasort-wayland.desktop` and `icons/hicolor/scalable/apps/mediasort-wayland.svg`, the same scalable icon the AppImage ships) via `path_utils::atomic_write`.

The provisioned files are kept between runs - they are what gives the shell the icon, and removing them at exit would only churn icon/menu caches and break window grouping across a restart. Because their name is unique to this module they can never collide with or shadow a packaged, distro- or tool-managed `MediaSort.desktop`, and a foreign file found at one of those paths is left untouched. They are removed again only when a canonical `MediaSort.desktop` appears (or when one was written under the canonical name by an earlier revision), so the packaged entry's icon and running state take over. Writes are skipped when content is unchanged so icon themes/menu caches are not re-scanned needlessly. Nothing is provisioned on non-Wayland sessions - on X11 the icon is delivered by the window itself (`window::Settings.icon`), so only the app id is set there (to the canonical `MediaSort`, which matches the packaged/Gear Lever `StartupWMClass`). The hidden entry adds nothing to application menus - it exists only so shells can find the icon - and it also makes `cargo run` and the standalone binary show the icon on Wayland (without an AppImage, `Exec` points at the running executable). Paths containing `%`, `$`, backticks or control characters are skipped: those have no `Exec` encoding that GLib's key-file layer/loader, KDE's parser and `desktop-file-validate` all agree on. Everything else - including spaces, `"` and `\` - is escaped for both the key-file and the shell parsing layer (verified against `desktop-file-validate`, GLib's loader and KDE's `KConfig`/`KShell`).

The embedded icon is `packaging/linux/icon.svg` itself (the scalable SVG the AppImage also ships), so it cannot drift from the packaged icon; GNOME (librsvg) and KDE (QtSvg) render theme SVGs natively. (`xdg-toplevel-icon-v1` would remove the need for all of this, but iced 0.14 pins winit 0.30, which cannot speak it; revisit when iced ships a newer winit.)
