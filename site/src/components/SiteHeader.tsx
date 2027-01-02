import { useEffect, useState, type JSX } from 'react';
import { Link, useRouter } from '@ossido-labs/ossido';
import type { Release } from '@ossido-labs/ossido/types';

import release from '../../content/release.json';
import { useStillPage } from '../lib/still-page.ts';
import { DownloadButton } from './DownloadButton.tsx';
import { GitHubLink } from './GitHubLink.tsx';

export const NAV = [
  { href: '/docs', label: 'Documentation' },
  { href: '/plugins', label: 'Plugins' },
  { href: '/changelog', label: 'Changelog' },
  { href: '/download', label: 'Download' },
];

/**
 * The site's bar, as every header draws it, with a hairline under it (its
 * colour is each header's own: white with some alpha over the site's glass).
 */
export const BAR = 'sticky top-0 z-40 border-b pt-[var(--safe-top)]';

/**
 * The site header's frosted glass, shared by its phone menu so the two read
 * as one sheet. (On a layer of its own, not the header: a backdrop filter on
 * the header would stop the menu inside it blurring what's behind.)
 */
const FROST = 'frost bg-ox-bg/70 backdrop-blur-xl backdrop-saturate-150';
// Its lines and highlights are white with some alpha, not the page's greys, so
// they read the same over whatever colour of the hero is behind the glass.

/** OxIDE's icon and wordmark, home. */
export function HomeLink(): JSX.Element {
  return (
    <Link href="/" className="flex shrink-0 items-center gap-3 text-ox-text" aria-label="OxIDE home">
      {/* A 36 px icon, legible at a glance. */}
      <img src="/brand/oxide-64.png" alt="" width={36} height={36} className="h-9 w-9" />
      <span className="wordmark text-[17px]">OxIDE</span>
    </Link>
  );
}

/** The site's sections as capsules, the current one lit. */
export function SiteNav({ className = '' }: { className?: string }): JSX.Element {
  const { pathname } = useRouter();
  return (
    <nav className={`flex items-center gap-1 text-[15px] ${className}`}>
      {NAV.map(({ href, label }) => {
        const active = pathname === href || pathname.startsWith(`${href}/`);
        return (
          <Link
            key={href}
            href={href}
            aria-current={active ? 'page' : undefined}
            className={`rounded-full px-3.5 py-1.5 whitespace-nowrap transition-colors ${
              active ? 'bg-white/10 text-ox-text' : 'text-ox-dim hover:bg-white/[0.06] hover:text-ox-text'
            }`}
          >
            {label}
          </Link>
        );
      })}
    </nav>
  );
}

/** The menu's button: three lines that become a cross. */
export function MenuButton({ open, onClick, className = '' }: { open: boolean; onClick: () => void; className?: string }): JSX.Element {
  const line = 'absolute left-1/2 h-[1.5px] w-[18px] -translate-x-1/2 rounded-full bg-current transition-all duration-200';
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={open ? 'Close the menu' : 'Open the menu'}
      aria-expanded={open}
      className={`relative h-10 w-10 rounded-full text-ox-text transition-colors hover:bg-white/10 active:bg-white/15 ${open ? 'bg-white/[0.08]' : ''} ${className}`}
    >
      <span className={`${line} ${open ? 'top-1/2 rotate-45' : 'top-[14px]'}`} />
      <span className={`${line} top-1/2 ${open ? 'opacity-0' : ''}`} />
      <span className={`${line} ${open ? 'top-1/2 -rotate-45' : 'top-[25px]'}`} />
    </button>
  );
}

/**
 * The site's sections on a phone: a sheet under the bar, a large row each,
 * with the download at the foot. Closes on a choice, Escape, or the screen
 * growing wide enough for the bar's own.
 */
function MobileMenu({ open, close }: { open: boolean; close: () => void }): JSX.Element {
  const { pathname } = useRouter();
  return (
    <div
      id="site-menu"
      inert={!open}
      className={`absolute inset-x-0 top-full h-[calc(100dvh-var(--bar))] overflow-y-auto border-t border-white/[0.12] ${FROST} transition-[opacity,visibility] duration-200 md:hidden ${
        open ? 'visible opacity-100' : 'invisible opacity-0'
      }`}
    >
      <nav aria-label="Site" className="flex min-h-full flex-col px-page pt-3 pb-[max(2rem,env(safe-area-inset-bottom))]">
        <ul>
          {NAV.map(({ href, label }) => {
            const active = pathname === href || pathname.startsWith(`${href}/`);
            return (
              <li key={href} className="border-b border-white/[0.08]">
                <Link
                  href={href}
                  onClick={close}
                  aria-current={active ? 'page' : undefined}
                  className={`flex items-center justify-between py-4 text-[20px] font-medium tracking-tight ${
                    active ? 'text-ox-text' : 'text-ox-dim'
                  }`}
                >
                  {label}
                  {active ? (
                    <span className="h-1.5 w-1.5 rounded-full bg-ox-blue" aria-hidden />
                  ) : (
                    <svg viewBox="0 0 16 16" aria-hidden className="h-4 w-4 text-ox-muted" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
                      <path d="M6 3.5 10.5 8 6 12.5" />
                    </svg>
                  )}
                </Link>
              </li>
            );
          })}
        </ul>
        <div className="mt-auto pt-10">
          <DownloadButton release={release as Release} large />
        </div>
      </nav>
    </div>
  );
}

/**
 * On the home page the hero's background runs up under the bar: clear at the
 * top, it frosts (and gets its hairline) once the page scrolls under it or its
 * menu opens. On iOS it's always solid, in the status bar's colour
 * (global.css). On a phone the sections are behind the menu's button.
 */
export function SiteHeader(): JSX.Element {
  const { pathname } = useRouter();
  const home = pathname === '/';
  const [scrolled, setScrolled] = useState(false);
  const [menu, setMenu] = useState(false);
  useEffect(() => {
    if (!home) return;
    const sync = () => setScrolled(window.scrollY > 4);
    sync();
    window.addEventListener('scroll', sync, { passive: true });
    return () => window.removeEventListener('scroll', sync);
  }, [home]);

  // Another page: the menu's done.
  useEffect(() => setMenu(false), [pathname]);

  // Open: the page under it stays still; Escape or a wide screen closes it.
  useStillPage(menu);
  useEffect(() => {
    if (!menu) return;
    const wide = window.matchMedia('(min-width: 768px)');
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setMenu(false);
    const onWide = () => wide.matches && setMenu(false);
    window.addEventListener('keydown', onKey);
    wide.addEventListener('change', onWide);
    return () => {
      window.removeEventListener('keydown', onKey);
      wide.removeEventListener('change', onWide);
    };
  }, [menu]);

  const clear = home && !scrolled && !menu;
  return (
    <header className={`site-bar ${BAR} transition-[border-color] duration-200 ${clear ? 'border-transparent' : 'border-white/[0.08]'}`}>
      <div aria-hidden className={`absolute inset-0 -z-10 ${FROST} transition-opacity duration-200 ${clear ? 'opacity-0' : 'opacity-100'}`} />
      <div className="mx-auto flex h-16 max-w-bar items-center gap-6 px-page">
        <HomeLink />
        <SiteNav className="ml-auto hidden md:flex" />
        <div className="-mr-2 ml-auto flex items-center gap-1 md:ml-0">
          <GitHubLink className="flex" />
          <MenuButton open={menu} onClick={() => setMenu(!menu)} className="md:hidden" />
        </div>
      </div>
      <MobileMenu open={menu} close={() => setMenu(false)} />
    </header>
  );
}
