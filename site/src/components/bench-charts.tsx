import { useEffect, useId, useRef, useState, type CSSProperties, type JSX, type KeyboardEvent, type ReactNode } from 'react';

import { NAMES, PROJECTS, gb, run, settled, type Ide, type Mode, type Project, type Run } from '../lib/benchmarks.ts';

/**
 * The benchmarks page's charts. In all of them blue is OxIDE and nothing
 * else, every IDE is named or has a shape of its own, and each mark says its
 * figure when it's pointed at, tapped, or reached with the arrow keys.
 */

/* ── The frame: a chart's readout, and its keys ─────────────────────── */

/** What a mark says: the figure first, then whose it is. */
interface Said {
  value: string;
  name: string;
  detail?: string;
}

/** A mark's attributes: what ChartFrame shows for it, and a screen reader says. */
const says = ({ value, name, detail }: Said) => ({
  'data-mark': '',
  'data-value': value,
  'data-name': name,
  'data-detail': detail ?? '',
  role: 'img',
  'aria-label': `${name}: ${value}${detail ? `, ${detail}` : ''}`,
  tabIndex: -1,
});

/** Half the readout's greatest width, so it stays inside the chart. */
const HALF = 120;

/** A chart, with one readout for all its marks. The arrow keys go through them; Escape puts it away. */
function ChartFrame({ label, className = '', children }: { label: string; className?: string; children: ReactNode }): JSX.Element {
  const frame = useRef<HTMLDivElement>(null);
  const help = useId();
  const [tip, setTip] = useState<(Said & { x: number; y: number }) | null>(null);

  const show = (target: EventTarget) => {
    const box = frame.current;
    const mark = (target as Element).closest<HTMLElement>('[data-mark]');
    if (!box || !mark) {
      setTip(null);
      return;
    }
    const outer = box.getBoundingClientRect();
    const r = mark.getBoundingClientRect();
    const half = Math.min(HALF, outer.width / 2);
    setTip({
      value: mark.dataset.value ?? '',
      name: mark.dataset.name ?? '',
      detail: mark.dataset.detail,
      x: Math.min(Math.max(r.left + r.width / 2 - outer.left, half), outer.width - half),
      y: r.top - outer.top,
    });
  };

  // A tap away from the chart puts the readout away.
  const open = tip !== null;
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !frame.current?.contains(e.target as Node) && setTip(null);
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [open]);

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      setTip(null);
      return;
    }
    const dir = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!dir) return;
    e.preventDefault();
    const marks = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-mark]')];
    const at = marks.indexOf(document.activeElement as HTMLElement);
    marks[at < 0 ? (dir > 0 ? 0 : marks.length - 1) : (at + dir + marks.length) % marks.length]?.focus();
  };

  return (
    <div
      ref={frame}
      role="group"
      aria-label={label}
      aria-describedby={help}
      tabIndex={0}
      className={`relative ${className}`}
      onPointerOver={(e) => show(e.target)}
      // A finger lifting isn't leaving: what it tapped stays up.
      onPointerLeave={(e) => e.pointerType !== 'touch' && setTip(null)}
      onFocus={(e) => show(e.target)}
      onBlur={() => setTip(null)}
      onKeyDown={onKey}
    >
      <p id={help} className="sr-only">
        The arrow keys go through the chart's figures.
      </p>
      {children}
      {tip && (
        <div
          aria-hidden
          className="pointer-events-none absolute z-10 w-max max-w-[240px] -translate-x-1/2 -translate-y-full rounded-snippet border border-ox-line bg-ox-popup px-3 py-2 text-center shadow-snippet"
          style={{ left: tip.x, top: tip.y - 6 }}
        >
          <div className="font-semibold text-white">{tip.value}</div>
          <div className="text-[13px] leading-snug text-ox-label">{tip.name}</div>
          {tip.detail && <div className="text-[13px] leading-snug text-ox-dim">{tip.detail}</div>}
        </div>
      )}
    </div>
  );
}

/* ── Marks ──────────────────────────────────────────────────────────── */

type Shape = 'oxide' | 'own' | 'openidea';

const shapeOf = (ide: Ide): Shape => (ide === 'oxide' || ide === 'openidea' ? ide : 'own');

