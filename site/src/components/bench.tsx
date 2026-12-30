import type { JSX, ReactNode } from 'react';

import {
  LIMIT,
  NAMES,
  PROJECTS,
  VERSIONS,
  gb,
  mb,
  run,
  secs,
  type BarGroup,
  type Ide,
  type Mode,
  type Project,
  type Run,
} from '../lib/benchmarks.ts';

/** The pieces the benchmarks are drawn with: figures, bars and tables. */

/** OxIDE in the site's blue; the others a quiet grey, each named on its row. */
const bar = (ide: Ide): string => (ide === 'oxide' ? 'bg-data-oxide' : 'bg-data-other');
const name = (ide: Ide): string => (ide === 'oxide' ? 'font-medium text-ox-text' : 'text-ox-dim');

/** A group's bars: a row for each IDE, its name, its bar and its value. */
function BarRows({
  group: g,
  max,
  format,
  label,
  missing = 'No figure',
}: {
  group: BarGroup;
  max: number;
  format: (v: number) => string;
  label: string;
  missing?: string;
}): JSX.Element {
  return (
    <div className="flex flex-col gap-2">
      {g.ides.map((ide) => {
        const v = g.values[ide];
        const text = v == null ? missing : format(v);
        return (
          <div
            key={ide}
            title={`${NAMES[ide]}: ${text} (${label.toLowerCase()}, ${g.title})`}
            className="grid grid-cols-[88px_1fr] items-center gap-3"
          >
            <span className={`text-sm ${name(ide)}`}>{NAMES[ide]}</span>
            <span className="flex min-w-0 items-center gap-2.5">
              {v == null ? null : (
                <span
                  className={`h-5 shrink-0 rounded-r-[4px] ${bar(ide)}`}
                  style={{ width: `max(2px, calc((100% - 72px) * ${v / max}))` }}
                />
              )}
              <span className={`whitespace-nowrap text-sm tabular-nums ${v == null ? 'text-ox-muted' : 'text-ox-label'}`}>{text}</span>
            </span>
          </div>
        );
      })}
    </div>
  );
}

/** A figure to lead with, and the bars it comes from: OxIDE's, large, over every IDE's. */
export function Measure({
  group: g,
  label,
  format,
  children,
}: {
  group: BarGroup;
  /** What it measures. */
  label: string;
  format: (v: number) => string;
  /** What to make of it. */
  children: ReactNode;
}): JSX.Element {
  return (
    <div>
      <h3 className="text-[15px] font-medium text-ox-text">{label}</h3>
      <div className="type-caption mt-0.5 text-ox-muted">{g.title}</div>
      <div className="type-section mt-5 text-white tabular-nums">{format(g.values.oxide ?? 0)}</div>
      <div className="mt-6" role="group" aria-label={`${label}, ${g.title}`}>
        <BarRows group={g} max={Math.max(...g.ides.map((i) => g.values[i] ?? 0))} format={format} label={label} />
      </div>
      <p className="mt-5 text-[15px] leading-relaxed text-ox-dim">{children}</p>
    </div>
  );
}

/** One measure for each IDE, in groups (a project, say): bars from a shared baseline, the value at each tip. */
export function Bars({
  groups,
  format,
  label,
  missing = 'No figure',
}: {
  groups: ReadonlyArray<BarGroup>;
  format: (v: number) => string;
  /** What the bars measure, for screen readers and the tooltip. */
  label: string;
  /** What a null value says. */
  missing?: string;
}): JSX.Element {
  const max = Math.max(...groups.flatMap((g) => g.ides.map((i) => g.values[i] ?? 0)));
  return (
    <div className="flex flex-col gap-6" role="group" aria-label={label}>
      {groups.map((g) => (
        <div key={g.title}>
          <div className="mb-2.5 text-[13px] text-ox-muted">{g.title}</div>
          <BarRows group={g} max={max} format={format} label={label} missing={missing} />
        </div>
      ))}
    </div>
  );
}

/** Settled: the figure; not: a dash (the table's note says why). */
const ifReady = (f: (r: Run) => string) => (r: Run) => (r.ready == null ? '–' : f(r));

/** Every measure for one project and mode, as a table. */
export function ResultsTable({ project, mode }: { project: Project; mode: Mode }): JSX.Element {
  const ides = PROJECTS[project].ides;
  const runs = ides.map((i) => run(project, mode, i));
  const unsettled = runs.some((r) => r.ready == null);
  const rows: ReadonlyArray<[string, (r: Run) => string]> = [
    ['Window on screen', (r) => secs(r.window)],
    ['Ready', (r) => (r.ready == null ? `Not by ${LIMIT / 60} min` : secs(r.ready))],
    ['CPU time to get ready', ifReady((r) => `${Math.round(r.cpu).toLocaleString('en')} CPU·s`)],
    ['Energy to get ready', ifReady((r) => `${Math.round(r.energy).toLocaleString('en')} J`)],
    ['Peak memory', (r) => gb(r.peak, 2)],
    ['Memory when ready', ifReady((r) => gb(r.ready_mem ?? 0, 2))],
    ['Memory after a minute at rest', (r) => gb(r.idle_mem, 2) + (r.ready == null ? '*' : '')],
    ['CPU at rest', (r) => `${(r.idle_cpu * 100).toFixed(1)} % of a core` + (r.ready == null ? '*' : '')],
    ['Wake-ups at rest', (r) => `${Math.round(r.wakeups)} a second` + (r.ready == null ? '*' : '')],
    ['Processes', (r) => String(Math.round(r.procs))],
    ['Threads', (r) => String(Math.round(r.threads))],
    ['Written to disk', (r) => mb(r.written)],
  ];
  return (
    <div>
      <div className="overflow-x-auto rounded-xl border border-ox-line-soft bg-ox-card">
        <table className="w-full min-w-[560px] text-left text-sm">
          <thead>
            <tr className="border-b border-ox-line-soft">
              <th className="px-4 py-3 font-medium text-ox-muted" />
              {ides.map((i, n) => (
                <th key={i} className="px-4 py-3 font-medium text-ox-text">
                  {NAMES[i]} <span className="font-normal text-ox-muted">{VERSIONS[i]}</span>
                  <span className="block text-xs font-normal text-ox-muted">
                    {runs[n].runs === 1 ? 'one run' : `median of ${runs[n].runs} runs`}
                  </span>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(([label, f]) => (
              <tr key={label} className="border-b border-ox-line-soft last:border-b-0">
                <th scope="row" className="px-4 py-2.5 font-normal text-ox-dim">
                  {label}
                </th>
                {runs.map((r, n) => (
                  <td key={ides[n]} className="px-4 py-2.5 tabular-nums text-ox-label">
                    {f(r)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {unsettled ? (
        <p className="mt-2 text-sm text-ox-muted">
          * Never settled, so over its last minute instead, at {LIMIT / 60} minutes.
        </p>
      ) : null}
    </div>
  );
}
