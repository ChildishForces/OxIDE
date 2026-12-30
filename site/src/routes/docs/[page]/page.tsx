import type { JSX } from 'react';
import { Link } from '@ossido-labs/ossido';
import type { DocLink, DocPageProps } from '@ossido-labs/ossido/types';

import { PageHead } from '../../../components/PageHead.tsx';
import { DocsSidebar } from '../../../components/docs/DocsSidebar.tsx';
import { groupAnchor } from '../../../lib/docs.ts';
import { OnThisPage } from '../../../components/docs/OnThisPage.tsx';
import { DocBody } from '../../../components/docs/DocBody.tsx';
import { longDate } from '../../../lib/dates.ts';

function Neighbour({ link, side }: { link: DocLink | null; side: 'previous' | 'next' }): JSX.Element {
  if (!link) return <span />;
  return (
    <Link
      href={`/docs/${link.id}`}
      className={`group flex flex-col gap-1 rounded border border-d-line-soft px-5 py-4 transition-colors hover:border-d-accent ${
        side === 'next' ? 'items-end text-right' : ''
      }`}
    >
      <span className="text-[13px] text-d-muted">{side === 'next' ? 'Next' : 'Previous'}</span>
      <span className="font-[550] text-d-text">
        {side === 'previous' && <span className="text-d-accent">← </span>}
        {link.title}
        {side === 'next' && <span className="text-d-accent"> →</span>}
      </span>
    </Link>
  );
}

export default function DocPage({ id, title, group, summary, html, toc, modified, nav, previous, next }: DocPageProps): JSX.Element {
  return (
    <div className="flex">
      <PageHead
        title={`${title} | OxIDE Documentation`}
        description={summary}
      />

      <DocsSidebar nav={nav} current={id} />

      <div className="flex min-w-0 flex-1 justify-center gap-8 px-page sm:px-[max(2rem,env(safe-area-inset-left),env(safe-area-inset-right))]">
        <main className="min-w-0 max-w-[860px] flex-1 pb-20 pt-6">
          <nav aria-label="Breadcrumbs" className="text-[15px] text-d-muted">
            <Link href={`/docs#${groupAnchor(group)}`} className="d-link !text-d-muted !border-d-line">
              {group}
            </Link>
            <span className="mx-1 text-d-faint">/</span>
            <span className="text-d-text">{title}</span>
          </nav>

          <h1 className="mt-14 text-[clamp(32px,4vw,43px)] font-[550] leading-[1.14] tracking-[-0.015em] text-d-text">
            {title}
          </h1>
          <p className="mt-5 text-[14px] text-d-muted">Last modified: {longDate(modified)}</p>
          <p className="mt-8 text-[20px] font-light leading-[30px] text-d-text">{summary}</p>

          <div className="mt-8">
            <DocBody id={id} html={html} />
          </div>

          <p className="mt-16 text-[13px] text-d-muted">
            Shortcuts here are OxIDE's defaults (IntelliJ's macOS keymap). In OxIDE, Help ▸ OxIDE Documentation shows this
            page with your own.
          </p>
          <div className="mt-6 grid gap-4 sm:grid-cols-2">
            <Neighbour link={previous} side="previous" />
            <Neighbour link={next} side="next" />
          </div>
        </main>

        <aside className="hidden w-[230px] shrink-0 xl:block">
          <div className="sticky top-[var(--bar)] max-h-[calc(100vh-var(--bar))] overflow-y-auto py-6">
            <OnThisPage title={title} toc={toc} />
          </div>
        </aside>
      </div>
    </div>
  );
}
