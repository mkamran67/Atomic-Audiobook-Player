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
| LIB-1 | Scan folders, tags, durations | Stubbed | Not started | Not started |
| LIB-2 | Covers | Stubbed | Not started | Not started |
| LIB-3 | Scan progress and cancel | Stubbed | Not started | Not started |
| LIB-4 | Add or remove folders | Stubbed | Not started | Not started |
| LIB-5 | Views, filters, sort | Stubbed | Not started | Not started |
| LIB-6 | Likes | Stubbed | Not started | Not started |
| LIB-7 | Bulk edit | Stubbed | Not started | Not started |
| PLAY-1 | Play, seek, skip, speed, volume | Stubbed | Not started | Not started |
| PLAY-2 | Keyboard shortcuts | Stubbed | Not started | Not started |
| PLAY-3 | Auto-advance and progress | Stubbed | Not started | Not started |
| PLAY-4 | Resume position | Stubbed | Not started | Not started |
| PLAY-5 | Sleep timer | Stubbed | Not started | Not started |
| PLAY-6 | 5-band EQ | Stubbed | Not started | Not started |
| PLAY-7 | EQ menu in the player | Stubbed | Not started | Not started |
| PLAY-8 | Queue, next and previous | Stubbed | Not started | Not started |
| DATA-1 | Bookmarks in the player | Stubbed | Not started | Not started |
| DATA-2 | Bookmarks page | Stubbed | Not started | Not started |
| DATA-3 | Collections | Stubbed | Not started | Not started |
| DATA-4 | Preferences | Stubbed | Not started | Not started |
| DATA-5 | Log viewer | Stubbed | Not started | Not started |
| PKG-1 | Installable package | Not started | Not started | Not started |

macOS notes:

- UI-1 and the theme switch were checked in the Tauri window (`npm run tauri dev`)
  on an empty library. Font size and collapsed sidebar are ported but not checked.
- Stubbed rows have their Electron screens, but `src/api/` returns nothing and
  saves nothing. Audio still points at Electron's `audiobook-file://`.

## Catch-up lists

Work through these on the machine itself, then record the result above.

### Debian/Ubuntu

- [ ] Which release are we developing on, and which prerequisites does it need?
- [ ] Phase 1 check: `npm install`, `npm run build`, `cargo check`, then
      `npm run tauri dev`. Does the window open and every route render?
- [ ] Do the theme switch, styled scrollbars, fonts and icons look right?

### Windows

- [ ] Which Windows version are we developing on, and which prerequisites does it need?
- [ ] Phase 1 check: `npm install`, `npm run build`, `cargo check`, then
      `npm run tauri dev`. Does the window open and every route render?
- [ ] Do the theme switch, styled scrollbars, fonts and icons look right?

## Switching to another OS

1. Read that OS's row and catch-up list.
2. Install the prerequisites and run the existing tests. Record failures as
   catch-up items before fixing them.
3. Work through the list, writing that OS's code and tests as you go.
4. Update the statuses and the "Last synced" row in the same commit.
