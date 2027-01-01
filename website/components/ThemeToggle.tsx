'use client';

// Switches between the light and the dark theme, and remembers the choice.
// Until the reader picks one, the system's theme applies (tokens.css). The
// script at the top of layout.tsx puts a saved choice back before the first
// paint; both use the key 'pk-theme'.
import { useSyncExternalStore } from 'react';
import { IconMoon, IconSun } from './icons';

type Theme = 'light' | 'dark';

const STORAGE_KEY = 'pk-theme';
const SYSTEM_DARK = '(prefers-color-scheme: dark)';

/** Calls back when the theme changes: from any toggle on the page, or the system. */
function subscribe(onChange: () => void): () => void {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  const system = window.matchMedia(SYSTEM_DARK);
  system.addEventListener('change', onChange);
  return () => {
    observer.disconnect();
    system.removeEventListener('change', onChange);
  };
}

function currentTheme(): Theme {
  const chosen = document.documentElement.dataset.theme;
  if (chosen === 'light' || chosen === 'dark') return chosen;
  return window.matchMedia(SYSTEM_DARK).matches ? 'dark' : 'light';
}

/** The server can't know the theme: null until the page runs. */
const serverTheme = () => null;

export default function ThemeToggle({ className }: { className?: string }) {
  const theme = useSyncExternalStore<Theme | null>(subscribe, currentTheme, serverTheme);
  const next: Theme = theme === 'dark' ? 'light' : 'dark';
  const label = theme ? `Switch to ${next} theme` : 'Switch theme';

  const choose = () => {
    document.documentElement.dataset.theme = next;
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // Storage is blocked: the choice holds until the page is left.
    }
  };

  // Both icons are always there and CSS shows the one for the theme you'd
  // switch to, so the right one shows before the page's script runs.
  return (
    <button
      type="button"
      className={className ? `icon-btn theme-toggle ${className}` : 'icon-btn theme-toggle'}
      aria-label={label}
      title={label}
      onClick={choose}
    >
      <IconMoon className="theme-icon-moon" />
      <IconSun className="theme-icon-sun" />
    </button>
  );
}
