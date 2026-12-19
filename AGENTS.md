# Atomic Audiobook Player — Agent Guide

## Migration in Progress: Read First

The app is moving from Electron to **Tauri v2 (Rust + React)**.

- `MIGRATION.md`: the plan, the feature inventory and known Electron bugs.
- `TODO.md`: the work, by phase.
- `SYNC.md`: what each OS has implemented and verified, and what it owes.
- `reference/`: the frozen Electron app. Read it, never edit it. It is a
  starting point to improve on: don't spend time making it run, and don't copy
  its bugs.

Rules:

1. Every commit that changes a feature updates `TODO.md` and `SYNC.md`.
2. Write code and tests only for the OS you are running on. macOS leads. Don't
   guess how Windows or Debian/Ubuntu behave; add a question to that OS's
   catch-up list in `SYNC.md`.
3. Mark something verified only after running it on that OS.
4. Work on `master`; don't create a migration branch.

### The Tauri app (repo root)

```bash
npm install
npm run tauri dev                  # run the app
npm run build                      # typecheck and build the UI
cd src-tauri && cargo check        # compile-check the Rust side
cd src-tauri && cargo test         # Rust unit tests (database, paths, import)
```

- `src/`: React UI, copied from `reference/src/` and served by Vite.
- `src/api/`: the only way the UI reaches the backend. Currently stubs.
- `src-tauri/`: the Rust backend, window and bundle settings.

Everything below describes the Electron app in `reference/`.

## Project Overview

Desktop audiobook player built with **Electron + React 19 + TypeScript**. Manages local audiobook libraries with metadata extraction, playback with 5-band EQ, bookmarks, collections, and progress tracking.

## Essential Commands

```bash
cd reference
npm install          # install dependencies
npm start            # run in dev mode (Electron Forge + Webpack)
npm run package      # package the app (no installer)
npm run make         # create platform installers (DEB, RPM, ZIP, Squirrel)
```

No test suite, no lint script, no typecheck script currently configured.

## Architecture

This is an **Electron multi-process** app built with Electron Forge + Webpack:

### Process Model

| Process | Entry | Role |
|---------|-------|------|
| **Main** | `reference/src/index.ts` | BrowserWindow, IPC handlers, custom protocol handlers (`audiobook-cover://`, `audiobook-file://`) |
| **Renderer** | `reference/src/renderer.ts` → `reference/src/main.tsx` | React app with Redux, React Router, Tailwind CSS |
| **Preload** | `reference/src/preload.ts` | Secure IPC bridge via `contextBridge.exposeInMainWorld('electronAPI', ...)` |
| **Utility** | `reference/src/scanner/worker.ts` | Background `utilityProcess` for directory scanning and music-metadata extraction |

### Data Flow

```
Renderer (React)
  ↕ IPC (via window.electronAPI, defined in preload.ts + electron.d.ts)
Main Process (src/index.ts)
  ↕ utilityProcess.postMessage / parentPort.postMessage
Scanner Worker (src/scanner/worker.ts)
```

**Custom protocols**: The app serves local media files through two custom protocols registered in the main process — `audiobook-cover://` for images and `audiobook-file://` for audio. These are the actual `src` values used by the HTML audio player. The file protocol handler supports HTTP Range requests for seeking.

### State Management

Three Redux Toolkit slices in `reference/src/store/`:

- **`librarySlice`** — `LibraryBook[]` plus loaded status. Actions: `setBooks`, `addBook`, `toggleLike`, `updateBookProgress`, `updateBookStatus`, `bulkUpdateBooks`, `removeBooksByDirectory`
- **`playerSlice`** — current Track, playlist queue, play state, player panel collapsed state
- **`scannerSlice`** — scan progress, current directory, errors

Additionally, **`localStorage`** is used directly (not through Redux) for:
- Settings (`reference/src/contexts/SettingsContext.tsx`, key: `atomic_settings`)
- Font size (`reference/src/contexts/FontSizeContext.tsx`, key: `atomic_font_size`)
- Sidebar collapsed state (key: `atomic_sidebar_collapsed`)
- Bookmarks (key: `audiobook_bookmarks`)
- Per-book progress (key: `audiobook_progress`)
- Playback position resume (key: `audiobook_playback_position`)
- EQ bands, custom presets and active preset (keys: `readit-eq-bands`, `readit-eq-presets`, `readit-eq-active`)
- Theme (key: `themeMode`)
- In-app logs (key: `readit_logs`)
- Library view mode preference (key: `library_view_mode`)

### Directory Structure Key Points