/** An IDE's dot: OxIDE's blue, the language's own IDE solid, OpenIDEA a ring. */
function Dot({ shape }: { shape: Shape }): JSX.Element {
  const look = {
    oxide: 'bg-data-oxide',
    own: 'bg-data-peer',
    openidea: 'border-[2.5px] border-data-peer bg-ox-card',
  }[shape];
  return <span aria-hidden className={`block h-3 w-3 shrink-0 rounded-full ring-2 ring-ox-card ${look}`} />;
}

/** A dot's place along a plot, with room round it to point at. */
const spot = (at: number, dy = 0): CSSProperties => ({ left: `${at * 100}%`, top: `calc(50% + ${dy}px)` });
const HIT = 'absolute flex h-6 w-6 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full';

/** A key's entry: the mark, and what it stands for. */
function Key({ mark, children }: { mark: ReactNode; children: ReactNode }): JSX.Element {
  return (
    <li className="flex items-center gap-2">
      {mark}
      {children}
    </li>
  );
}

const KEYS = 'flex flex-wrap gap-x-6 gap-y-2 text-sm text-ox-label';

/* ── The whole picture: every IDE as a multiple of OxIDE ────────────── */

interface Measured {
  name: string;
  of: (r: Run) => number | null;
  format: (v: number) => string;
}

const MODES: ReadonlyArray<{ mode: Mode; label: string }> = [
  { mode: 'fresh', label: 'First open' },
  { mode: 'reopen', label: 'Reopening' },
];

/** The scale's ends, as multiples of OxIDE, and its marks. It's logarithmic: twice and half are as far from the line. */
const LOW = 1 / 4;
const HIGH = 24;
const TICKS: ReadonlyArray<[at: number, label: string]> = [
  [1 / 4, '¼'],
  [1 / 2, '½'],
  [1, '1'],
  [2, '2×'],
  [4, '4×'],
  [8, '8×'],
  [16, '16×'],
];
const along = (ratio: number) => Math.log2(ratio / LOW) / Math.log2(HIGH / LOW);

interface Point {
  ide: Ide;
  project: Project;
  ratio: number;
  value: number;
  oxide: number;
  dy: number;
}

/** A measure's points in one lane, nearest first; those that would land on each other are set above and below. */
function lane(m: Measured, mode: Mode, projects: ReadonlyArray<Project>, shape: Shape): Point[] {
  const points = projects
    .flatMap((project) => PROJECTS[project].ides.map((ide) => ({ project, ide, r: run(project, mode, ide) })))
    .filter(({ ide, r }) => shapeOf(ide) === shape && settled(r))
    .flatMap(({ project, ide, r }) => {
      const value = m.of(r);
      const oxide = m.of(run(project, mode, 'oxide'));
      return value == null || !oxide ? [] : [{ project, ide, value, oxide, ratio: value / oxide, dy: 0 }];
    })
    .sort((a, b) => a.ratio - b.ratio);
  const steps = [0, -8, 8];
  let crowd = 0;
  points.forEach((p, i) => {
    crowd = i > 0 && Math.log2(p.ratio / points[i - 1].ratio) < 0.2 ? crowd + 1 : 0;
    p.dy = steps[crowd % 3];
  });
  return points;
}

/** Points by IDE, with each one's projects: `WebStorm: VS Code; Xcode: Vapor`. */
const named = (points: ReadonlyArray<Point>): string =>
  [...new Set(points.map((p) => p.ide))]
    .map((ide) => `${NAMES[ide]}: ${points.filter((p) => p.ide === ide).map((p) => PROJECTS[p.project].name).join(', ')}`)
    .join('; ');

/** `17.4×`, `0.77×`. */
const times = (r: number) => `${r.toFixed(r < 1 ? 2 : 1)}×`;

/**
 * Every other IDE, on every project and measure, by how many times OxIDE's
 * figure it had. Right of the line OxIDE's was lower; left of it, theirs was,
 * and those are named.
 */
