import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { LibraryBook } from '../types/library';
import type { Bookmark } from '../types/bookmark';
import type { Collection } from '../types/collection';

type Unsubscribe = () => void;

export type BookEdits = Partial<Pick<LibraryBook, 'author' | 'genre' | 'year' | 'narrator'>>;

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
  /** Bulk edit; the fields given are kept across rescans. */
  updateBooks: (ids: string[], fields: BookEdits) => Promise<void>;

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

/** Subscribes to a backend event; the returned function unsubscribes. */
function on<T>(event: string, cb: (payload: T) => void): Unsubscribe {
  const off = listen<T>(event, (e) => cb(e.payload));
  return () => { off.then((f) => f()); };
}

/**
 * The backend stores covers as file paths; the webview loads them through
 * Tauri's asset protocol. shortcut: only `/` paths are converted (macOS); check
 * Windows drive-letter paths in its catch-up.
 */
const forUi = (b: LibraryBook): LibraryBook =>
  b.cover.startsWith('/') ? { ...b, cover: convertFileSrc(b.cover) } : b;

export const api: BackendApi = {
  selectDirectory: () => invoke<string | null>('select_directory'),

  startScan: (directories) => invoke<void>('start_scan', { directories }),
  cancelScan: () => invoke<void>('cancel_scan'),
  onScanProgress: (cb) => on('scan://progress', cb),
  onBookFound: (cb) => on<LibraryBook>('scan://book-found', (b) => cb(forUi(b))),
  onScanComplete: (cb) => on('scan://complete', cb),
  onScanError: (cb) => on('scan://error', cb),

  loadLibrary: () => invoke<LibraryBook[]>('load_library').then((books) => books.map(forUi)),
  removeBooksByDirectory: (directory) =>
    invoke<LibraryBook[]>('remove_books_by_directory', { directory }).then((books) => books.map(forUi)),
  updateBooks: (ids, fields) => invoke<void>('update_books', { ids, fields }),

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
