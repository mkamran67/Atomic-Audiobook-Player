import { invoke } from '@tauri-apps/api/core';
import type { LibraryBook } from '../types/library';
import type { Bookmark } from '../types/bookmark';
import type { Collection } from '../types/collection';

type Unsubscribe = () => void;

export interface PlaybackState { chapterIndex: number; positionSecs: number }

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

  // Per-book listening state
  setLiked: (id: string, liked: boolean) => Promise<void>;
  setBookProgress: (id: string, progress: number, status: LibraryBook['status']) => Promise<void>;
  getPlaybackState: (bookId: string) => Promise<PlaybackState | null>;
  savePlaybackState: (bookId: string, chapterIndex: number, positionSecs: number) => Promise<void>;
  /** `null` clears every book. */
  clearPlaybackState: (bookId: string | null) => Promise<void>;

  // Bookmarks and collections
  listBookmarks: () => Promise<Bookmark[]>;
  addBookmark: (bookmark: Bookmark) => Promise<void>;
  updateBookmark: (id: string, label: string, note?: string) => Promise<void>;
  removeBookmark: (id: string) => Promise<void>;
  clearBookmarks: () => Promise<void>;
  listCollections: () => Promise<Collection[]>;
  saveCollection: (collection: Collection) => Promise<void>;
  deleteCollection: (id: string) => Promise<void>;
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

  setLiked: (id, liked) => invoke<void>('set_liked', { id, liked }),
  setBookProgress: (id, progress, status) =>
    invoke<void>('set_book_progress', { id, progress, status }),
  getPlaybackState: (bookId) => invoke<PlaybackState | null>('get_playback_state', { bookId }),
  savePlaybackState: (bookId, chapterIndex, positionSecs) =>
    invoke<void>('save_playback_state', { bookId, chapterIndex, positionSecs }),
  clearPlaybackState: (bookId) => invoke<void>('clear_playback_state', { bookId }),

  listBookmarks: () => invoke<Bookmark[]>('list_bookmarks'),
  addBookmark: (bookmark) => invoke<void>('add_bookmark', { bookmark }),
  updateBookmark: (id, label, note) =>
    invoke<void>('update_bookmark', { id, label, note: note ?? null }),
  removeBookmark: (id) => invoke<void>('remove_bookmark', { id }),
  clearBookmarks: () => invoke<void>('clear_bookmarks'),
  listCollections: () => invoke<Collection[]>('list_collections'),
  saveCollection: (collection) => invoke<void>('save_collection', { collection }),
  deleteCollection: (id) => invoke<void>('delete_collection', { id }),
};
