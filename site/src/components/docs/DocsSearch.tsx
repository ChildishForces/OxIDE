import { useCallback, useEffect, useMemo, useRef, useState, type JSX } from 'react';
import { useRouter } from '@ossido-labs/ossido';
import type { SearchEntry } from '@ossido-labs/ossido/types';

import { useStillPage } from '../../lib/still-page.ts';

/** The index, fetched once, the first time the search is opened. */
let index: Promise<SearchEntry[]> | null = null;
function loadIndex(): Promise<SearchEntry[]> {
  index ??= fetch('/search-index.json')
    .then((r) => (r.ok ? (r.json() as Promise<SearchEntry[]>) : []))
    .catch(() => {
      index = null;
      return [];
    });
  return index;
}

interface Hit {
  entry: SearchEntry;
  score: number;
  snippet: string;
}

const words = (s: string): string[] =>
  s
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);

/** The line around the first word found, about `width` characters. */
function snippet(text: string, terms: string[], width = 150): string {
  const lower = text.toLowerCase();
  const at = Math.min(...terms.map((t) => lower.indexOf(t)).filter((i) => i >= 0), text.length);
  if (at >= text.length) return text.slice(0, width);
  const start = Math.max(0, at - 40);
  const cut = text.slice(start, start + width);
  return `${start > 0 ? '…' : ''}${cut}${start + width < text.length ? '…' : ''}`;
}

/**
 * As the IDE searches its documentation: every word must appear in a
 * section (its page's title, its heading or its text), and titles and
 * headings weigh most.
 */
function search(entries: SearchEntry[], query: string, limit = 8): Hit[] {
  const terms = words(query);
  if (terms.length === 0) return [];
  const hits: Hit[] = [];
  for (const entry of entries) {
    const page = entry.page.toLowerCase();
    const heading = entry.heading.toLowerCase();
    const text = entry.text.toLowerCase();
    let score = 0;
    let all = true;
    for (const t of terms) {
      const inHeading = heading.includes(t);
      const inPage = page.includes(t);
      const inText = text.includes(t);
      if (!inHeading && !inPage && !inText) {
        all = false;
        break;
      }
      score += (inHeading ? 6 : 0) + (inPage ? 3 : 0) + (inText ? 1 : 0);
      if (words(entry.heading).includes(t)) score += 2;
    }
    if (all) hits.push({ entry, score, snippet: snippet(entry.text, terms) });
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, limit);
}

function Marked({ text, terms }: { text: string; terms: string[] }): JSX.Element {
  if (terms.length === 0) return <>{text}</>;
  const pattern = new RegExp(`(${terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|')})`, 'gi');
  return (
    <>
      {text.split(pattern).map((part, i) =>
        i % 2 === 1 ? (
          <mark key={i} className="rounded-sm bg-d-accent/20 text-inherit">
            {part}
          </mark>
        ) : (
          part
        ),
      )}
    </>
  );
}

function Magnifier({ className }: { className: string }): JSX.Element {
  return (
    <svg viewBox="0 0 16 16" aria-hidden className={`shrink-0 ${className}`} fill="none" stroke="currentColor" strokeWidth="1.6">
      <circle cx="7" cy="7" r="4.5" />
      <path d="m10.5 10.5 3.5 3.5" strokeLinecap="round" />
    </svg>
  );
}

/** A key, and what it does, at the foot of the search. */
function Hint({ keys, children }: { keys: string[]; children: string }): JSX.Element {
  return (
    <span className="flex items-center gap-1">
      {keys.map((k) => (
        <kbd key={k} className="rounded-[4px] border border-d-line px-1 font-sans text-[11px] leading-4">
          {k}
        </kbd>
      ))}
      <span className="ml-0.5">{children}</span>
    </span>
  );
}

/**
 * The documentation's search: a button in the bar, and the dialog it opens
 * (as `/` and ⌘K do). On a phone the dialog fills the screen.
 */
