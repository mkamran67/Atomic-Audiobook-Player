# Platform Sync

Tracks which OS is behind and what each one has so far. macOS leads; Debian/Ubuntu
and Windows catch up when we work on those machines. The work itself is in
`TODO.md`. Feature IDs and their Electron behavior are in the appendix of
`MIGRATION.md`.

## Rules

1. Only write code and tests for the OS you are on. Don't guess how another OS
   behaves; add a question to its catch-up list.
2. Every commit that changes a feature updates this file and `TODO.md`.
3. **Verified** means it was run on that OS. Code that merely should work there
   stays at **Not started** until someone runs it.
4. When shared code changes after another OS verified it, set that OS back to
   **Recheck**.

Statuses: Not started, Stubbed (UI shows, backend missing), Implemented (written
on that OS, not fully checked), Verified, Recheck.

## Where each OS stands

| OS | State | Last synced |
|----|-------|-------------|
| macOS (Apple Silicon) | Lead | Phase 1 scaffold, 2026-12-17 |
| Debian/Ubuntu | Behind | Never |
| Windows | Behind | Never |

The commit for a row is the one that last changed it: `git blame SYNC.md`. To see
what an OS is missing, run `git log <that commit>..HEAD`.

## Features

| ID | Feature | macOS | Debian/Ubuntu | Windows |
|----|---------|-------|---------------|---------|
| UI-1 | Window, routes, sidebar | Verified | Not started | Not started |
| UI-2 | Theme, font size, sidebar state | Implemented | Not started | Not started |
| UI-3 | First-launch modal, scan overlay | Stubbed | Not started | Not started |
| UI-4 | Home search, notifications | Stubbed | Not started | Not started |
| LIB-1 | Scan folders, tags, durations | Implemented | Not started | Not started |
| LIB-2 | Covers | Implemented | Not started | Not started |
| LIB-3 | Scan progress and cancel | Implemented | Not started | Not started |
| LIB-4 | Add or remove folders | Implemented | Not started | Not started |
| LIB-5 | Views, filters, sort | Stubbed | Not started | Not started |
| LIB-6 | Likes | Implemented | Not started | Not started |
| LIB-7 | Bulk edit | Implemented | Not started | Not started |
| PLAY-1 | Play, seek, skip, speed, volume | Implemented | Not started | Not started |
| PLAY-2 | Keyboard shortcuts | Stubbed | Not started | Not started |
| PLAY-3 | Auto-advance and progress | Implemented | Not started | Not started |
| PLAY-4 | Resume position | Implemented | Not started | Not started |
| PLAY-5 | Sleep timer | Stubbed | Not started | Not started |
| PLAY-6 | 5-band EQ | Implemented | Not started | Not started |
| PLAY-7 | EQ menu in the player | Stubbed | Not started | Not started |
| PLAY-8 | Queue, next and previous | Stubbed | Not started | Not started |
| DATA-1 | Bookmarks in the player | Implemented | Not started | Not started |
| DATA-2 | Bookmarks page | Implemented | Not started | Not started |
| DATA-3 | Collections | Implemented | Not started | Not started |
| DATA-4 | Preferences | Implemented | Not started | Not started |
| DATA-5 | Log viewer | Stubbed | Not started | Not started |
| PKG-1 | Installable package | Not started | Not started | Not started |

macOS notes:

- UI-1 and the theme switch were checked in the Tauri window (`npm run tauri dev`)
  on an empty library. Font size and collapsed sidebar are ported but not checked.
- Stubbed rows have their Electron screens, but no backend yet. Audio still
  points at Electron's `audiobook-file://`.
- Phase 2: the library and folder list live in SQLite at
  `~/Library/Application Support/atomic-audiobook-player/library.db`. Rust tests
  (`cd src-tauri && cargo test`) cover the schema, the B2 folder match and the
  Electron import. The import was tested only with fixture files: this Mac has
  no Electron data folder.
- Settings (UI-2, DATA-4, EQ bands and presets for PLAY-6) are in the
  `settings` table, one JSON value per key; `src/api/prefs.ts` loads them all
  before the first render. The theme is now applied at startup, not only when
  Home or Settings shows `ThemeToggle`. Values saved by the Electron app or the
  Phase 1 build in `localStorage` are not carried over. Not yet checked in the
  window. DATA-4 preferences are saved but still not read outside Settings.
- UI-3: the scan overlay now hides whenever no scan is running. It used to stay
  up for good if a scan ended at once (the Phase 3 stub) or never started.
- LIB-6, PLAY-4: likes, book progress and a resume position per book are
  saved through their own commands (`src-tauri/src/progress.rs`); progress no
  longer rewrites the whole library. Covered by `cargo test` only: the database
  here has no books, and resume needs audio (Phase 4). Not checked in the window.
- DATA-1, DATA-2, DATA-3: bookmarks and collections are in SQLite
  (`src-tauri/src/bookmarks.rs`, `collections.rs`). The Bookmarks page now
  shows saved bookmarks (B6) and collections survive leaving the page. Removing
  a book removes its bookmarks and collection entries. Bookmarks saved in
  `localStorage` before this are not carried over. Covered by `cargo test`
  only; not checked in the window. "Play Collection" still only opens it, and
  the player keeps its own unsaved queue collections (`AudioPlayer.tsx`).
