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
| macOS (Apple Silicon) | Lead | Phase 0 inventory, 2026-12-17. No app code yet |
| Debian/Ubuntu | Behind | Never |
| Windows | Behind | Never |

The commit for a row is the one that last changed it: `git blame SYNC.md`. To see
what an OS is missing, run `git log <that commit>..HEAD`.

## Features

| ID | Feature | macOS | Debian/Ubuntu | Windows |
|----|---------|-------|---------------|---------|
| UI-1 | Window, routes, sidebar | Not started | Not started | Not started |
| UI-2 | Theme, font size, sidebar state | Not started | Not started | Not started |
| UI-3 | First-launch modal, scan overlay | Not started | Not started | Not started |
| UI-4 | Home search, notifications | Not started | Not started | Not started |
| LIB-1 | Scan folders, tags, durations | Not started | Not started | Not started |
| LIB-2 | Covers | Not started | Not started | Not started |
| LIB-3 | Scan progress and cancel | Not started | Not started | Not started |
| LIB-4 | Add or remove folders | Not started | Not started | Not started |
| LIB-5 | Views, filters, sort | Not started | Not started | Not started |
| LIB-6 | Likes | Not started | Not started | Not started |
| LIB-7 | Bulk edit | Not started | Not started | Not started |
| PLAY-1 | Play, seek, skip, speed, volume | Not started | Not started | Not started |
| PLAY-2 | Keyboard shortcuts | Not started | Not started | Not started |
| PLAY-3 | Auto-advance and progress | Not started | Not started | Not started |
| PLAY-4 | Resume position | Not started | Not started | Not started |
| PLAY-5 | Sleep timer | Not started | Not started | Not started |
| PLAY-6 | 5-band EQ | Not started | Not started | Not started |
| PLAY-7 | EQ menu in the player | Not started | Not started | Not started |
| PLAY-8 | Queue, next and previous | Not started | Not started | Not started |
| DATA-1 | Bookmarks in the player | Not started | Not started | Not started |
| DATA-2 | Bookmarks page | Not started | Not started | Not started |
| DATA-3 | Collections | Not started | Not started | Not started |
| DATA-4 | Preferences | Not started | Not started | Not started |
| DATA-5 | Log viewer | Not started | Not started | Not started |
| PKG-1 | Installable package | Not started | Not started | Not started |

## Catch-up lists

Work through these on the machine itself, then record the result above.

### Debian/Ubuntu

- [ ] Which release are we developing on, and which prerequisites does it need?

### Windows

- [ ] Which Windows version are we developing on, and which prerequisites does it need?

## Switching to another OS

1. Read that OS's row and catch-up list.
2. Install the prerequisites and run the existing tests. Record failures as
   catch-up items before fixing them.
3. Work through the list, writing that OS's code and tests as you go.
4. Update the statuses and the "Last synced" row in the same commit.
