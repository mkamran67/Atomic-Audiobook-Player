import { useState } from 'react';
import { getPref, setPref } from '../../api/prefs';
import { applyTheme, type ThemeMode } from '../../utils/theme';

const options: { value: ThemeMode; icon: string; label: string }[] = [
  { value: 'light',  icon: 'ri-sun-line',      label: 'Light'  },
  { value: 'system', icon: 'ri-computer-line',  label: 'System' },
  { value: 'dark',   icon: 'ri-moon-line',      label: 'Dark'   },
];

export default function ThemeToggle() {
  // main.tsx applies the saved theme at startup
  const [mode, setMode] = useState<ThemeMode>(() => getPref('theme') ?? 'system');

  const handleSelect = (value: ThemeMode) => {
    setMode(value);
    setPref('theme', value);
    applyTheme(value);
  };

  return (
    <div className="flex items-center bg-gray-100 dark:bg-gray-800 rounded-xl p-1 gap-0.5">
      {options.map((opt) => (
        <button
          key={opt.value}
          onClick={() => handleSelect(opt.value)}
          className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium transition-all cursor-pointer whitespace-nowrap ${
            mode === opt.value
              ? 'bg-white dark:bg-gray-700 text-gray-800 dark:text-gray-100 shadow-sm'
              : 'text-gray-500 dark:text-gray-400 hover:text-gray-700 dark:hover:text-gray-200'
          }`}
          aria-pressed={mode === opt.value}
        >
          <div className="w-3.5 h-3.5 flex items-center justify-center">
            <i className={`${opt.icon} text-sm`}></i>
          </div>
          {opt.label}
        </button>
      ))}
    </div>
  );
}
