import type { JSX } from 'react';
import { Link } from '@ossido-labs/ossido';

export function SiteFooter(): JSX.Element {
  return (
    <footer className="border-t border-ox-line-soft">
      <div className="mx-auto flex max-w-bar flex-col gap-3 px-page py-8 text-sm text-ox-muted sm:flex-row sm:items-center">
        <div className="flex shrink-0 items-center gap-2">
          <img src="/brand/oxide-64.png" alt="" width={18} height={18} className="h-[18px] w-[18px] opacity-80" />
          <span>OxIDE: an IDE written in Rust.</span>
        </div>
        <nav className="flex flex-wrap gap-x-5 gap-y-2 sm:ml-auto sm:justify-end">
          <Link href="/docs" className="hover:text-ox-text">
            Documentation
          </Link>
          <Link href="/docs/getting-started" className="hover:text-ox-text">
            Getting started
          </Link>
          <Link href="/plugins" className="hover:text-ox-text">
            Plugins
          </Link>
          <Link href="/benchmarks" className="hover:text-ox-text">
            Benchmarks
          </Link>
          <Link href="/changelog" className="hover:text-ox-text">
            Changelog
          </Link>
          <Link href="/download" className="hover:text-ox-text">
            Download
          </Link>
        </nav>
      </div>
    </footer>
  );
}
