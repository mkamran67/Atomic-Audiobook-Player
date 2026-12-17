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

// Phase 1 stubs: nothing is read, saved or scanned. Persistence and the folder
// picker arrive in Phase 2 and the scanner in Phase 3 (see TODO.md).
const notReady = (method: string) =>
  console.warn(`[api] ${method} is not implemented in the Tauri app yet`);

const scanCompleteListeners = new Set<(data: { totalBooks: number }) => void>();

export const api: BackendApi = {
  selectDirectory: async () => {
    notReady('selectDirectory');
    return null;
  },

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

  loadLibrary: async () => [],
  removeBooksByDirectory: async () => {
    notReady('removeBooksByDirectory');
    return [];
  },
  saveLibrary: async () => notReady('saveLibrary'),

  loadDirectories: async () => [],
  saveDirectories: async () => notReady('saveDirectories'),
};
