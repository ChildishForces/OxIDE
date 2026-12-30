import { useEffect, useState, type JSX } from 'react';
import type { DocHeading } from '@ossido-labs/ossido/types';

/**
 * The page and its sections, as RustRover's documentation lists them beside
 * the page: the one being read marked with a blue bar as you scroll.
 */
export function OnThisPage({ title, toc }: { title: string; toc: DocHeading[] }): JSX.Element | null {
  const [active, setActive] = useState<string>('');

  useEffect(() => {
    setActive('');
    const headings = toc
      .map((h) => document.getElementById(h.anchor))
      .filter((el): el is HTMLElement => el !== null);
    // The last heading above a line a fifth of the way down the window.
    const update = () => {
      const line = window.innerHeight / 5;
      let current = '';
      for (const el of headings) {
        if (el.getBoundingClientRect().top <= line) current = el.id;
        else break;
      }
      setActive(current);
    };
    update();
    window.addEventListener('scroll', update, { passive: true });
    window.addEventListener('resize', update);
    return () => {
      window.removeEventListener('scroll', update);
      window.removeEventListener('resize', update);
    };
  }, [toc]);

  if (toc.length < 2) return null;
  const rows = [{ level: 1, text: title, anchor: '' }, ...toc];
  return (
    <nav aria-label="On this page" className="text-[13px] leading-5">
      <ul className="border-l border-d-line-soft">
        {rows.map((h) => {
          const on = h.anchor === active;
          const indent = h.level >= 4 ? 'pl-12' : h.level === 3 ? 'pl-8' : 'pl-4';
          return (
            <li key={h.anchor || 'top'}>
              <a
                href={h.anchor ? `#${h.anchor}` : '#'}
                onClick={
                  h.anchor
                    ? undefined
                    : (e) => {
                        e.preventDefault();
                        window.scrollTo({ top: 0 });
                        history.replaceState(null, '', window.location.pathname);
                      }
                }
                aria-current={on ? 'location' : undefined}
                className={`-ml-px block border-l-2 py-2 pr-2 transition-colors ${indent} ${
                  on ? 'border-d-accent text-d-text' : 'border-transparent text-d-muted hover:text-d-text'
                }`}
              >
                {h.text}
              </a>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}
