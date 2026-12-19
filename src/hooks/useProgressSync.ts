import { useEffect, useRef, useCallback } from 'react';
import type { BookProgressData } from './useBookProgress';
import type { AppDispatch } from '../store';
import { updateBookProgress, updateBookStatus } from '../store/librarySlice';
import { api } from '../api';

const SYNC_INTERVAL_MS = 30_000;

export function useProgressSync(
  progressMap: Record<string, BookProgressData>,
  currentBookId: string | null,
  isPlaying: boolean,
  dispatch: AppDispatch,
) {
  const progressMapRef = useRef(progressMap);
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

  useEffect(() => { progressMapRef.current = progressMap; }, [progressMap]);

  const syncToDisk = useCallback(() => {
    if (!currentBookId) return;
    const prog = progressMapRef.current[currentBookId];
    if (!prog) return;

    dispatch(updateBookProgress({ id: currentBookId, progress: prog.progress }));
    dispatch(updateBookStatus({ id: currentBookId, status: prog.status }));
    api.setBookProgress(currentBookId, prog.progress, prog.status)
      .catch((e) => console.error('[progress] could not save', e));
  }, [currentBookId, dispatch]);

  // Periodic sync while playing
  useEffect(() => {
    if (isPlaying && currentBookId) {
      intervalRef.current = setInterval(syncToDisk, SYNC_INTERVAL_MS);
    }
    return () => {
      if (intervalRef.current) {
        clearInterval(intervalRef.current);
        intervalRef.current = null;
      }
    };
  }, [isPlaying, currentBookId, syncToDisk]);

  // Sync on pause
  const wasPlayingRef = useRef(false);
  useEffect(() => {
    if (wasPlayingRef.current && !isPlaying) {
      syncToDisk();
    }
    wasPlayingRef.current = isPlaying;
  }, [isPlaying, syncToDisk]);

  // Sync on beforeunload
  useEffect(() => {
    window.addEventListener('beforeunload', syncToDisk);
    return () => window.removeEventListener('beforeunload', syncToDisk);
  }, [syncToDisk]);
}
