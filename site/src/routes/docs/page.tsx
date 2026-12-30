import { useEffect, type JSX } from 'react';
import { Link } from '@ossido-labs/ossido';
import type { DocGroup, DocLink, OssidoPage } from '@ossido-labs/ossido/types';

import { PageHead } from '../../components/PageHead.tsx';
import { DocsSidebar } from '../../components/docs/DocsSidebar.tsx';
import { groupAnchor } from '../../lib/docs.ts';

/** A page as one of RustRover's documentation's cards: its title, what it covers, an arrow. */
function Card({ id, title, summary }: DocLink): JSX.Element {
  return (
    <Link
      href={`/docs/${id}`}
      className="group flex items-center gap-5 rounded border border-d-line px-6 py-5 transition-colors hover:border-d-accent"
    >
      <span className="min-w-0 flex-1">
        <span className="block text-[20px] font-[550] leading-7 text-d-text">{title}</span>
        <span className="mt-2 line-clamp-3 block text-[16px] leading-6 text-d-muted">{summary}</span>
      </span>
      <svg viewBox="0 0 20 12" aria-hidden className="h-3 w-5 shrink-0 text-d-accent transition-transform group-hover:translate-x-1">
        <path d="M0 6h17M12.5 1.5 17 6l-4.5 4.5" fill="none" stroke="currentColor" strokeWidth="1.8" />
      </svg>
    </Link>
  );
}

function Group({ group }: { group: DocGroup }): JSX.Element {
  return (
    <section id={groupAnchor(group.title)} className="mt-16">
      <h2 className="text-[clamp(26px,3vw,35px)] font-[550] leading-[1.2] tracking-[-0.01em] text-d-text">{group.title}</h2>
      <div className="mt-8 grid gap-5 md:grid-cols-2">
        {group.pages.map((p) => (
          <Card key={p.id} {...p} />
        ))}
      </div>
    </section>
  );
}

const DocsIndex: OssidoPage<'/docs'> = ({ groups }) => {
  // A group asked for in the address (a page's breadcrumb): scroll to it once drawn.
  useEffect(() => {
    const hash = decodeURIComponent(window.location.hash.slice(1));
    if (hash) document.getElementById(hash)?.scrollIntoView();
  }, []);
  return (
    <div className="flex">
      <PageHead
        title="OxIDE Documentation"
        description="OxIDE's documentation: every feature, language, setting and shortcut."
      />
      <DocsSidebar nav={groups} current={null} />
      <main className="min-w-0 flex-1 px-page pb-24 pt-20 sm:px-[max(2rem,env(safe-area-inset-left),env(safe-area-inset-right))] lg:px-12">
        <div className="mx-auto max-w-[1100px]">
          <h1 className="text-[clamp(32px,4vw,43px)] font-[550] leading-[1.14] tracking-[-0.015em] text-d-text">
            OxIDE Documentation
          </h1>
          <p className="mt-6 max-w-[48ch] text-[clamp(20px,2.4vw,28px)] font-light leading-[1.4] text-d-text">
            Everything OxIDE does, with its default shortcuts. New here? Start with{' '}
            <Link href="/docs/getting-started" className="d-link">
              Getting started
            </Link>
            .
          </p>
          {groups.map((g) => (
            <Group key={g.title} group={g} />
          ))}
        </div>
      </main>
    </div>
  );
};

export default DocsIndex;
