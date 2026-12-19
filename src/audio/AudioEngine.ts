import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

type AudioEventCallback = () => void;
type TimeUpdateCallback = (currentTime: number) => void;
type DurationChangeCallback = (duration: number) => void;
type ErrorCallback = (error: string) => void;
type BufferingCallback = (isBuffering: boolean) => void;
type ChapterCallback = (chapter: number) => void;

/** What the Rust player sends on `player://state`. */
interface PlayerStatus {
  bookId: string | null;
  /** The chapter being heard; position and duration are within it. */
  chapter: number;
  playing: boolean;
  position: number;
  duration: number;
}

/**
 * The UI's handle on the Rust player (`src-tauri/src/audio/`). Playback runs
 * in Rust; this class sends commands and turns `player://` events into the
 * callbacks the player UI already uses.
 */
export class AudioEngine {
  private status: PlayerStatus = { bookId: null, chapter: 0, playing: false, position: 0, duration: 0 };
  private _volume = 1.0;
  private _volumeBoost = false;
  private _rate = 1.0;
  private _bands = [0, 0, 0, 0, 0];

  private onTimeUpdate: TimeUpdateCallback | null = null;
  private onDurationChange: DurationChangeCallback | null = null;
  private onEnded: AudioEventCallback | null = null;
  private onPlay: AudioEventCallback | null = null;
  private onPause: AudioEventCallback | null = null;
  private onError: ErrorCallback | null = null;
  private onBuffering: BufferingCallback | null = null;
  private onChapter: ChapterCallback | null = null;

  constructor() {
    listen<PlayerStatus>('player://state', (e) => this.update(e.payload));
    listen('player://ended', () => this.onEnded?.());
    listen<{ message: string }>('player://error', (e) => {
      console.error('[Audio]', e.payload.message);
      this.onError?.(e.payload.message);
    });
  }

  private update(next: PlayerStatus): void {
    const prev = this.status;
    this.status = next;
    if (next.chapter !== prev.chapter || next.bookId !== prev.bookId) this.onChapter?.(next.chapter);
    if (next.duration !== prev.duration) this.onDurationChange?.(next.duration);
    if (next.playing !== prev.playing) (next.playing ? this.onPlay : this.onPause)?.();
    this.onTimeUpdate?.(next.position);
  }

  private send(cmd: string, args?: Record<string, unknown>): Promise<void> {
    return invoke<void>(cmd, args).catch((e) => {
      const msg = String(e);
      console.error('[Audio]', cmd, msg);
      this.onError?.(msg);
      throw e;
    });
  }

  // ── Public API ─────────────────────────────────────────────────────────

  /**
   * Opens a book where the listener left it; the player plays its chapters in
   * turn and saves the place itself. Resolves once it is open, so a following
   * `play()` isn't lost.
   */
  async openBook(bookId: string): Promise<void> {
    this.onBuffering?.(true);
    try {
      await this.send('player_open_book', { bookId });
    } finally {
      this.onBuffering?.(false);
    }
  }

  setChapter(index: number): void {
    this.send('player_set_chapter', { index }).catch(() => {});
  }

  /** Marks the book done; Play then starts it again. */
  finishBook(): void {
    this.send('player_finish_book').catch(() => {});
  }

  async play(): Promise<void> {
    await this.send('player_play');
  }

  pause(): void {
    this.send('player_pause').catch(() => {});
  }

  seek(seconds: number): void {
    const max = this.status.duration || Infinity;
    const to = Math.max(0, Math.min(seconds, max));
    this.status = { ...this.status, position: to };
    this.send('player_seek', { secs: to }).catch(() => {});
  }

  skip(seconds: number): void {
    this.seek(this.status.position + seconds);
  }

  setPlaybackRate(rate: number): void {
    this._rate = rate;
    this.send('player_set_speed', { speed: rate }).catch(() => {});
  }

  setVolume(v: number): void {
    this._volume = Math.max(0, Math.min(v, 1));
    this.sendEffects();
  }

  setVolumeBoost(enabled: boolean): void {
    this._volumeBoost = enabled;
    this.sendEffects();
  }

  /** Five gains in dB, for 60/250/1000/4000/16000 Hz. Kept by the player across files. */
  setEqBands(bands: number[]): void {
    this._bands = bands.slice(0, 5);
    this.sendEffects();
  }

  private sendEffects(): void {
    this.send('player_set_effects', {
      bands: this._bands,
      volume: this._volume,
      boost: this._volumeBoost,
    }).catch(() => {});
  }

  get currentTime(): number {
    return this.status.position;
  }

  get duration(): number {
    return this.status.duration;
  }

  get paused(): boolean {
    return !this.status.playing;
  }

  get ready(): boolean {
    return this.status.bookId !== null;
  }

  get bookId(): string | null {
    return this.status.bookId;
  }

  get chapter(): number {
    return this.status.chapter;
  }

  get playbackRate(): number {
    return this._rate;
  }

  get volume(): number {
    return this._volume;
  }

  get volumeBoost(): boolean {
    return this._volumeBoost;
  }

  // ── Event registration ─────────────────────────────────────────────────

  on(event: 'timeupdate', cb: TimeUpdateCallback): void;
  on(event: 'durationchange', cb: DurationChangeCallback): void;
  on(event: 'ended' | 'play' | 'pause', cb: AudioEventCallback): void;
  on(event: 'error', cb: ErrorCallback): void;
  on(event: 'buffering', cb: BufferingCallback): void;
  on(event: 'chapter', cb: ChapterCallback): void;
  on(event: string, cb: (...args: any[]) => void): void {
    switch (event) {
      case 'timeupdate': this.onTimeUpdate = cb as TimeUpdateCallback; break;
      case 'durationchange': this.onDurationChange = cb as DurationChangeCallback; break;
      case 'ended': this.onEnded = cb as AudioEventCallback; break;
      case 'play': this.onPlay = cb as AudioEventCallback; break;
      case 'pause': this.onPause = cb as AudioEventCallback; break;
      case 'error': this.onError = cb as ErrorCallback; break;
      case 'buffering': this.onBuffering = cb as BufferingCallback; break;
      case 'chapter': this.onChapter = cb as ChapterCallback; break;
    }
  }

  off(event: string): void {
    switch (event) {
      case 'timeupdate': this.onTimeUpdate = null; break;
      case 'durationchange': this.onDurationChange = null; break;
      case 'ended': this.onEnded = null; break;
      case 'play': this.onPlay = null; break;
      case 'pause': this.onPause = null; break;
      case 'error': this.onError = null; break;
      case 'buffering': this.onBuffering = null; break;
      case 'chapter': this.onChapter = null; break;
    }
  }
}

// Singleton
let instance: AudioEngine | null = null;

export function getAudioEngine(): AudioEngine {
  if (!instance) {
    instance = new AudioEngine();
  }
  return instance;
}
