# Migration Plan: Electron → Rust (Tauri v2)

Migrate Atomic Audiobook Player from Electron + React + TypeScript to
**Tauri v2** (Rust backend, React UI), targeting:

1. **macOS (lead platform)**: Apple Silicon, `aarch64-apple-darwin`. Intel Macs
   are out of scope.
2. **Debian/Ubuntu**: catches up to macOS in Phase 7.
3. **Windows**: catches up to macOS in Phase 8.

## Platform Rule: One OS at a Time

Work happens on the OS we are sitting at. We don't write code, tests or
workarounds for an OS we can't run. `SYNC.md` records what each OS has
implemented and verified, and what it still owes. `TODO.md` holds the work
itself. Every commit that changes a feature updates both files.

Shared code should avoid needless single-OS choices (hardcoded paths, for
example). Where something is OS-specific, log it in `SYNC.md`.

## Repository Layout

The repo uses a split layout for the duration of the migration:

- **`reference/`** — the frozen Electron app (React renderer, Electron main,
  scanner, webpack/Forge configs), moved here intact. It is a
  read-only starting point that the Rust app improves on, and it doesn't need
  to build or run. Migration phases **port code from
  `reference/`** into the new app; `reference/` itself is never modified and
  is deleted once all three platforms have caught up.
  The last commit before the split is tagged `electron-final`.
- **Repo root** — the new Tauri v2 project (scaffolded in Phase 1): `src/`
  for the Vite + React frontend, `src-tauri/` for the Rust core, plus
  root-level config (`tauri.conf.json`, `vite.config.ts`, `Cargo.toml`).

## Strategy

Tauri v2 replaces the Electron shell with a Rust backend while keeping the
existing **React 19 + Redux Toolkit + Tailwind** renderer almost intact. This
avoids a full UI rewrite and lets us migrate incrementally, feature by feature.

| Current (Electron)                 | Replacement (Rust/Tauri)                        |
|------------------------------------|-------------------------------------------------|
| Main process (`reference/src/index.ts`)      | Tauri Rust core (`src-tauri/src/main.rs`)       |
| Preload bridge (`reference/src/preload.ts`)  | Tauri commands + events (`@tauri-apps/api`)     |
| Scanner utility process            | Rust async task (tokio) with progress events    |
| `music-metadata` (npm)             | `lofty` crate (audio metadata)                  |
| HTMLAudioElement + Web Audio EQ    | `rodio` + `symphonia` + `cpal` + `biquad` EQ    |
| Custom protocols (cover/file)      | Tauri custom protocol or `asset` protocol       |
| `localStorage` persistence         | SQLite (`rusqlite`/`sqlx`) + app config dir     |
| `library.json` / `root_directories.json` | SQLite tables in `dirs::data_dir()`        |
| Electron Forge packaging           | `tauri bundler` (.app/.dmg first, then .deb and a Windows installer) |

### Why not a pure-Rust UI (egui/iced/Dioxus)?

A native Rust UI would mean rewriting every page (home, library, settings,
bookmarks, collections, bulk-edit) and losing the Tailwind design system.
Tauri keeps the UI investment and still delivers a native binary (~10 MB vs
~200 MB Electron bundle) with Rust owning all backend logic. A pure-Rust UI
can be reconsidered later as a separate effort.

---

## Phase 0 — Inventory & Freeze

**Goal:** Document exactly what must be reproduced; stop new Electron features.

- [x] Feature checklist with the real state of each feature (appendix).
- [x] Catalog of IPC channels, events and custom protocols (appendix).
- [x] Catalog of `localStorage` keys (appendix).
- [x] Tag the last pre-migration commit as `electron-final`. Work stays on
      `master`; there is no migration branch.

