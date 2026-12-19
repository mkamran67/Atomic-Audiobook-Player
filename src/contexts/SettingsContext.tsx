import { createContext, useContext, useState, useCallback, ReactNode } from 'react';
import { getPref, setPref } from '../api/prefs';

export interface Settings {
  // Appearance
  compactCards: boolean;
  showProgress: boolean;
  showBadges: boolean;
  // Audio
  defaultSpeed: number;
  sleepTimer: number;
  autoNextChapter: boolean;
  loudnessEq: boolean;
  // Accessibility
  appLanguage: string;
  autoTranslate: boolean;
  translateTargetLang: string;
  highContrast: boolean;
  reduceMotion: boolean;
  largerTargets: boolean;
  dyslexicFont: boolean;
  screenReaderHints: boolean;
  // Notifications
  readingGoals: boolean;
  weeklyDigest: boolean;
  bookmarkReminders: boolean;
}

const DEFAULTS: Settings = {
  compactCards: false,
  showProgress: true,
  showBadges: true,
  defaultSpeed: 1.0,
  sleepTimer: 30,
  autoNextChapter: true,
  loudnessEq: true,
  appLanguage: 'en',
  autoTranslate: false,
  translateTargetLang: 'en',
  highContrast: false,
  reduceMotion: false,
  largerTargets: false,
  dyslexicFont: false,
  screenReaderHints: false,
  readingGoals: true,
  weeklyDigest: false,
  bookmarkReminders: true,
};

function loadSettings(): Settings {
  const saved = getPref('settings');
  return { ...DEFAULTS, ...(saved && typeof saved === 'object' ? saved : {}) };
}

function saveSettings(settings: Settings): void {
  setPref('settings', { ...settings });
}

interface SettingsContextValue {
  settings: Settings;
  updateSettings: (partial: Partial<Settings>) => void;
}

const SettingsContext = createContext<SettingsContextValue | null>(null);

export function SettingsProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<Settings>(loadSettings);

  const updateSettings = useCallback((partial: Partial<Settings>) => {
    setSettings((prev) => {
      const next = { ...prev, ...partial };
      saveSettings(next);
      return next;
    });
  }, []);

  return (
    <SettingsContext.Provider value={{ settings, updateSettings }}>
      {children}
    </SettingsContext.Provider>
  );
}

export function useSettings(): SettingsContextValue {
  const ctx = useContext(SettingsContext);
  if (!ctx) throw new Error('useSettings must be used within SettingsProvider');
  return ctx;
}
