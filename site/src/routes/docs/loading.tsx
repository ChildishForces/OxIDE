import type { JSX } from 'react';

/** A line of text to come. */
function Line({ className }: { className: string }): JSX.Element {
  return <div className={`rounded bg-d-line-soft ${className}`} />;
}

/** The tree's rows, by how wide their titles are, in percent. */
const ROWS = [46, 62, 38, 54, 70, 44, 58, 34, 50];

/**
 * A page of the documentation while it takes its time (over 0.1 s): its
 * shape, in the docs' theme, where its parts will be (docs/[page]/page.tsx),
 * so nothing moves when it comes.
 */
export default function DocsLoading(): JSX.Element {
  return (
    <div role="status" className="loading flex min-h-[calc(100dvh-var(--bar))]">
      <span className="sr-only">Loading…</span>
      <div aria-hidden className="hidden w-[calc(300px+env(safe-area-inset-left))] shrink-0 border-r border-d-line-soft bg-d-sidebar py-3 lg:block">
        {ROWS.map((width, i) => (
          <div key={i} className="flex h-9 items-center pl-11 pr-4">
            <div className="loading-pulse h-2.5 rounded bg-d-line-soft" style={{ width: `${width}%` }} />
          </div>
        ))}
      </div>
      <div aria-hidden className="flex min-w-0 flex-1 justify-center gap-8 px-page sm:px-[max(2rem,env(safe-area-inset-left),env(safe-area-inset-right))]">
        <div className="loading-pulse min-w-0 max-w-[860px] flex-1 pb-20 pt-6">
          <Line className="my-1.5 h-3 w-40" />
          <Line className="mt-16 h-9 w-3/5" />
          <Line className="mt-8 h-3 w-44" />
          <Line className="mt-10 h-4 w-full" />
          <Line className="mt-3.5 h-4 w-4/5" />
          <Line className="mt-12 h-3 w-full" />
          <Line className="mt-3 h-3 w-[94%]" />
          <Line className="mt-3 h-3 w-[97%]" />
          <Line className="mt-3 h-3 w-1/2" />
          <Line className="mt-8 aspect-[16/9] w-full" />
        </div>
        <div className="hidden w-[230px] shrink-0 xl:block" />
      </div>
    </div>
  );
}