**Exit criteria:** Written parity checklist (this doc's appendix) that QA can
be done against.

---

## Phase 1 — Tauri Scaffold on macOS

**Goal:** `npm run tauri dev` shows the existing React UI in a Tauri window on
this Mac, with no backend functionality wired yet.

### Prerequisites (macOS)

- Xcode Command Line Tools: `xcode-select --install`
- Rust stable via rustup, with the `aarch64-apple-darwin` target
- Node.js and npm (the Tauri CLI is a dev dependency, so no global install)

### Scaffold

- [x] Vite + React 19 + Tailwind 3 at the repo root; `src-tauri/` for Rust.
- [x] Copy the renderer from `reference/src/`, leaving out the Electron main
      process, preload and scanner.
- [x] `src/api/` replaces `window.electronAPI`, stubbed until Phases 2 and 3.
- [x] `tauri.conf.json`: identifier `com.atomic.audiobookplayer`, window
      1200x800, minimum 900x600.

**Exit criteria (macOS):** the window opens, every route renders, the theme
toggle works, and stubbed calls don't crash the UI. Debian/Ubuntu and Windows
repeat this check in their own phases.

---

## Phase 2 — Rust Core: Persistence Layer

**Goal:** Replace all `localStorage` + JSON-file persistence with a Rust-owned
SQLite database, exposed via Tauri commands.

- [x] Crates: `rusqlite` (with `bundled`), `serde`, `serde_json`, `dirs`,
      `thiserror`, `tauri-plugin-dialog`. `tokio` waits for the scanner (Phase 3).
      The dialog plugin needs Rust 1.94, so `rust-version` is now 1.94.
- [x] DB location: `dirs::data_dir()/atomic-audiobook-player/library.db`
      (`~/Library/Application Support` on macOS).
- [x] Schema v1 tables (`src-tauri/src/db.rs`; migrations are append-only and
      a database newer than the app is refused):
  - `books` (from `LibraryBook`: id, title, author, narrator, cover path,
    directory, duration, progress, status, liked, timestamps)
  - `chapters` (per-file durations — currently recomputed every scan; cache them)
  - `bookmarks` (replaces `audiobook_bookmarks`)
  - `collections`, `collection_books`
  - `root_directories`
  - `settings` (key/value, replaces `atomic_settings`, `atomic_font_size`,
    `readit-eq-bands`, `library_view_mode`, sidebar state)
  - `playback_state` (replaces `audiobook_playback_position`, `audiobook_progress`)
  - `logs`: left out; Phase 5 uses a log file via `tracing` instead
- [x] One-time import of `library.json` and `root_directories.json` from
      Electron's `userData` folder (`src-tauri/src/import.rs`). It runs only
      into an empty database, never changes the old files, and retries on the
      next launch if a file can't be read.
      **Decided 2026-12-18:** Electron's `localStorage` (bookmarks, progress,
      settings) is not imported. The Tauri webview can't read it, `reference/`
      is frozen, and the Bookmarks page never showed saved bookmarks (B6).
- [x] Tauri commands: library and folders done; `get_settings` and
      `set_setting` done (`src-tauri/src/settings.rs`, read through
      `src/api/prefs.ts`); likes, progress and playback state done
      (`src-tauri/src/progress.rs`), bookmarks and collections done
      (`bookmarks.rs`, `collections.rs`).
- [ ] Frontend: write a thin root-level `src/api/` TS module wrapping
      `@tauri-apps/api/core.invoke`, then swap the `window.electronAPI.*` call
      sites (see `reference/src/preload.ts` for the full surface) and
      localStorage reads one slice at a time as code is ported from
      `reference/` (Redux slices keep their shape; only the persistence source
      changes).

**Exit criteria:** Restart the app → library, settings, bookmarks, and progress
survive, all served from SQLite.

---

## Phase 3 — Rust Library Scanner

**Goal:** Replace `reference/src/scanner/worker.ts` (utility process) and
`reference/src/scanner/manager.ts` with a Rust scanner emitting Tauri events.

- [x] Crates: `lofty` 0.26 (replaces `music-metadata`) and `sha2` (book ids).
      A plain thread with a stop flag replaced `tokio`; `std::fs` replaced
      `walkdir`; `image` isn't needed, covers are saved as they come.
- [x] Two-phase algorithm in `src-tauri/src/scanner.rs`: find every folder
      with audio files (`.mp3 .m4a .m4b .flac .ogg .opus .wav .aac`), then read
      the first file's tags for the book and each file for its title and duration.
      **Decided 2026-12-18:** `.wma` is dropped: lofty can't read it and macOS
      can't play it. A folder of only WMA files is reported in Settings → Logs.
- [x] Book ids stay Electron's (first 16 hex digits of the SHA-256 of the folder
      path), so imported books keep their likes, bookmarks and collections.
- [x] Events `scan://progress`, `scan://book-found`, `scan://complete`,
      `scan://error`, read through `listen` in `src/api/index.ts`; the Redux
      slice and `useScanLibrary` keep their shape. A cancelled scan sends no
      `complete` (the UI already closes the overlay itself).
- [x] Commands `start_scan` and `cancel_scan`; a new scan stops the old one.
- [x] Covers: an image in the folder wins; embedded art goes to
      `dirs::cache_dir()/atomic-audiobook-player/covers/<book_id>.<ext>`, no
      longer into the user's folder. The database keeps file paths; the asset
      protocol serves them (`convertFileSrc` in `src/api/index.ts`), with each
      root folder and the covers folder allowed at startup and when added.
      Electron's `audiobook-cover://` links are turned back into paths on import.