export function Overview({ measures, projects }: { measures: ReadonlyArray<Measured>; projects: ReadonlyArray<Project> }): JSX.Element {
  const [mode, setMode] = useState<Mode>('fresh');
  const rows = measures.map((m) => ({ ...m, lanes: (['own', 'openidea'] as const).map((shape) => lane(m, mode, projects, shape)) }));
  const all = rows.flatMap((r) => r.lanes.flat());
  const lower = all.filter((p) => p.ratio > 1).length;

  return (
    <div>
      <div className="flex flex-wrap items-end justify-between gap-x-10 gap-y-6">
        <h2 aria-live="polite" className="type-section max-w-[24ch] text-white">
          OxIDE came out lower in {lower} of {all.length} comparisons
        </h2>
        <div role="group" aria-label="Which run" className="flex rounded-full border border-ox-line p-1">
          {MODES.map((o) => (
            <button
              key={o.mode}
              type="button"
              aria-pressed={mode === o.mode}
              onClick={() => setMode(o.mode)}
              className={`rounded-full px-4 py-2 text-[15px] transition-colors ${
                mode === o.mode ? 'bg-white/10 text-white' : 'text-ox-dim hover:text-ox-text'
              }`}
            >
              {o.label}
            </button>
          ))}
        </div>
      </div>
      <p className="type-lead mt-4 max-w-measure text-ox-dim">
        Each dot is another IDE on one project, placed by how many times OxIDE's figure it had. Lower is better in all five.
        The dots left of the line are where OxIDE doesn't come first.
      </p>

      <div className="mt-10 rounded-panel border border-ox-line-soft bg-ox-card p-5 sm:p-8">
        <ul className={KEYS}>
          <Key mark={<span aria-hidden className="h-4 w-0.5 bg-data-oxide" />}>OxIDE</Key>
          <Key mark={<Dot shape="own" />}>The language's own IDE</Key>
          <Key mark={<Dot shape="openidea" />}>OpenIDEA</Key>
        </ul>
        <ChartFrame label="Every IDE as a multiple of OxIDE" className="mt-8">
          <div className="md:pl-[170px]">
            <div aria-hidden className="relative mx-3 h-6 text-[13px] text-ox-dim">
              <span className="absolute -translate-x-full whitespace-nowrap pr-3" style={{ left: `${along(1) * 100}%` }}>
                OxIDE <span className="hidden sm:inline">is </span>higher
              </span>
              <span className="absolute whitespace-nowrap pl-3" style={{ left: `${along(1) * 100}%` }}>
                OxIDE <span className="hidden sm:inline">is </span>lower
              </span>
            </div>
          </div>
          {rows.map((row) => (
            <div key={row.name} className="grid border-t border-ox-line-soft md:grid-cols-[170px_1fr] md:items-center">
              <div className="pt-3 md:py-2 md:pr-3">
                <h3 className="text-[15px] font-medium text-ox-text">{row.name}</h3>
                {/* Named on the plot where there's room, and here where there isn't. */}
                {row.lanes
                  .flat()
                  .filter((p) => p.ratio < 1)
                  .map((p) => (
                    <p key={`${p.project}-${p.ide}`} className="text-[13px] text-ox-dim lg:hidden">
                      {NAMES[p.ide]} lower: {PROJECTS[p.project].name}
                    </p>
                  ))}
              </div>
              <div className="relative mx-3 flex flex-col justify-center self-stretch py-1">
                {TICKS.map(([t]) => (
                  <span
                    key={t}
                    aria-hidden
                    className={`absolute inset-y-0 -translate-x-1/2 ${t === 1 ? 'w-0.5 bg-data-oxide' : 'w-px bg-ox-line-soft'}`}
                    style={{ left: `${along(t) * 100}%` }}
                  />
                ))}
                {row.lanes.map((points, i) => {
                  const higher = points.filter((p) => p.ratio < 1);
                  return (
                    <div key={i} className="relative h-9">
                      {higher.length > 0 && (
                        <span
                          aria-hidden
                          className="absolute top-1/2 hidden -translate-x-full -translate-y-1/2 whitespace-nowrap pr-3 text-[13px] text-ox-label lg:block"
                          style={{ left: `${along(higher[0].ratio) * 100}%` }}
                        >
                          {named(higher)}
                        </span>
                      )}
                      {points.map((p) => (
                        <span
                          key={`${p.project}-${p.ide}`}
                          className={HIT}
                          style={spot(along(p.ratio), p.dy)}
                          {...says({
                            value: `${times(p.ratio)} OxIDE`,
                            name: `${NAMES[p.ide]}, ${PROJECTS[p.project].name}`,
                            detail: `${row.format(p.value)}, against ${row.format(p.oxide)}`,
                          })}
                        >
                          <Dot shape={shapeOf(p.ide)} />
                        </span>
                      ))}
                    </div>
                  );
                })}
              </div>
            </div>
          ))}
          <div className="border-t border-ox-line-soft md:pl-[170px]">
            <div aria-hidden className="relative mx-3 h-7 text-[13px] tabular-nums text-ox-muted">
              {TICKS.map(([t, label]) => (
                <span key={t} className="absolute top-2 -translate-x-1/2" style={{ left: `${along(t) * 100}%` }}>
                  {label}
                </span>
              ))}
            </div>
          </div>
        </ChartFrame>
        <p className="type-caption mt-6 max-w-[80ch] text-ox-muted">
          Each step along the scale doubles. OpenIDEA with Vapor is left out: it never settled, so its figures don't compare.
        </p>
      </div>
    </div>
  );
}

