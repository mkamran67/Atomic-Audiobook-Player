import { useCallback, useEffect, useRef } from 'react';
import { api, type PlaybackState } from '../api';

/** Saves where the current book is, one position per book, in the backend. */
export function usePlaybackPosition(
  bookId: string | null,
  chapterIndex: number,
  getCurrentTime: () => number,
  isPlaying: boolean,
) {
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

  const savePosition = useCallback(() => {
    if (!bookId) return;
    api.savePlaybackState(bookId, chapterIndex, getCurrentTime())
      .catch((e) => console.error('[playback] could not save position', e));
  }, [bookId, chapterIndex, getCurrentTime]);

  // Auto-save every 5 seconds while playing
  useEffect(() => {
    if (isPlaying && bookId) {
      intervalRef.current = setInterval(savePosition, 5000);
    }
    return () => {
      if (intervalRef.current) {
        clearInterval(intervalRef.current);
        intervalRef.current = null;
      }
    };
  }, [isPlaying, bookId, savePosition]);

  // Save on pause
  useEffect(() => {
    if (!isPlaying && bookId) {
      savePosition();
    }
  }, [isPlaying, bookId, savePosition]);

  // Save on page unload
  useEffect(() => {
    const handleUnload = () => savePosition();
    window.addEventListener('beforeunload', handleUnload);
    return () => window.removeEventListener('beforeunload', handleUnload);
  }, [savePosition]);

  const loadPosition = useCallback(async (id: string): Promise<PlaybackState | null> => {
    try {
      return await api.getPlaybackState(id);
    } catch (e) {
      console.error('[playback] could not load position', e);
      return null;
    }
  }, []);

  const clearPosition = useCallback((id: string) => {
    api.clearPlaybackState(id).catch((e) => console.error('[playback] could not clear position', e));
  }, []);

  return { savePosition, loadPosition, clearPosition };
}