- [x] B1: books are saved one at a time and keep likes, progress and dates.
      Books whose folder is gone are removed only after a finished scan, only
      under the folders scanned, and never under a root that can't be read.
- [x] LIB-7: schema v2 adds `books.edited`; bulk edit uses `update_books` and a
      rescan keeps the edited fields. `saveLibrary`/`replace_books` are gone.
- [x] Tests: generated WAV files in a temp tree, tagged with lofty itself:
      natural order, junk and WMA-only folders, unreadable files, cover choice,
      cancel, one-folder rescan, an unplugged root, edits across rescans.

**Exit criteria:** Point the app at a real audiobook folder on macOS; scan
completes, books appear with covers/durations, progress overlay behaves as
before.

---

## Phase 4 — Rust Audio Engine

**Goal:** Replace `reference/src/audio/AudioEngine.ts` (HTMLAudioElement +
Web Audio graph) with native playback. The UI keeps `src/audio/AudioEngine.ts`
as a thin handle that sends commands and listens for `player://` events.

**Decided 2026-12-18:** native Rust, not the webview's `<audio>` element. The
webview route (asset protocol + the old Web Audio EQ) stays the fallback if
native playback blocks progress.

- [x] Crates: `symphonia` 0.6 (MP3, AAC/M4A/M4B, ALAC, FLAC, Vorbis, WAV),
      `symphonia-adapter-libopus` (Opus; libopus is built in), `cpal` 0.18,
      `signalsmith-stretch`, `rtrb`. Not `rodio`: its symphonia version doesn't
      match the Opus adapter, and the app needs its own sample pipeline.
      Not `rubato`: the stretcher also handles the sample-rate change. Not
      `biquad`: the five peaking filters are a few lines (step 4b).
- [x] Pipeline (`src-tauri/src/audio/`): decode → match the device's channels
      → time-stretch by (device rate / file rate) / speed while transposing by
      file rate / device rate, so speed never changes pitch; skipped when the
      rates match at 1x → ring buffer → cpal callback.
- [x] A player thread owns the file, pipeline and device; commands arrive over
      a channel; `player://state` is sent every 250 ms while playing and on
      every change. Position comes from frames the device has played.
- [x] Step 4a: load, play, pause, seek, position and end of file for one file.
      `player_load` only accepts files inside a library folder.
- [x] Step 4b: speed, volume, 2x boost with a limiter, the 5-band EQ (B5).
      Speed changes drop the buffer and continue from the same position. EQ,
      volume, boost and the limiter run in the device callback
      (`audio/effects.rs`), so they apply at once; the player keeps them
      across files and before a device opens, which fixes B5.
- [x] Step 4c: whole books (gapless chapters, resume, saving, progress; B4).
      `player_open_book` opens a book where it was left; the player moves
      through the chapters itself (a missing file is skipped with an error)
      and stores the place and progress, from time listened, every 5 s, on
      pause, seek and chapter change, at the end and on quit. The three UI
      progress hooks are gone.
- [ ] Step 4d: B7, B8, collections, reopening the device when it changes.

**Exit criteria:** Full playback with seek, speed, volume, and working 5-band
EQ on macOS; resume-from-position works across restarts.

---

## Phase 5 — Feature Parity & Cleanup

**Goal:** Everything on the Phase 0 checklist works natively; Electron code is
gone from the dev path.

- [ ] Port remaining hooks one by one from `reference/src/hooks/`
      (`useBookProgress`, `useBookmarks`, `usePlaybackPosition`,
      `useProgressSync`, `useRootDirectories`) to the `src/api/` invoke layer;
      drop `window.electronAPI`, `preload.ts`, `electron.d.ts` as each lands.
- [ ] Replace `window.REACT_APP_NAVIGATE` escape hatch with idiomatic React
      Router usage (it existed for Electron main→renderer nav; Tauri doesn't
      need it).
- [ ] i18n: keep react-i18next (frontend concern, unaffected), or move strings
      into the now-empty translation map as a separate cleanup.
- [ ] Logging: `tracing` subscriber writing to app log dir; settings page reads
      it via a command (replaces `readit_logs` localStorage ring buffer).
- [ ] Media keys / system tray (if desired): `tauri-plugin-global-shortcut`,
      tray icon API.
- [ ] Keep `reference/` until Phases 7 and 8 are done; it is deleted in Phase 9.