/* ── First open and reopening, joined ───────────────────────────────── */

/** A project's panel: its name and language over its chart. */
function ProjectPanel({ project, children }: { project: Project; children: ReactNode }): JSX.Element {
  const { title, language } = PROJECTS[project];
  return (
    <div>
      <h4 className="flex items-baseline gap-2 text-[15px] font-medium text-ox-text">
        {title}
        <span className="text-[13px] font-normal text-ox-muted">{language}</span>
      </h4>
      <div className="mt-3 flex flex-col gap-1">{children}</div>
    </div>
  );
}

/** A row: name, plot, figures. On a phone the plot goes under the other two, for its full width. */
const ROW = 'grid grid-cols-[1fr_auto] items-center gap-x-3 max-sm:pb-2 sm:grid-cols-[84px_1fr_auto]';
const PLOT = 'max-sm:order-last max-sm:col-span-2';
const FIGURES = 'whitespace-nowrap text-right text-sm tabular-nums sm:w-[136px]';

const nameOf = (ide: Ide) => `text-sm ${ide === 'oxide' ? 'font-medium text-white' : 'text-ox-dim'}`;

/**
 * A figure on the first open (a dot) and on reopening (a ring), joined, for
 * each IDE on each project: the longer the line, the more of it was a
 * one-off. Each project is on a scale of its own, from nothing.
 */
export function Spans({
  label,
  projects,
  of,
  format,
  needsSettled = false,
  className = '',
}: {
  label: string;
  projects: ReadonlyArray<Project>;
  of: (r: Run) => number | null;
  format: (v: number) => string;
  /** Whether a run that never settled has no figure. */
  needsSettled?: boolean;
  /** How the projects are laid out. */
  className?: string;
}): JSX.Element {
  const read = (p: Project, mode: Mode, ide: Ide) => {
    const r = run(p, mode, ide);
    return needsSettled && !settled(r) ? null : of(r);
  };
  return (
    <ChartFrame label={label}>
      <ul className={KEYS}>
        <Key mark={<span aria-hidden className="h-3 w-3 rounded-full bg-data-peer" />}>First open</Key>
        <Key mark={<span aria-hidden className="h-3 w-3 rounded-full border-[2.5px] border-data-peer" />}>Reopening</Key>
      </ul>
      <div className={`mt-8 grid gap-x-14 gap-y-9 ${className}`}>
        {projects.map((p) => {
          const { ides, name } = PROJECTS[p];
          const max = Math.max(...ides.flatMap((i) => [read(p, 'fresh', i) ?? 0, read(p, 'reopen', i) ?? 0]));
          return (
            <ProjectPanel key={p} project={p}>
              {ides.map((ide) => {
                const first = read(p, 'fresh', ide);
                const again = read(p, 'reopen', ide);
                const tone = ide === 'oxide' ? 'bg-data-oxide' : 'bg-data-peer';
                const edge = ide === 'oxide' ? 'border-data-oxide' : 'border-data-peer';
                if (first == null || again == null) {
                  return (
                    <div key={ide} className="grid min-h-7 grid-cols-[84px_1fr] items-center gap-3">
                      <span className={nameOf(ide)}>{NAMES[ide]}</span>
                      <span className="text-sm text-ox-label">Never settled, either time: stopped at 10 minutes</span>
                    </div>
                  );
                }
                const [a, b] = [again / max, first / max];
                return (
                  <div key={ide} className={ROW}>
                    <span className={nameOf(ide)}>{NAMES[ide]}</span>
                    <span className={`relative mx-2 block h-7 ${PLOT}`}>
                      <span aria-hidden className="absolute inset-x-0 top-1/2 h-px bg-ox-line" />
                      <span
                        aria-hidden
                        className={`absolute top-1/2 h-1 -translate-y-1/2 rounded-full opacity-60 ${tone}`}
                        style={{ left: `${Math.min(a, b) * 100}%`, width: `${Math.abs(b - a) * 100}%` }}
                      />
                      <span className={HIT} style={spot(b)} {...says({ value: format(first), name: `${NAMES[ide]}, ${name}`, detail: 'first open' })}>
                        <span aria-hidden className={`h-3 w-3 rounded-full ring-2 ring-ox-card ${tone}`} />
                      </span>
                      <span className={HIT} style={spot(a)} {...says({ value: format(again), name: `${NAMES[ide]}, ${name}`, detail: 'reopening' })}>
                        <span aria-hidden className={`h-3 w-3 rounded-full border-[2.5px] bg-ox-card ${edge}`} />
                      </span>
                    </span>
                    <span className={FIGURES}>
                      <span className={ide === 'oxide' ? 'font-medium text-white' : 'text-ox-label'}>{format(first)}</span>
                      <span className="text-ox-muted"> → {format(again)}</span>
                    </span>
                  </div>
                );
              })}
            </ProjectPanel>
          );
        })}
      </div>
    </ChartFrame>
  );
}

