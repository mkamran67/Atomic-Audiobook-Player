# Migration Plan: Electron → Rust (Tauri v2)

Migrate Atomic Audiobook Player from Electron + React + TypeScript to a native
Rust application using **Tauri v2**, targeting:

1. **Linux (primary dev target)** — Arch/CachyOS, `x86_64-unknown-linux-gnu`
2. **macOS (secondary target)** — Apple Silicon only, `aarch64-apple-darwin`
   (Intel Macs explicitly out of scope)

## Repository Layout

The repo uses a split layout for the duration of the migration:

- **`reference/`** — the frozen Electron app (React renderer, Electron main,
  scanner, webpack/Forge configs), moved here intact. It stays buildable
  (`cd reference && npm install && npm start`) and acts as the read-only
  source of truth for feature parity. Migration phases **port code from
  `reference/`** into the new app; `reference/` itself is never modified and
  is deleted in Phase 5 once parity is reached.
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
| Electron Forge packaging           | `tauri bundler` (AppImage/deb, .app/.dmg)       |

### Why not a pure-Rust UI (egui/iced/Dioxus)?

A native Rust UI would mean rewriting every page (home, library, settings,
bookmarks, collections, bulk-edit) and losing the Tailwind design system.
Tauri keeps the UI investment and still delivers a native binary (~10 MB vs
~200 MB Electron bundle) with Rust owning all backend logic. A pure-Rust UI
can be reconsidered later as a separate effort.

---

## Phase 0 — Inventory & Freeze

**Goal:** Document exactly what must be reproduced; stop new Electron features.

- [ ] Feature checklist from current app:
  - Library scanning (two-phase: discover leaf dirs → parse metadata + chapter durations)
  - Playback: play/pause/seek, resume position, per-book progress, 30s progress sync
  - 5-band parametric EQ (peaking biquads, persisted bands)
  - Bookmarks, collections, likes, bulk edit
  - Root directory management, remove-books-by-directory
  - Settings (theme, font size, sidebar state), in-app logs
- [ ] Catalog every IPC channel in `reference/src/preload.ts` /
      `reference/src/index.ts` → becomes the Tauri command/event API surface.
- [ ] Catalog every `localStorage` key (`atomic_settings`, `audiobook_bookmarks`,
      `audiobook_progress`, `readit-eq-bands`, etc.) → becomes SQLite schema rows
      or config file entries.
- [ ] Tag the last pre-migration commit; create a `tauri-migration` branch.
      The Electron app stays buildable from `reference/` until parity is
      reached.

