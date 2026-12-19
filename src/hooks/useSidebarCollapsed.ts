import { useState } from 'react';
import { getPref, setPref } from '../api/prefs';

export function useSidebarCollapsed(): [boolean, (v: boolean) => void] {
  const [collapsed, setCollapsedState] = useState<boolean>(() => getPref('sidebarCollapsed') === true);

  const setCollapsed = (v: boolean) => {
    setCollapsedState(v);
    setPref('sidebarCollapsed', v);
  };

  return [collapsed, setCollapsed];
}