/* ── Memory: its parts at rest, and its peak ────────────────────────── */

const PARTS: ReadonlyArray<{ key: string; name: string; fill: string; of: ReadonlyArray<string> }> = [
  { key: 'ide', name: 'The IDE itself', fill: 'bg-data-ide', of: ['app', 'app helpers'] },
  { key: 'web', name: 'Its web view', fill: 'bg-data-web', of: ['web view (WebKit)', 'web view (JCEF)'] },
  { key: 'server', name: 'Language servers', fill: 'bg-data-server', of: ['rust-analyzer', 'other language servers'] },
];

/** Each IDE's memory after a minute at rest, in its parts, with a mark at the most it reached. One scale for all. */
export function Memory({ projects, mode }: { projects: ReadonlyArray<Project>; mode: Mode }): JSX.Element {
  const max = Math.max(...projects.flatMap((p) => PROJECTS[p].ides.map((i) => run(p, mode, i).peak)));
  return (
    <ChartFrame label="Memory at rest by part, and at its peak">
      <ul className={KEYS}>
        {PARTS.map((p) => (
          <Key key={p.key} mark={<span aria-hidden className={`h-3 w-3 rounded-[3px] ${p.fill}`} />}>
            {p.name}
          </Key>
        ))}
        <Key mark={<span aria-hidden className="h-4 w-0.5 bg-ox-text" />}>Peak, while opening</Key>
      </ul>
      <div className="mt-8 grid gap-x-14 gap-y-9 lg:grid-cols-2">
        {projects.map((p) => (
          <ProjectPanel key={p} project={p}>
            {PROJECTS[p].ides.map((ide) => {
              const r = run(p, mode, ide);
              const shown = PARTS.map((part) => ({ ...part, size: part.of.reduce((sum, k) => sum + (r.parts[k] ?? 0), 0) })).filter(
                (part) => part.size >= 8 * 2 ** 20,
              );
              const who = `${NAMES[ide]}, ${PROJECTS[p].name}`;
              return (
                <div key={ide} className={ROW}>
                  <span className={nameOf(ide)}>{NAMES[ide]}</span>
                  <span className={`relative block h-7 ${PLOT}`}>
                    <span className="absolute inset-y-1 left-0 flex gap-0.5" style={{ width: `${(r.idle_mem / max) * 100}%` }}>
                      {shown.map((part, i) => (
                        <span
                          key={part.key}
                          className={`min-w-0.5 ${part.fill} ${i === shown.length - 1 ? 'rounded-r-[4px]' : ''}`}
                          style={{ flexGrow: part.size, flexBasis: 0 }}
                          {...says({ value: gb(part.size, 2), name: who, detail: part.name.toLowerCase() })}
                        />
                      ))}
                    </span>
                    <span
                      className="absolute inset-y-0 flex w-4 -translate-x-1/2 justify-center"
                      style={{ left: `${(r.peak / max) * 100}%` }}
                      {...says({ value: gb(r.peak, 2), name: who, detail: 'at its peak' })}
                    >
                      <span aria-hidden className="h-full w-0.5 bg-ox-text ring-2 ring-ox-card" />
                    </span>
                  </span>
                  <span className={FIGURES}>
                    <span className={ide === 'oxide' ? 'font-medium text-white' : 'text-ox-label'}>{gb(r.idle_mem)}</span>
                    <span className="text-ox-muted"> peak {(r.peak / 2 ** 30).toFixed(1)}</span>
                  </span>
                </div>
              );
            })}
          </ProjectPanel>
        ))}
      </div>
    </ChartFrame>
  );
}

