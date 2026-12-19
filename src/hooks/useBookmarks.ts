import { useEffect, useState } from 'react';
import { api } from '../api';
import type { Bookmark } from '../types/bookmark';

export type { Bookmark };

const logError = (what: string) => (e: unknown) => console.error(`[bookmarks] could not ${what}`, e);

/** Bookmarks from the backend. Changes show at once and are saved in the background. */
export function useBookmarks() {
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);

  useEffect(() => {
    let cancelled = false;
    api.listBookmarks().then((loaded) => {
      if (cancelled) return;
      // Keep anything added before the list arrived.
      setBookmarks((prev) => [...loaded, ...prev.filter((p) => !loaded.some((l) => l.id === p.id))]);
    }, logError('load'));
    return () => { cancelled = true; };
  }, []);

  const addBookmark = (bookId: string, time: number, label: string): Bookmark => {
    const entry: Bookmark = {
      id: `${bookId}-${Math.round(time)}-${Date.now()}`,
      bookId,
      time,
      label,
      createdAt: Date.now(),
    };
    setBookmarks((prev) => [...prev, entry]);
    api.addBookmark(entry).catch(logError('add'));
    return entry;
  };

  const updateBookmark = (id: string, label: string, note?: string) => {
    const trimmed = note?.trim() || undefined;
    setBookmarks((prev) => prev.map((b) => (b.id === id ? { ...b, label, note: trimmed } : b)));
    api.updateBookmark(id, label, trimmed).catch(logError('update'));
  };

  const removeBookmark = (id: string) => {
    setBookmarks((prev) => prev.filter((b) => b.id !== id));
    api.removeBookmark(id).catch(logError('remove'));
  };

  const getBookmarks = (bookId: string): Bookmark[] =>
    bookmarks.filter((b) => b.bookId === bookId).sort((a, b) => a.time - b.time);

  return { bookmarks, addBookmark, updateBookmark, removeBookmark, getBookmarks };
}