**Exit criteria:** Parity checklist fully checked; `npm run tauri dev` is the
only dev workflow.

---

## Phase 6 — macOS Packaging & Release

**Goal:** an installable Apple Silicon build.

- [ ] `npm run tauri build` → `.app` + `.dmg` (arm64).
- [ ] Minimum system version, entitlements and hardened runtime.
- [ ] Library folders chosen through the native picker
      (`tauri-plugin-dialog`); check access survives a restart.
- [ ] App icon set generated with `tauri icon`.
- [ ] Optional: Developer ID signing and notarization.
- [ ] CI: macOS ARM runner that tests and builds the bundle.

**Exit criteria:** the `.dmg` installs and runs on Apple Silicon with the
macOS column in `SYNC.md` fully verified.

---

## Phase 7 — Debian/Ubuntu Catch-up

**Done on a Debian or Ubuntu machine, not from the Mac.**

- [ ] Install the Linux prerequisites Tauri documents for that release.
- [ ] Run the existing tests and the Phase 1 check, and record the results.
- [ ] Work through the Debian/Ubuntu list in `SYNC.md`, writing that OS's code
      and tests as each item comes up.
- [ ] Package a `.deb`, install it on a clean system, add a Linux CI job.

**Exit criteria:** the Debian/Ubuntu column in `SYNC.md` matches macOS.

---

## Phase 8 — Windows Catch-up

**Done on a Windows machine, not from the Mac.**

- [ ] Install the Windows prerequisites Tauri documents.
- [ ] Run the existing tests and the Phase 1 check, and record the results.
- [ ] Work through the Windows list in `SYNC.md`, writing that OS's code and
      tests as each item comes up.
- [ ] Package an installer, install it on a clean system, add a Windows CI job.

**Exit criteria:** the Windows column in `SYNC.md` matches macOS.

---

## Phase 9 — Post-Migration Hardening

- [ ] Delete `reference/` once all three platforms match.
- [ ] `cargo clippy`, `cargo fmt`, `cargo audit` in CI; `cargo deny` for
      license checks.
- [ ] Integration tests for scanner + persistence (`tempfile` fixtures).
- [ ] Crash reporting / panic hook writing to the log dir.
- [ ] Auto-updates: `tauri-plugin-updater` (all platforms).
- [ ] Write a new root `README.md` (the Electron one lives in
      `reference/README.md` until then) and update `AGENTS.md` for the new
      architecture.

---

## Risk Register

| Risk | Mitigation |
|------|-----------|
| Native audio engine (seek/EQ/gapless) is the hardest piece | Phase 4 escape hatch: keep `<audio>` + `asset://` until the Rust engine proves out |
| M4B/chapter metadata differences between `music-metadata` and `lofty` | Fixture-test scanner against the real library early in Phase 3 |
| Each OS uses a different webview | Full UI pass on each OS at the start of its phase; results go in `SYNC.md` |
| Debian/Ubuntu and Windows drift far behind macOS | `SYNC.md` updated in every feature commit, so the gap is always visible |
| Data loss during localStorage→SQLite migration | One-time importer keeps originals untouched; additive schema migrations only |
| Scope creep (new UI, new features) | Strict parity-first rule until Phase 9, except the Electron bugs listed in the appendix |

## Appendix — Phase 0 Inventory

Taken from the code in `reference/src/`. Behavior was read, not exercised in
the running Electron app.

### Feature parity

**Working**: port as is. **Partial**: works with a defect. **UI only**: the
control exists but does nothing. IDs are shared with `SYNC.md` and `TODO.md`.

