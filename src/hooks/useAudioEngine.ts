import { useState, useEffect, useCallback, useRef } from 'react';
import { getPref } from '../api/prefs';
import { getAudioEngine } from '../audio/AudioEngine';


export function useAudioEngine() {
  const engine = getAudioEngine();

  // Start from the engine's state: a page's player may mount mid-book.
  const [isPlaying, setIsPlaying] = useState(!engine.paused);
  const [currentTime, setCurrentTime] = useState(engine.currentTime);
  const [duration, setDuration] = useState(engine.duration);
  const [error, setError] = useState<string | null>(null);
  const [isBuffering, setIsBuffering] = useState(false);
  const [chapter, setChapter] = useState(engine.chapter);

  const lastTimeRef = useRef(0);
  const onEndedRef = useRef<(() => void) | null>(null);

  // Subscribe to engine events
  useEffect(() => {
    engine.on('timeupdate', (time: number) => {
      // Only trust timeupdate from a loaded audio source
      if (!engine.ready) return;
      // Throttle: only update state if changed by >= 0.25s
      if (Math.abs(time - lastTimeRef.current) >= 1) {
        lastTimeRef.current = time;
        setCurrentTime(time);
      }
    });

    engine.on('durationchange', (dur: number) => {
      setDuration(dur);
    });

    engine.on('play', () => setIsPlaying(true));
    engine.on('pause', () => setIsPlaying(false));

    engine.on('ended', () => {
      setIsPlaying(false);
      onEndedRef.current?.();
    });

    engine.on('error', (msg: string) => {
      setError(msg);
    });

    engine.on('buffering', (buffering: boolean) => setIsBuffering(buffering));
    engine.on('chapter', (ch: number) => setChapter(ch));

    return () => {
      engine.off('timeupdate');
      engine.off('durationchange');
      engine.off('play');
      engine.off('pause');
      engine.off('ended');
      engine.off('error');
      engine.off('buffering');
      engine.off('chapter');
    };
  }, [engine]);

  // Apply the saved EQ bands (Settings fires eq-bands-changed when they change)
  const applyStoredEqBands = useCallback(() => {
    const bands = getPref('eq.bands');
    if (Array.isArray(bands) && bands.length === 5) {
      engine.setEqBands(bands);
    }
  }, [engine]);

  useEffect(() => {
    applyStoredEqBands();

    const handleEqChange = () => applyStoredEqBands();
    window.addEventListener('eq-bands-changed', handleEqChange);
    return () => window.removeEventListener('eq-bands-changed', handleEqChange);
  }, [applyStoredEqBands]);

  // ── Actions ────────────────────────────────────────────────────────────

  const openAndPlay = useCallback(async (bookId: string) => {
    setError(null);
    try {
      await engine.openBook(bookId);
      await engine.play();
    } catch {
      // the error event already reported it
    }
  }, [engine]);

  const play = useCallback(async () => {
    try {
      await engine.play();
    } catch {
      // ignore
    }
  }, [engine]);

  const pause = useCallback(() => {
    engine.pause();
  }, [engine]);

  const togglePlayPause = useCallback(async () => {
    if (engine.paused) {
      await play();
    } else {
      pause();
    }
  }, [engine, play, pause]);

  const seek = useCallback((seconds: number) => {
    engine.seek(seconds);
    setCurrentTime(seconds);
    lastTimeRef.current = seconds;
  }, [engine]);

  const skip = useCallback((seconds: number) => {
    const newTime = Math.max(0, lastTimeRef.current + seconds);
    engine.seek(newTime);
    setCurrentTime(newTime);
    lastTimeRef.current = newTime;
  }, [engine]);

  const setPlaybackSpeed = useCallback((rate: number) => {
    engine.setPlaybackRate(rate);
  }, [engine]);

  const setVolume = useCallback((v: number) => {
    engine.setVolume(v);
  }, [engine]);

  const setVolumeBoost = useCallback((enabled: boolean) => {
    engine.setVolumeBoost(enabled);
  }, [engine]);

  const setEqBands = useCallback((bands: number[]) => {
    engine.setEqBands(bands);
  }, [engine]);

  const goToChapter = useCallback((index: number) => engine.setChapter(index), [engine]);
  const finishBook = useCallback(() => engine.finishBook(), [engine]);

  const registerOnEnded = useCallback((cb: () => void) => {
    onEndedRef.current = cb;
  }, []);

  const clearError = useCallback(() => setError(null), []);

  return {
    isPlaying,
    isBuffering,
    currentTime,
    duration,
    error,
    chapter,

    openAndPlay,
    goToChapter,
    finishBook,
    play,
    pause,
    togglePlayPause,
    seek,
    skip,
    setPlaybackSpeed,
    setVolume,
    setVolumeBoost,
    setEqBands,
    registerOnEnded,
    clearError,
  };
}
