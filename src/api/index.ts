import { invoke } from '@tauri-apps/api/core';
import type { LibraryBook } from '../types/library';

type Unsubscribe = () => void;

/** Everything the UI asks of the Rust backend. Replaces Electron's `window.electronAPI`. */
export interface BackendApi {
  selectDirectory: () => Promise<string | null>;

  // Scanner
  startScan: (directories: string[]) => Promise<void>;
  cancelScan: () => Promise<void>;
  onScanProgress: (cb: (data: { percent: number; currentDir: string }) => void) => Unsubscribe;
  onBookFound: (cb: (book: LibraryBook) => void) => Unsubscribe;
  onScanComplete: (cb: (data: { totalBooks: number }) => void) => Unsubscribe;
  onScanError: (cb: (data: { message: string; path?: string }) => void) => Unsubscribe;

  // Library persistence
  loadLibrary: () => Promise<LibraryBook[]>;
  removeBooksByDirectory: (directory: string) => Promise<LibraryBook[]>;
  saveLibrary: (books: LibraryBook[]) => Promise<void>;

  // Directory persistence
  loadDirectories: () => Promise<string[]>;
  saveDirectories: (dirs: string[]) => Promise<void>;
}

// The scanner is still a stub until Phase 3 (see TODO.md).
const notReady = (method: string) =>
  console.warn(`[api] ${method} is not implemented in the Tauri app yet`);

const scanCompleteListeners = new Set<(data: { totalBooks: number }) => void>();

export const api: BackendApi = {
  selectDirectory: () => invoke<string | null>('select_directory'),

  startScan: async () => {
    notReady('startScan');
    // End the scan straight away, otherwise the scan overlay never closes
    scanCompleteListeners.forEach((cb) => cb({ totalBooks: 0 }));
  },
  cancelScan: async () => notReady('cancelScan'),
  onScanProgress: () => () => {},
  onBookFound: () => () => {},
  onScanComplete: (cb) => {
    scanCompleteListeners.add(cb);
    return () => { scanCompleteListeners.delete(cb); };
  },
  onScanError: () => () => {},

  loadLibrary: () => invoke<LibraryBook[]>('load_library'),
  removeBooksByDirectory: (directory) =>
    invoke<LibraryBook[]>('remove_books_by_directory', { directory }),
  saveLibrary: (books) => invoke<void>('save_library', { books }),

  loadDirectories: () => invoke<string[]>('load_directories'),
  saveDirectories: (dirs) => invoke<void>('save_directories', { dirs }),
};
