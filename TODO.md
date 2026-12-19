# Atomic Audiobook Player: TODO

[Project page in Notion](https://www.notion.so/9d18160df9668231870101bb172439c7)

Current OS: **macOS**. `MIGRATION.md` has the detail for each phase, `SYNC.md`
tracks where each OS stands. Update this file and `SYNC.md` in the same commit
as the work. Work stays on `master`.

## Phase 0: Inventory

- [x] Feature, IPC and storage inventory (`MIGRATION.md` appendix)
- [x] Create `SYNC.md`
- [x] Tag the last pre-migration commit as `electron-final`

## Phase 1: Tauri scaffold (macOS)

- [x] Vite + React 19 + Tailwind 3 at the root, `src-tauri/` for Rust
- [x] Copy the renderer from `reference/src/`
- [x] `src/api/` with stubs in place of `window.electronAPI`
- [x] Typecheck, `cargo check`, and every route checked in the Tauri window
- [ ] Check font size and collapsed sidebar in the Tauri window

## Phase 2: Persistence (macOS)

- [x] Decide what Electron data to import: `library.json` and `root_directories.json` only
- [x] SQLite schema v1, migrations and the one-time Electron import (`cargo test`)
- [x] Commands for the library and folders; native folder picker
- [x] Fix B2 (folder removal compares whole folders, in Rust and the UI)
- [ ] Check in the window: add and remove folders, restart, folders survive
- [x] Settings in SQLite: preferences, theme, font size, sidebar, library view, EQ bands and presets
- [ ] Check in the window: change each setting, restart, it survives
- [x] Commands for likes, progress and playback state (B3, PLAY-4)
- [ ] Check in the window: like a book, restart, the like survives
- [x] Commands for bookmarks (B6) and collections (DATA-3)
- [ ] Check in the window: add a bookmark and a collection, restart, both survive
- [ ] Logs stay in `localStorage` until Phase 5 moves them to `tracing`

## Phase 3: Scanner (macOS)

- [x] Rust scanner with progress, cancel and covers (`cargo test` on generated files)
- [x] Fix B1 (scan wipes other books); keep bulk edits across rescans (LIB-7)
- [ ] Check in the window on a real audiobook folder: books, covers, durations, progress, cancel, restart

## Phase 4: Audio (macOS)

- [x] 4a: Rust player for one file: load, play, pause, seek, position, end (`cargo test`, incl. `--ignored` on the device)
- [ ] 4a: listen in the window to MP3 and M4B files; seek in a long M4B
- [x] 4b: speed (pitch kept), volume, boost with a limiter, 5-band EQ; fix B5 (EQ on first play) (`cargo test`, incl. `--ignored` on the device)
- [ ] 4b: listen in the window: speed changes, boost, each EQ band, EQ saved before the first play
- [ ] Settings' default speed and "loudness EQ" are never applied (nor in Electron): apply or remove them
- [x] 4c: whole books: gapless chapters, resume, saving and progress in Rust; fix B4; delete `usePlaybackPosition`, `useProgressSync` and the `useBookProgress` map (`cargo test` with a stand-in device)
- [ ] 4c: in the window on a real book: no gap between chapters, resume after quitting, progress on Home and in the Library
- [ ] 4d: fix B7 (empty queue), B8 (Space in text fields); "Play Collection" queues its books; save the player's queue collections (PLAY-8, DATA-3); reopen the device when it changes

## Phase 5 and 6: Parity, then macOS package

- [ ] Every macOS row in `SYNC.md` verified
- [ ] Decide what to do with the UI-only features (UI-4, PLAY-7, DATA-4)
- [ ] Set a content security policy in `tauri.conf.json` (none yet)
- [ ] Upgrade i18next past its moderate advisory (GHSA-6jcc-5g8w-32mx; major version bump)
- [ ] Replace the default Tauri icon, then `.dmg` for Apple Silicon

## Phase 7: Debian/Ubuntu catch-up (on that machine)

- [ ] Work through its list in `SYNC.md`

## Phase 8: Windows catch-up (on that machine)

- [ ] Work through its list in `SYNC.md`

## Phase 9: Hardening

- [ ] See `MIGRATION.md`; includes deleting `reference/`