- Phase 3 (LIB-1, LIB-2, LIB-3, LIB-7): the Rust scanner (`src-tauri/src/scanner.rs`)
  is covered by `cargo test` on WAV files it generates and tags. The app
  starts with it, but no real audiobook folder has been scanned in the window
  yet, so MP3/M4B tags (including ID3v2.3 years), real covers, the overlay and
  cancel are not verified. WMA is no longer supported. Embedded covers live in
  `~/Library/Caches/atomic-audiobook-player/covers`.
- Phase 4a (PLAY-1, partly): playback is native (`src-tauri/src/audio/`).
  `cargo test` covers decoding, seeking, channel and rate conversion and
  pitch at 1.5x on generated files; `cargo test -- --ignored
  player_on_the_real_device` plays a silent file through CoreAudio (play,
  pause, seek, end). Not yet heard in the window on real books.
- Phase 4b (PLAY-1 speed and boost, PLAY-6): `cargo test` covers each EQ
  band's gain at its centre (±6 dB), flat settings leaving samples untouched,
  the limiter holding boost plus +12 dB under 0.98, the volume ramp, and a
  speed change mid-stream keeping pitch. The device test also checks that
  position moves at 2x. Not yet heard in the window.
- Phase 4c (PLAY-1, PLAY-3, PLAY-4): the player owns the whole book.
  `cargo test` runs the player thread against a stand-in device: two
  chapters join sample for sample, a missing chapter is skipped, resume,
  chapter moves, pause and the end store the right place and progress, and
  only files inside library folders open. The app starts with the new quit
  hook, but saving on quit and the chapter join on real books are not checked
  in the window yet.

## Catch-up lists

Work through these on the machine itself, then record the result above.

### Debian/Ubuntu

- [ ] Which release are we developing on, and which prerequisites does it need?
- [ ] Phase 1 check: `npm install`, `npm run build`, `cargo check`, then
      `npm run tauri dev`. Does the window open and every route render?
- [ ] Do the theme switch, styled scrollbars, fonts and icons look right?
- [ ] Where does `dirs::data_dir()` put `library.db`, and does `cargo test` pass?
- [ ] Where did the Electron app keep `library.json`? The import looks in
      `dirs::config_dir()` under `Atomic Audiobook Player` and
      `atomic-audiobook-player`; check that matches.
- [ ] Does the folder picker open, and are paths with spaces or non-ASCII
      characters stored correctly?
- [ ] Phase 3: does `cargo test` pass, where does `dirs::cache_dir()` put the
      covers, and do covers show through the asset protocol?
- [ ] Phase 4: do libopus and signalsmith-stretch (C and C++) build? Which cpal
      host is used (ALSA, PulseAudio, PipeWire), and is its default format f32?
      `Output::open` refuses anything else. Run the `--ignored` device test.
- [ ] Phase 4b: EQ and the limiter run in the cpal callback. Are callback
      buffers small and regular enough there that changes still apply at once
      and nothing underruns?
- [ ] Phase 4c: does quitting (window close, Ctrl+Q, logout) reach
      `RunEvent::ExitRequested`/`Exit`, so the place is saved?

### Windows

- [ ] Which Windows version are we developing on, and which prerequisites does it need?
- [ ] Phase 1 check: `npm install`, `npm run build`, `cargo check`, then
      `npm run tauri dev`. Does the window open and every route render?
- [ ] Do the theme switch, styled scrollbars, fonts and icons look right?
- [ ] Where does `dirs::data_dir()` put `library.db`, and does `cargo test` pass?
      The B2 path tests use `/` paths; do they need Windows cases?
- [ ] Where did the Electron app keep `library.json`? The import looks in
      `dirs::config_dir()` under `Atomic Audiobook Player` and
      `atomic-audiobook-player`; check that matches.
- [ ] Does the folder picker open, and are drive letters and UNC paths compared
      correctly when a folder is removed?
- [ ] Phase 3: `forUi` in `src/api/index.ts` only converts covers that start
      with `/`. Do `C:\` and UNC cover paths need converting, and does the asset
      scope accept them? Do book ids match Electron's (it hashed the path with
      backslashes)?
- [ ] Phase 4: do libopus and signalsmith-stretch build with MSVC? Is the
      WASAPI default format f32 (`Output::open` refuses anything else)? Run the
      `--ignored` device test.
- [ ] Phase 4b: EQ and the limiter run in the cpal callback. Do WASAPI's
      callback buffer sizes keep changes immediate and free of underruns?
- [ ] Phase 4c: does quitting (window close, Alt+F4, sign-out) reach
      `RunEvent::ExitRequested`/`Exit`, so the place is saved?

## Switching to another OS

1. Read that OS's row and catch-up list.
2. Install the prerequisites and run the existing tests. Record failures as
   catch-up items before fixing them.
3. Work through the list, writing that OS's code and tests as you go.
4. Update the statuses and the "Last synced" row in the same commit.
