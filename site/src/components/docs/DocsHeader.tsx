import type { JSX } from 'react';
import release from '../../../content/release.json';
import { GitHubLink } from '../GitHubLink.tsx';
import { BAR, HomeLink, SiteNav } from '../SiteHeader.tsx';
import { DocsSearch } from './DocsSearch.tsx';
import { ThemeToggle } from './ThemeToggle.tsx';
import { useSidebar } from './SidebarContext.tsx';

/**
 * The documentation's bar, in the site's style (the main header's bar, home
 * link and sections), with the documentation's own parts: the pages' menu on
 * small screens, the version, the theme, and search.
 */
export function DocsHeader(): JSX.Element {
  const { open, setOpen } = useSidebar();
  // Solid: the documentation's pages can be light, and they'd show through.
  return (
    <header className={`${BAR} border-ox-line-soft bg-ox-bg text-ox-text`}>
      <div className="flex h-16 items-center gap-3 pl-[max(0.75rem,env(safe-area-inset-left))] pr-[max(1rem,env(safe-area-inset-right))] sm:gap-5 sm:pl-[max(1.25rem,env(safe-area-inset-left))]">
        <button
          type="button"
          onClick={() => setOpen(!open)}
          aria-label={open ? 'Hide the pages' : 'Show the pages'}
          aria-expanded={open}
          className="flex h-9 w-9 items-center justify-center rounded-full text-ox-dim transition-colors hover:bg-ox-shell/60 hover:text-ox-text lg:hidden"
        >
          <svg viewBox="0 0 20 20" aria-hidden className="h-5 w-5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
            <path d="M3 5.5h14M3 10h14M3 14.5h14" />
          </svg>
        </button>
        <div className="flex shrink-0 items-center gap-2.5">
          <HomeLink />
          <span className="hidden text-[15px] text-ox-muted sm:inline">{release.version}</span>
        </div>
        <div className="ml-1 hidden md:block">
          <ThemeToggle />
        </div>
        <div className="ml-auto">
          <DocsSearch />
        </div>
        <SiteNav className="hidden lg:flex" />
        <GitHubLink className="-ml-2 hidden md:flex" />
      </div>
    </header>
  );
}
