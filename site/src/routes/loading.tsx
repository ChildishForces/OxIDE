import type { JSX } from 'react';

/**
 * Shown under the site's bar while a page takes its time (over 0.1 s): the
 * icon with light passing over its glass, and a line running under it. The
 * header's own copy of the icon, so it's here at once.
 */
export default function Loading(): JSX.Element {
  return (
    <div role="status" className="loading flex min-h-[calc(100dvh-var(--bar))] flex-col items-center justify-center gap-7 px-page pb-[var(--bar)]">
      <span className="loading-icon relative block h-12 w-12">
        <img src="/brand/oxide-64.png" alt="" width={48} height={48} className="h-12 w-12" />
        <span aria-hidden className="loading-glint absolute inset-0 overflow-hidden" />
      </span>
      <span aria-hidden className="loading-line relative block h-0.5 w-28 overflow-hidden rounded-full bg-ox-line-soft" />
      <span className="sr-only">Loading…</span>
    </div>
  );
}