**Exit criteria:** Written parity checklist (this doc's appendix) that QA can
be done against.

---

## Phase 1 — CachyOS Dev Environment & Tauri Scaffold

**Goal:** `cargo tauri dev` shows the existing React UI inside a Tauri window
on this CachyOS machine, with no functionality wired yet.

### System dependencies (CachyOS/Arch)

```bash
sudo pacman -S --needed \
  webkit2gtk-4.1 base-devel curl wget file \
  openssl appmenu-gtk-module libappindicator-gtk3 librsvg \
  gtk3 libsoup-3.0 javascriptcoregtk-4.1
```

### Rust toolchain

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup default stable
# Apple Silicon target for later (cross-checking types only; real mac builds on the MacBook):
rustup target add aarch64-apple-darwin
```

### Scaffold

- [ ] `npm create tauri-app` is **not** used directly; instead scaffold Tauri
      at the repo root (alongside `reference/`):
  - `cargo install tauri-cli --locked` (or use `npm i -D @tauri-apps/cli`)
  - `npm run tauri init` at the root → creates `src-tauri/` and a fresh Vite
    `src/` (separate from `reference/src/`)
- [ ] Replace the Webpack renderer with **Vite** (Tauri's default and far
      simpler): copy the renderer from `reference/src/` into the root `src/`
      (entry `reference/src/renderer.ts` → root `index.html` + `src/main.tsx`),
      port `reference/postcss.config.mjs` and `reference/tailwind.config.ts`
      as-is.
- [ ] Configure `src-tauri/tauri.conf.json`:
  - `identifier`: `com.atomic.audiobookplayer`
  - `frontendDist`: Vite build output
  - Window defaults matching the current Electron BrowserWindow (size, min
    size — see `reference/src/index.ts`)
- [ ] Verify: `npm run tauri dev` renders the React app (pages will be broken
      where they call `window.electronAPI` — expected at this stage).

**Linux-only note:** WebKitGTK differs subtly from Chromium. Check Tailwind
dark-mode class toggling and custom scrollbar CSS early.

**Exit criteria:** App window opens on CachyOS, router navigates, theme toggle
works, IPC calls fail gracefully (stubbed).

---

## Phase 2 — Rust Core: Persistence Layer

**Goal:** Replace all `localStorage` + JSON-file persistence with a Rust-owned
SQLite database, exposed via Tauri commands.

- [ ] Crates: `rusqlite` (with `bundled`), `serde`, `serde_json`, `dirs`,
      `thiserror`, `tokio`.
- [ ] DB location: `dirs::data_dir()/atomic-audiobook-player/library.db`
      (XDG on Linux, `~/Library/Application Support` on macOS — same code).
- [ ] Schema v1 tables:
  - `books` (from `LibraryBook`: id, title, author, narrator, cover path,
    directory, duration, progress, status, liked, timestamps)
  - `chapters` (per-file durations — currently recomputed every scan; cache them)
  - `bookmarks` (replaces `audiobook_bookmarks`)
  - `collections`, `collection_books`
  - `root_directories`
  - `settings` (key/value, replaces `atomic_settings`, `atomic_font_size`,
    `readit-eq-bands`, `library_view_mode`, sidebar state)
  - `playback_state` (replaces `audiobook_playback_position`, `audiobook_progress`)
  - `logs` (optional; or keep a rolling log file via `tracing` + `tracing-appender`)
- [ ] Migration command: one-time import that reads existing `library.json`,
      `root_directories.json`, and (via a JS-side export) `localStorage` keys,
      then writes them into SQLite.
- [ ] Tauri commands: `get_books`, `upsert_book`, `update_progress`,
      `toggle_like`, `get/set_setting`, `add/remove_root_directory`, etc.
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
`reference/src/scanner/manager.ts` with an async Rust scanner emitting Tauri
events.

- [ ] Crates: `walkdir` (recursive traversal), `lofty` (replaces
      `music-metadata`), `tokio` (task + cancellation), `image` (cover
      extraction/resize if desired).
- [ ] Reproduce the two-phase algorithm:
  1. **Discovery:** walk root directories, find leaf dirs containing audio
     files (`.mp3`, `.m4a`, `.m4b`, `.flac`, `.ogg`, `.opus`, `.wav`, `.aac`).
  2. **Processing:** parse first file for book-level metadata (title, author,
     album artist, embedded cover), then each file for chapter durations.
- [ ] Emit progress events to the frontend:
      `event.emit("scan://progress", { current, total, directory })` → replaces
      the `scannerSlice` IPC feed; port `reference/src/hooks/useScanLibrary.ts`
      to listen via `@tauri-apps/api/event.listen`.
- [ ] Cancellation: scan runs as a tokio task with a cancellation token;
      command `cancel_scan`.
- [ ] Covers: extract embedded art to a cache dir
      (`dirs::cache_dir()/.../covers/<book_id>.jpg`) instead of serving raw
      files through `audiobook-cover://`.
- [ ] Tests: unit-test the scanner against a fixture directory tree
      (`cargo test`), including malformed metadata and non-audio junk files.

**Exit criteria:** Point the app at a real audiobook folder on CachyOS; scan
completes, books appear with covers/durations, progress overlay behaves as
before.

---

## Phase 4 — Rust Audio Engine

**Goal:** Replace `reference/src/audio/AudioEngine.ts` (HTMLAudioElement +
Web Audio graph) with a native playback pipeline. This is the highest-risk
phase — plan extra time.

- [ ] Crates: `rodio` (high-level playback, seek, speed), backed by
      `symphonia` (decoding: mp3/aac/m4b/flac/ogg/opus/wav) and `cpal`
      (audio output). EQ: `biquad` crate, 5 peaking filters at the current
      center frequencies (see `reference/src/audio/AudioEngine.ts` for exact
      values).
- [ ] Architecture: dedicated audio thread owning a `cpal` output stream;
      commands (`play`, `pause`, `seek`, `set_volume`, `set_speed`,
      `set_eq_band`) sent over a channel — mirrors the current singleton
      `getAudioEngine()` pattern.
- [ ] Seeking: symphonia-based source supports sample-accurate seek; verify
      on long M4B files (the current custom protocol exists largely to support
      Range-request seeking — native file access removes that constraint).
- [ ] Position reporting: emit `player://position` events (~1 Hz while playing)
      to drive the progress bar and resume-position persistence.
- [ ] EQ: chain 5 biquad peaking filters in the sample pipeline; persist band
      gains via the Phase 2 `settings` table.
- [ ] Gapless chapter transitions (multi-file books): queue next file's decoder
      before the current one drains.
- [ ] Keep an **escape hatch**: if native playback blocks progress, temporarily
      keep the `<audio>` element fed by Tauri's `asset://` protocol and migrate
      playback last. Do not let this block Phases 2–3.

**Exit criteria:** Full playback with seek, speed, volume, and working 5-band
EQ on CachyOS; resume-from-position works across restarts.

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
- [ ] Delete the entire `reference/` directory (Electron main, preload,
      scanner, webpack configs, `forge.config.ts`, Electron deps) — parity is
      proven, the frozen copy is no longer needed.

**Exit criteria:** Parity checklist fully checked; `npm run tauri dev` is the
only dev workflow.

---

## Phase 6 — Linux Packaging & Release

**Goal:** Installable artifacts built on CachyOS.

- [ ] `npm run tauri build` → produces AppImage + `.deb` in
      `src-tauri/target/release/bundle/`.
- [ ] For Arch/CachyOS: write a `PKGBUILD` (build from source or repackage the
      AppImage); optionally publish to the AUR.
- [ ] CI (GitHub Actions): `ubuntu-latest` runner with webkit2gtk deps,
      `cargo build --release`, bundle, upload artifacts.
- [ ] App metadata: desktop entry, icon set (`.png` + `.icns` generated via
      `tauri icon`), AppStream metainfo for Linux stores.

**Exit criteria:** Fresh CachyOS install can install and run the app from the
packaged artifact.

---

## Phase 7 — macOS (Apple Silicon) Port

**Goal:** Same codebase running natively on a MacBook with Apple Silicon.
Development shifts to the MacBook for this phase. **No Intel support.**

- [ ] Prerequisites on the MacBook: Xcode CLT, rustup +
      `aarch64-apple-darwin` (default on ARM Macs), Node.
- [ ] Verify portability assumptions made earlier:
  - All paths via `dirs` crate (no hardcoded XDG paths)
  - No Linux-only crates; `cpal`/`symphonia`/`lofty` are already
    cross-platform — expect only cfg-gated edge cases
  - WebKit on macOS is WKWebView (not WebKitGTK) — re-test UI, especially
    custom scrollbars, backdrop filters, and font rendering
- [ ] `tauri.conf.json` macOS settings: minimum system version 12+
      (Apple Silicon baseline), `entitlements` (audio, file read for library
      dirs), hardened runtime.
- [ ] File access: macOS sandbox requires user-selected folders via native
      picker (`tauri-plugin-dialog`) — the root-directory flow should already
      use this; verify security-scoped bookmarks if sandboxing is enabled.
- [ ] `npm run tauri build` → `.app` + `.dmg` (arm64).
- [ ] Optional: Apple Developer signing + notarization (`tauri signer`,
      `notarytool`) for Gatekeeper-clean distribution.
- [ ] CI: add `macos-latest` (ARM) runner building the `aarch64` bundle.

**Exit criteria:** Signed (or ad-hoc) `.dmg` runs on Apple Silicon with full
feature parity.

---

## Phase 8 — Post-Migration Hardening

- [ ] `cargo clippy`, `cargo fmt`, `cargo audit` in CI; `cargo deny` for
      license checks.
- [ ] Integration tests for scanner + persistence (`tempfile` fixtures).
- [ ] Crash reporting / panic hook writing to the log dir.
- [ ] Auto-updates: `tauri-plugin-updater` (both platforms).
- [ ] Write a new root `README.md` (the Electron one lives in
      `reference/README.md` until Phase 5) and update `AGENTS.md` for the new
      architecture.

---

## Risk Register

| Risk | Mitigation |
|------|-----------|
| Native audio engine (seek/EQ/gapless) is the hardest piece | Phase 4 escape hatch: keep `<audio>` + `asset://` until the Rust engine proves out |
| M4B/chapter metadata differences between `music-metadata` and `lofty` | Fixture-test scanner against the real library early in Phase 3 |
| WebKitGTK rendering quirks on Linux | Smoke-test UI in Phase 1 before porting logic |
| WKWebView vs WebKitGTK divergence on macOS | Re-run full UI pass at start of Phase 7 |
| Data loss during localStorage→SQLite migration | One-time importer keeps originals untouched; additive schema migrations only |
| Scope creep (new UI, new features) | Strict parity-first rule until Phase 8 |

## Appendix — Parity Checklist (fill in during Phase 0)

- [ ] Scan root directories → books with metadata, covers, chapter durations
- [ ] Play/pause/seek/speed/volume
- [ ] Resume position; per-book progress; 30s sync; sync on pause/exit
- [ ] 5-band EQ with persisted gains
- [ ] Bookmarks CRUD
- [ ] Collections CRUD + bulk edit
- [ ] Likes; library view modes; remove by directory
- [ ] Settings: theme, font size, sidebar state
- [ ] In-app log viewer
- [ ] First-launch root-directory modal; scan progress overlay
