import { useEffect, useRef, useState, type JSX } from 'react';
import { Link } from '@ossido-labs/ossido';
import type { DocGroup } from '@ossido-labs/ossido/types';

import { NAV } from '../SiteHeader.tsx';
import { useSidebar } from './SidebarContext.tsx';
import { ThemeToggle } from './ThemeToggle.tsx';

function Triangle({ open }: { open: boolean }): JSX.Element {
  return (
    <svg
      viewBox="0 0 8 8"
      aria-hidden
      className={`h-2 w-2 shrink-0 fill-current transition-transform duration-100 ${open ? 'rotate-90' : ''}`}
    >
      <path d="M2 0.5 6.5 4 2 7.5z" />
    </svg>
  );
}

/**
 * Every page as RustRover's documentation's tree: each group a node that
 * opens and closes (the current page's open), the current page a blue row.
 */
export function DocsSidebar({ nav, current }: { nav: DocGroup[]; current: string | null }): JSX.Element {
  const { open: shown, setOpen: setShown } = useSidebar();
  const currentGroup = nav.find((g) => g.pages.some((p) => p.id === current))?.title ?? null;
  const [open, setOpen] = useState<Set<string>>(() => new Set(currentGroup ? [currentGroup] : []));
  const list = useRef<HTMLElement>(null);

  // A page opened elsewhere opens its group; its row is brought into view.
  useEffect(() => {
    if (currentGroup) setOpen((o) => (o.has(currentGroup) ? o : new Set(o).add(currentGroup)));
    setShown(false);
    const row = list.current?.querySelector('[aria-current=page]');
    if (row instanceof HTMLElement) row.scrollIntoView({ block: 'nearest' });
  }, [current, currentGroup, setShown]);

  const toggle = (title: string) =>
    setOpen((o) => {
      const n = new Set(o);
      if (n.has(title)) n.delete(title);
      else n.add(title);
      return n;
    });

  return (
    <>
      {shown && (
        <button
          type="button"
          aria-label="Hide the pages"
          onClick={() => setShown(false)}
          className="fixed inset-0 top-[var(--bar)] z-20 bg-black/40 lg:hidden"
        />
      )}
      <nav
        ref={list}
        aria-label="Documentation"
        className={`fixed bottom-0 left-0 top-[var(--bar)] z-30 w-[calc(300px+env(safe-area-inset-left))] max-w-[85vw] overflow-y-auto border-r border-d-line-soft bg-d-sidebar py-3 pl-[env(safe-area-inset-left)] text-[13px] leading-5 lg:sticky lg:z-0 lg:block lg:h-[calc(100vh-var(--bar))] lg:max-w-none ${
          shown ? 'block' : 'hidden'
        }`}
      >
        <ul>
          {nav.map((group) => {
            const isOpen = open.has(group.title);
            return (
              <li key={group.title}>
                <button
                  type="button"
                  aria-expanded={isOpen}
                  onClick={() => toggle(group.title)}
                  className={`flex w-full items-center gap-2.5 py-2 pl-6 pr-4 text-left text-d-text transition-colors hover:bg-d-hover ${
                    isOpen ? 'bg-d-open' : ''
                  }`}
                >
                  <Triangle open={isOpen} />
                  {group.title}
                </button>
                {isOpen && (
                  <ul className="bg-d-open/40">
                    {group.pages.map((p) => {
                      const active = p.id === current;
                      return (
                        <li key={p.id}>
                          <Link
                            href={`/docs/${p.id}`}
                            aria-current={active ? 'page' : undefined}
                            onClick={() => setShown(false)}
                            className={`block py-2 pl-[54px] pr-4 transition-colors ${
                              active ? 'bg-d-accent text-white' : 'text-d-text hover:bg-d-hover'
                            }`}
                          >
                            {p.title}
                          </Link>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </li>
            );
          })}
        </ul>
        <div className="mt-4 flex items-center gap-2 border-t border-d-line-soft px-4 pt-3 text-d-text md:hidden">
          <div className="rounded-md bg-d-bar">
            <ThemeToggle />
          </div>
          Theme
        </div>
        {/* The site's other sections: the bar has no room for them until the page list is beside the page. */}
        <ul className="mt-3 border-t border-d-line-soft pt-3 lg:hidden">
          <li className="px-6 pb-1 text-[11px] font-semibold uppercase tracking-wider text-d-muted">Site</li>
          {NAV.filter((n) => n.href !== '/docs').map(({ href, label }) => (
            <li key={href}>
              <Link href={href} className="block py-2 pl-6 pr-4 text-d-text transition-colors hover:bg-d-hover">
                {label}
              </Link>
            </li>
          ))}
        </ul>
      </nav>
    </>
  );
}