export function DocsSearch(): JSX.Element {
  const router = useRouter();
  const [query, setQuery] = useState('');
  const [entries, setEntries] = useState<SearchEntry[] | null>(null);
  const [open, setOpen] = useState(false);
  const [selected, setSelected] = useState(0);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const hits = useMemo(() => (entries ? search(entries, query) : []), [entries, query]);
  const terms = useMemo(() => words(query), [query]);
  const asked = terms.length > 0;

  useStillPage(open);

  // Shown and focused in the same step as the press: iOS brings up its
  // keyboard only then.
  const show = useCallback(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
    input.current?.focus();
    input.current?.select();
    setOpen(true);
    void loadIndex().then(setEntries);
  }, []);
  const close = () => dialog.current?.close();

  // `/` or ⌘K from anywhere on the page.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName);
      if ((e.key === 'k' && (e.metaKey || e.ctrlKey)) || (e.key === '/' && !typing)) {
        e.preventDefault();
        show();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [show]);

  const select = (i: number) => {
    setSelected(i);
    list.current?.children[i]?.scrollIntoView({ block: 'nearest' });
  };

  const go = (href: string) => {
    close();
    router.push(href);
  };

  return (
    <>
      <button
        type="button"
        onClick={show}
        aria-label="Search the documentation"
        aria-haspopup="dialog"
        aria-keyshortcuts="Meta+K Control+K /"
        className="flex h-9 w-9 items-center justify-center gap-2 rounded-full text-[14px] text-ox-dim transition-colors hover:bg-white/[0.06] hover:text-ox-text sm:w-auto sm:border sm:border-white/[0.09] sm:bg-white/[0.04] sm:pl-3.5 sm:pr-3 sm:hover:border-white/[0.14]"
      >
        <Magnifier className="h-[18px] w-[18px] sm:h-4 sm:w-4" />
        <span className="hidden sm:inline">Search</span>
        <span aria-hidden className="ml-3 hidden gap-0.5 sm:flex">
          <kbd className="rounded-[4px] border border-white/15 px-1 font-sans text-[11px] leading-4 text-ox-muted">⌘</kbd>
          <kbd className="rounded-[4px] border border-white/15 px-1 font-sans text-[11px] leading-4 text-ox-muted">K</kbd>
        </span>
      </button>

      <dialog
        ref={dialog}
        aria-label="Search the documentation"
        onClose={() => {
          // Opened again before the browser said it had closed.
          if (dialog.current?.open) return;
          setOpen(false);
          setQuery('');
          setSelected(0);
        }}
        // A press outside. (Not a click, which a drag that ends outside also makes.)
        onMouseDown={(e) => e.target === e.currentTarget && close()}
        className="h-dvh max-h-none w-full max-w-none bg-transparent text-d-text backdrop:bg-black/50 sm:mx-auto sm:mt-[12vh] sm:h-auto sm:w-[min(640px,calc(100vw-2rem))]"
      >
        <div className="flex h-full flex-col overflow-hidden bg-d-card pt-[var(--safe-top)] sm:h-auto sm:max-h-[70vh] sm:rounded-xl sm:border sm:border-d-line-soft sm:pt-0 sm:shadow-[0_16px_48px_-8px_rgba(0,0,0,0.35)]">
          <div className="flex h-14 shrink-0 items-center gap-3 border-b border-d-line-soft px-4">
            <Magnifier className="h-[18px] w-[18px] text-d-muted" />
            <input
              ref={input}
              type="text"
              inputMode="search"
              enterKeyHint="go"
              autoComplete="off"
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              placeholder="Search the documentation"
              value={query}
              role="combobox"
              aria-label="Search the documentation"
              aria-autocomplete="list"
              aria-expanded={hits.length > 0}
              aria-controls="docs-search-results"
              aria-activedescendant={hits.length > 0 ? `docs-hit-${selected}` : undefined}
              onChange={(e) => {
                setQuery(e.target.value);
                setSelected(0);
                list.current?.scrollTo(0, 0);
              }}
              onKeyDown={(e) => {
                // An input method's own Enter and arrows (choosing a character).
                if (e.nativeEvent.isComposing) return;
                if (e.key === 'ArrowDown') {
                  e.preventDefault();
                  select(Math.min(selected + 1, Math.max(hits.length - 1, 0)));
                } else if (e.key === 'ArrowUp') {
                  e.preventDefault();
                  select(Math.max(selected - 1, 0));
                } else if (e.key === 'Enter' && hits[selected]) {
                  e.preventDefault();
                  go(hits[selected].entry.href);
                }
              }}
              className="h-full w-full min-w-0 bg-transparent text-[16px] text-d-text placeholder:text-d-muted focus:outline-none"
            />
            <button type="button" onClick={close} className="-mr-2 shrink-0 rounded-md px-2 py-1.5 text-[14px] text-d-muted transition-colors hover:bg-d-hover hover:text-d-text">
              Close
            </button>
          </div>

          {/* Scrolling the results puts a phone's keyboard away, which covers half of them. */}
          <div
            ref={list}
            id="docs-search-results"
            role="listbox"
            aria-label="Results"
            onTouchMove={() => input.current?.blur()}
            className={`min-h-0 flex-1 overflow-y-auto overscroll-contain p-1.5 ${hits.length > 0 ? '' : 'hidden'}`}
          >
            {hits.map((h, i) => (
              <a
                key={h.entry.href}
                id={`docs-hit-${i}`}
                role="option"
                tabIndex={-1}
                aria-selected={i === selected}
                href={h.entry.href}
                onMouseMove={() => setSelected(i)}
                onClick={(e) => {
                  // Another tab or window, as any link.
                  if (e.metaKey || e.ctrlKey || e.shiftKey) return;
                  e.preventDefault();
                  go(h.entry.href);
                }}
                className={`block rounded-md px-3 py-2.5 ${i === selected ? 'bg-d-hover' : ''}`}
              >
                <span className="block text-[14px] font-medium text-d-text">
                  {h.entry.heading === h.entry.page ? (
                    <Marked text={h.entry.page} terms={terms} />
                  ) : (
                    <>
                      <span className="text-d-muted">{h.entry.page} /</span> <Marked text={h.entry.heading} terms={terms} />
                    </>
                  )}
                </span>
                <span className="mt-0.5 block text-[13px] leading-snug text-d-muted">
                  <Marked text={h.snippet} terms={terms} />
                </span>
              </a>
            ))}
          </div>
          {hits.length === 0 && (
            <p role="status" className="px-4 py-5 text-[14px] text-d-muted">
              {!asked ? 'Look for a feature, a language or a setting.' : entries === null ? 'Loading…' : 'Nothing has every word. Try fewer.'}
            </p>
          )}

          <div aria-hidden className="hidden shrink-0 gap-4 border-t border-d-line-soft px-4 py-2.5 text-[12px] text-d-muted sm:flex">
            <Hint keys={['↑', '↓']}>choose</Hint>
            <Hint keys={['↵']}>open</Hint>
            <Hint keys={['esc']}>close</Hint>
          </div>
        </div>
      </dialog>
    </>
  );
}