| ID | Feature | Electron state | Notes |
|----|---------|----------------|-------|
| UI-1 | Window, seven routes, sidebar | Working | 1200x800, minimum 900x600; `HashRouter` |
| UI-2 | Theme (light/system/dark), font size, sidebar state | Working | Theme is applied by `ThemeToggle`, which only Home and Settings show; Home is always the first page |
| UI-3 | First-launch folder modal, scan overlay | Working | |
| UI-4 | Home search box, notifications panel | UI only | Search text is never used; the list is always empty |
| LIB-1 | Scan: find audio folders, read tags and durations | Working | Includes `.wma` (dropped in Tauri); narrator comes from the composer tag |
| LIB-2 | Covers: image in folder, else embedded art | Working | Writes `.cover_embedded.*` into the user's audiobook folder |
| LIB-3 | Scan progress and cancel | Partial | B1 |
| LIB-4 | Add or remove folders | Partial | B2 |
| LIB-5 | Library views (grid, list, folder), filters, sort | Working | |
| LIB-6 | Likes | Partial | B3 |
| LIB-7 | Bulk edit (author, genre, year, narrator) | Partial | A rescan replaces the edits with file tags |
| PLAY-1 | Play, pause, seek, skip, speed, volume boost | Working | Boost is 2x gain |
| PLAY-2 | Keyboard: Space, Left, Right | Partial | B8 |
| PLAY-3 | Chapter auto-advance and book progress | Partial | B4 |
| PLAY-4 | Resume position | Partial | One slot for the whole app, not one per book |
| PLAY-5 | Sleep timer (player) | Working | |
| PLAY-6 | 5-band EQ (Settings page) | Partial | B5; 60/250/1000/4000/16000 Hz, Q 1.4 |
| PLAY-7 | EQ menu in the player | UI only | Never reaches the audio engine |
| PLAY-8 | Queue, next and previous | Partial | B7 |
| DATA-1 | Bookmarks in the player | Working | 5-second auto-save with note |
| DATA-2 | Bookmarks page | UI only | B6 |
| DATA-3 | Collections | Partial | Memory only, lost when leaving the page; "Play Collection" only opens it |
| DATA-4 | Preferences in `atomic_settings` | UI only | All 18 are saved, none is read outside the Settings page |
| DATA-5 | Log viewer | Partial | Only three startup lines are ever logged |

### Electron bugs to fix while porting

- **B1** Cancelling a scan, or rescanning one folder, overwrites `library.json`
  with only the books found in that run.
- **B2** Removing `/Books` also removes books under `/Books2`, because it
  compares path text rather than folders.
- **B3** A like isn't saved when you click it. Opening Settings reloads the
  library from disk and drops any unsaved likes.
- **B4** A book opened for the first time gets no progress entry, so it doesn't
  advance to the next chapter or record progress. Books that do get an entry
  are given 1 total chapter and start at the second file.
- **B5** Saved EQ bands are skipped until the first play creates the filters,
  and nothing applies them afterwards until a band is changed or the hook
  remounts.
- **B6** The Bookmarks page never loads the saved bookmarks.
- **B7** Next or Previous with an empty queue selects no track, which crashes
  the page.
- **B8** While the player is open, Space is swallowed in text fields too.

### IPC surface

| Channel | `electronAPI` method | Rust phase |
|---------|----------------------|------------|
| `dialog:openDirectory` | `selectDirectory` | 2 |
| `scanner:start` | `startScan` | 3 |
| `scanner:cancel` | `cancelScan` | 3 |
| `library:load` | `loadLibrary` | 2 |
| `library:save` | `saveLibrary` | 2 |
| `library:removeByDirectory` | `removeBooksByDirectory` | 2 |
| `directories:load` | `loadDirectories` | 2 |
| `directories:save` | `saveDirectories` | 2 |

Events to the UI: `scanner:progress`, `scanner:book-found`, `scanner:complete`,
`scanner:error` (`onScanProgress`, `onBookFound`, `onScanComplete`,
`onScanError`).

Custom protocols: `audiobook-cover://` (images) and `audiobook-file://` (audio,
with Range requests).

### Persisted data

Files in Electron's `userData` folder: `library.json`, `root_directories.json`.

| `localStorage` key | Holds |
|--------------------|-------|
| `atomic_settings` | 18 preferences |
| `atomic_font_size` | `sm`, `md` or `lg` |
| `themeMode` | `light`, `dark` or `system` |
| `atomic_sidebar_collapsed` | `true` or `false` |
| `library_view_mode` | `grid`, `list` or `folder` |
| `audiobook_bookmarks` | Bookmark list |
| `audiobook_progress` | Progress and chapter per book |
| `audiobook_playback_position` | Last position, one book only |
| `readit-eq-bands` | Five gains in dB |
| `readit-eq-presets` | Custom EQ presets |
| `readit-eq-active` | Active preset id |
| `readit_logs` | Last 500 log entries |

### Building the reference

`reference/` is there to read and improve on. It doesn't need to run, and its
bugs are not behavior to preserve. For the record:

Checked 2026-12-17 on macOS arm64 with Node 26.15 and npm 11.21, in a copy
outside the repo so `reference/` stayed untouched:

- `npm ci` fails: the lockfile lacks `encoding` and `iconv-lite`. `npm install`
  works but rewrites `package-lock.json`, so run it in a copy.
- `npm run package` compiles the main and renderer bundles and exits 0, but
  stops at "Finalizing package" and writes no `out/` folder. Cause unknown; an
  older Node LTS is the first thing to try.
- `npm start` was not tried.