```
reference/src/
├── index.ts              # Main process entry — sets up window, IPC, custom protocols
├── main.tsx              # React renderer entry — Redux Provider, i18n, context providers
├── preload.ts            # contextBridge — exposes all electronAPI methods
├── App.tsx               # Root: providers wrapping, first-launch modal, scan progress overlay
├── audio/AudioEngine.ts  # Singleton wrapping HTMLAudioElement + Web Audio API 5-band EQ graph
├── scanner/
│   ├── manager.ts        # Main-process: spawns utilityProcess, bridges scanner ↔ renderer IPC
│   └── worker.ts         # Utility process: recursive directory walk, music-metadata extraction
├── store/                # Redux slices (library, player, scanner)
├── hooks/                # Custom hooks (useAudioEngine, useScanLibrary, useBookProgress, etc.)
├── contexts/             # SettingsProvider, FontSizeProvider
├── components/
│   ├── base/             # Reusable: CoverImage, ThemeToggle, Toast
│   └── feature/          # AudioPlayer, Sidebar, BookCard, RootDirectoryModal
├── pages/                # Route pages (home, library, settings, bookmarks, collections, bulk-edit)
├── router/               # Route config + AppRoutes component
├── types/                # TypeScript interfaces + ElectronAPI declaration
├── i18n/                 # i18next setup (currently empty translation map)
└── utils/                # logger (localStorage-based), placeholder (SVG cover/avatar generator)
```

## Key Patterns & Gotchas

### Audio Engine

The `AudioEngine` is a **singleton** (`getAudioEngine()`). It lazily initializes a Web Audio graph (AudioContext → MediaElementSource → 5 BiquadFilter peaking nodes → GainNode → destination). The `initAudioGraph()` runs on first `play()` — this matters because browsers require user gesture for AudioContext creation, and the AudioContext may start in `suspended` state.

Audio tracks are loaded via custom protocol: `audiobook-file://${encodeURIComponent(filePath)}`.

### Scanner Process

The scanner runs in a **separate utility process** (Electron's `utilityProcess`), not a web worker. Communication uses `process.parentPort.postMessage()` (utility side) and `utilityProcess.on('message', ...)` (main side). The main process then forwards messages to the renderer via `win.webContents.send()`.

The `music-metadata` library is **externalized** in the webpack main config (`externals: { 'music-metadata': 'commonjs music-metadata' }`) and dynamically imported in the worker with `await import('music-metadata')` since it's an ESM module.

The scanner has two phases:
1. **Discovery**: Recursively walk root directories to find "leaf" directories containing audio files
2. **Processing**: For each leaf directory, parse metadata from the first audio file (for book-level info), then parse each file individually for chapter durations

### Library Persistence

Library data is stored as **JSON files** in Electron's `userData` directory:
- `library.json` — the full book library
- `root_directories.json` — user's configured scan directories

These are managed in `reference/src/scanner/manager.ts` (main process). The renderer syncs progress updates back to disk via `useProgressSync` (every 30s while playing, on pause, and on beforeunload).

### React Router

Uses **HashRouter** (not BrowserRouter) — all routes are hash-based. Navigation between sidebar tabs is done through `useNavigate()` and a global `window.REACT_APP_NAVIGATE` escape hatch exposed in `reference/src/router/index.ts`.

Routes: `/`, `/library`, `/settings`, `/bookmarks`, `/collections`, `/bulk-edit`, `*` (404).

### Styling

**Tailwind CSS v3** with class-based dark mode (`darkMode: 'class'`). The `ThemeToggle` component adds/removes `dark` class on `<html>`. The choice is stored in localStorage (key: `themeMode`) and defaults to the `prefers-color-scheme` media query.

Two custom scrollbar utility classes: `scrollbar-hide` (no scrollbar) and `scrollbar-styled` (thin purple scrollbar).

### TypeScript

`tsconfig.json` has `strict: false` and `noImplicitAny: false`. The config targets ES6 with CommonJS modules. Path aliases are NOT configured — imports use relative paths.

### i18n

Set up with i18next + react-i18next + browser language detector, but the translation message map in `reference/src/i18n/local/index.ts` is currently **empty**. All UI strings are hardcoded in English.

### Webpack

- **Main process**: Two entry points (`index.ts` for main, `worker.ts` for scanner utility process)
- **Renderer**: Single entry (`renderer.ts` → `main.tsx`) with `index.html` template
- `ts-loader` with `transpileOnly: true` for speed; type checking via `fork-ts-checker-webpack-plugin`
- CSS pipeline: PostCSS → Tailwind → autoprefixer

### Electron Forge

- Makes: DEB, RPM, ZIP (darwin only), Squirrel (Windows)
- ASAR packaging enabled
- Fuses: RunAsNode disabled, cookie encryption enabled, embedded ASAR integrity validation

## Naming Conventions

- React components: PascalCase files in PascalCase directories under `pages/` or `components/`
- Pages export as default, with `page.tsx` as the entry file
- Hooks: `use*` prefix, one hook per file in `reference/src/hooks/`
- Redux slices: `*Slice.ts` with `createSlice`, reducers exported individually
- Types: interfaces in `reference/src/types/`, one domain per file
- Reusable UI: `reference/src/components/base/`, feature-level: `reference/src/components/feature/`
- CSS: Tailwind utility classes exclusively; no separate CSS modules or styled-components
