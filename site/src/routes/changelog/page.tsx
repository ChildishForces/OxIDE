import { Link } from '@ossido-labs/ossido';
import type { OssidoPage } from '@ossido-labs/ossido/types';

import { PageHead } from '../../components/PageHead.tsx';
import { Tag } from '../../components/ui.tsx';
import { CHANGELOG } from '../../lib/changelog.ts';
import { longDate } from '../../lib/dates.ts';

/** What's new in each release, newest first, along a timeline. */
const ChangelogPage: OssidoPage<'/changelog'> = () => {
  return (
    <main className="mx-auto max-w-[1000px] px-page py-20">
      <PageHead
        title="Changelog · OxIDE"
        description="What's new in each release of OxIDE."
      />

      <h1 className="type-page text-white">Changelog</h1>
      <p className="mt-4 type-lead max-w-measure text-ox-dim">
        What's new in each release of OxIDE.{' '}
        <Link href="/download" className="text-ox-link hover:underline">
          Download the latest
        </Link>
        .
      </p>

      <ol className="mt-14 border-l border-ox-line-soft">
        {CHANGELOG.map((r, i) => (
          <li key={r.version} className="relative pb-14 pl-8 last:pb-0 sm:pl-12">
            {/* The release's mark on the timeline; the newest is lit. */}
            <span
              aria-hidden
              className={`absolute -left-[5px] top-3 h-[9px] w-[9px] rounded-full ring-4 ring-ox-bg ${i === 0 ? 'bg-ox-blue' : 'bg-ox-line'}`}
            />
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <h2 id={`v${r.version}`} className="text-2xl font-semibold tracking-tight text-white">
                {r.version}
              </h2>
              {r.channel && (
                <Tag small>{r.channel}</Tag>
              )}
              <time dateTime={r.date} className="text-sm text-ox-muted">
                {longDate(r.date)}
              </time>
            </div>
            <div className="mt-4 rounded-panel border border-ox-line-soft bg-ox-card p-6 sm:p-8">
              <p className="text-[17px] leading-relaxed text-ox-label">{r.summary}</p>
              {r.changes?.map((c) => (
                <section key={c.heading} className="mt-6">
                  <h3 className="text-sm font-semibold uppercase tracking-wide text-ox-muted">{c.heading}</h3>
                  <ul className="mt-2 list-disc space-y-1.5 pl-5 leading-relaxed text-ox-dim marker:text-ox-faint">
                    {c.items.map((item) => (
                      <li key={item}>{item}</li>
                    ))}
                  </ul>
                </section>
              ))}
            </div>
          </li>
        ))}
      </ol>
    </main>
  );
};

export default ChangelogPage;
