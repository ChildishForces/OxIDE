import { useEffect, useState, type JSX } from 'react';

import { THEME_KEY, type DocsTheme } from '../../lib/docs-theme.ts';

/** Light or dark, as RustRover's documentation's switch; light at first. */
export function ThemeToggle(): JSX.Element {
  const [theme, setTheme] = useState<DocsTheme>('light');
  useEffect(() => {
    setTheme(document.documentElement.dataset.docsTheme === 'dark' ? 'dark' : 'light');
  }, []);
  const next: DocsTheme = theme === 'dark' ? 'light' : 'dark';
  return (
    <button
      type="button"
      onClick={() => {
        document.documentElement.dataset.docsTheme = next;
        try {
          localStorage.setItem(THEME_KEY, next);
        } catch {
          // Private browsing: this page only.
        }
        setTheme(next);
      }}
      title={`Switch to the ${next} theme`}
      aria-label={`Switch to the ${next} theme`}
      className="flex h-9 w-9 items-center justify-center rounded-full text-ox-dim transition-colors hover:bg-ox-shell/60 hover:text-ox-text"
    >
      <svg viewBox="0 0 20 20" aria-hidden className="h-[18px] w-[18px]">
        <circle cx="10" cy="10" r="7.25" fill="none" stroke="currentColor" strokeWidth="1.5" />
        <path d="M10 2.75a7.25 7.25 0 0 1 0 14.5z" fill="currentColor" />
      </svg>
    </button>
  );
}
