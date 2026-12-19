import { invoke } from '@tauri-apps/api/core';

/**
 * UI preferences, stored in the backend's `settings` table. `loadPrefs()` runs
 * once before the first render, so components can read synchronously; writes
 * update the cache at once and are saved in the background.
 */
export interface Prefs {
  settings: Record<string, unknown>; // SettingsContext, merged over its defaults
  fontSize: 'sm' | 'md' | 'lg';
  theme: 'light' | 'dark' | 'system';
  sidebarCollapsed: boolean;
  libraryViewMode: 'grid' | 'list' | 'folder';
  'eq.bands': number[];
  'eq.presets': unknown[];
  'eq.active': string;
}

let cache: Partial<Prefs> = {};

export async function loadPrefs(): Promise<void> {
  try {
    cache = await invoke<Partial<Prefs>>('get_settings');
  } catch (e) {
    console.error('[prefs] could not load settings, using defaults', e);
    cache = {};
  }
}

export function getPref<K extends keyof Prefs>(key: K): Prefs[K] | undefined {
  return cache[key] as Prefs[K] | undefined;
}

export function setPref<K extends keyof Prefs>(key: K, value: Prefs[K]): void {
  cache[key] = value;
  invoke('set_setting', { key, value }).catch((e) =>
    console.error(`[prefs] could not save ${key}`, e),
  );
}