/* ── Wake-ups: a second of them ─────────────────────────────────────── */

/** One second at rest, a line for each time the IDE woke the processor. Evenly spaced: how many, not when. */
export function Second({ project }: { project: Project }): JSX.Element {
  return (
    <div className="flex flex-col gap-6">
      {PROJECTS[project].ides.map((ide) => {
        const n = Math.round(run(project, 'fresh', ide).wakeups);
        return (
          <div key={ide} role="img" aria-label={`${NAMES[ide]}: ${n} wake-ups a second`}>
            <div className="flex items-baseline justify-between gap-4">
              <span className={ide === 'oxide' ? 'font-medium text-white' : 'text-ox-dim'}>{NAMES[ide]}</span>
              <span className={`type-feature ${ide === 'oxide' ? 'text-white' : 'text-ox-label'}`}>{n}</span>
            </div>
            <svg
              aria-hidden
              viewBox={`0 0 ${n} 1`}
              preserveAspectRatio="none"
              className={`mt-2 block h-12 w-full ${ide === 'oxide' ? 'text-data-oxide' : 'text-data-peer'}`}
            >
              <path
                d={Array.from({ length: n }, (_, i) => `M${i + 0.5} 0V1`).join('')}
                stroke="currentColor"
                strokeWidth={ide === 'oxide' ? 2 : 1}
                vectorEffect="non-scaling-stroke"
              />
            </svg>
          </div>
        );
      })}
      <div aria-hidden className="flex justify-between border-t border-ox-line pt-2 text-[13px] text-ox-muted">
        <span>0</span>
        <span>1 second</span>
      </div>
    </div>
  );
}

/** One measure for every project on one scale: a row each, a dot for each IDE. */
export function Dots({
  label,
  projects,
  of,
  format,
  max,
  ticks,
}: {
  label: string;
  projects: ReadonlyArray<Project>;
  of: (r: Run) => number;
  format: (v: number) => string;
  max: number;
  ticks: ReadonlyArray<number>;
}): JSX.Element {
  return (
    <ChartFrame label={label}>
      <ul className={KEYS}>
        <Key mark={<Dot shape="oxide" />}>OxIDE</Key>
        <Key mark={<Dot shape="own" />}>The language's own IDE</Key>
        <Key mark={<Dot shape="openidea" />}>OpenIDEA</Key>
      </ul>
      <div className="mt-5">
        {projects.map((p) => (
          <div key={p} className="grid grid-cols-[96px_1fr] items-center gap-3 border-t border-ox-line-soft">
            <span className="text-sm text-ox-label">{PROJECTS[p].title}</span>
            <span className="relative mx-2 block h-11">
              {ticks.map((t) => (
                <span key={t} aria-hidden className="absolute inset-y-0 w-px bg-ox-line-soft" style={{ left: `${(t / max) * 100}%` }} />
              ))}
              {[...PROJECTS[p].ides].reverse().map((ide) => {
                const v = of(run(p, 'fresh', ide));
                return (
                  <span key={ide} className={HIT} style={spot(v / max)} {...says({ value: format(v), name: `${NAMES[ide]}, ${PROJECTS[p].name}` })}>
                    <Dot shape={shapeOf(ide)} />
                  </span>
                );
              })}
            </span>
          </div>
        ))}
        <div aria-hidden className="grid grid-cols-[96px_1fr] gap-3 border-t border-ox-line-soft">
          <span />
          <span className="relative mx-2 block h-7 text-[13px] tabular-nums text-ox-muted">
            {ticks.map((t) => (
              <span key={t} className="absolute top-2 -translate-x-1/2" style={{ left: `${(t / max) * 100}%` }}>
                {t}
              </span>
            ))}
          </span>
        </div>
      </div>
    </ChartFrame>
  );
}
