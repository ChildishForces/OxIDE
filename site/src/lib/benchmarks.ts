import data from '../../content/benchmarks.json';

/**
 * The benchmarks' numbers: medians from content/benchmarks.json, measured by
 * OxIDE's tools/ide-bench on one Mac (see the benchmarks page's "How we measured"). Every IDE is counted
 * with everything it starts: its helpers, its web view, its language servers
 * and the builds they run.
 */

export type Ide = 'oxide' | 'rustrover' | 'xcode' | 'pycharm' | 'webstorm' | 'openidea';
export type Project = 'ossido' | 'video-vault' | 'vapor' | 'django' | 'vscode';
export type Mode = 'fresh' | 'reopen';

export const NAMES: Record<Ide, string> = {
  oxide: 'OxIDE',
  rustrover: 'RustRover',
  xcode: 'Xcode',
  pycharm: 'PyCharm',
  webstorm: 'WebStorm',
  openidea: 'OpenIDEA',
};
export const VERSIONS: Record<Ide, string> = {
  oxide: '0.3.16',
  rustrover: '2026.3.1',
  xcode: '27.2',
  pycharm: '2026.2.3',
  webstorm: '2026.2.3',
  openidea: '0.1.58',
};
/** As the Finder counts the app bundle. (Xcode's platforms install apart from it, so it isn't compared.) */
export const INSTALLED: Partial<Record<Ide, number>> = {
  oxide: 203 * 2 ** 20,
  rustrover: 3.7 * 2 ** 30,
  pycharm: 3.4 * 2 ** 30,
  webstorm: 2.9 * 2 ** 30,
  openidea: 267 * 2 ** 20,
};

/** How long a run was given to settle; one that hadn't was stopped there. */
export const LIMIT = 600;

/** Each project, by what it is, and the IDEs it was opened in: OxIDE, its language's own IDE, and OpenIDEA. */
export const PROJECTS: Record<
  Project,
  { name: string; title: string; language: string; about: string; ides: ReadonlyArray<Ide> }
> = {
  ossido: {
    name: 'ossido',
    title: 'ossido',
    language: 'Rust',
    about: 'a web framework (15 crates, 27,000 lines of Rust, 436 packages in its lock file)',
    ides: ['oxide', 'rustrover', 'openidea'],
  },
  // A private project, so it goes unnamed.
  'video-vault': {
    name: 'a larger app',
    title: 'A larger app',
    language: 'Rust',
    about: "a desktop app's workspace (21 crates, 61,000 lines of Rust, 502 packages, and whisper.cpp built from C++)",
    ides: ['oxide', 'rustrover', 'openidea'],
  },
  vapor: {
    name: 'Vapor',
    title: 'Vapor',
    language: 'Swift',
    about: 'the server framework (21,000 lines of Swift, on 29 packages with 700,000 more, SwiftNIO and swift-syntax among them)',
    ides: ['oxide', 'xcode', 'openidea'],
  },
  django: {
    name: 'Django',
    title: 'Django',
    language: 'Python',
    about: 'the web framework (530,000 lines of Python with its tests), with a virtual environment of its dependencies',
    ides: ['oxide', 'pycharm', 'openidea'],
  },
  vscode: {
    name: 'VS Code',
    title: 'VS Code',
    language: 'TypeScript',
    about: 'Visual Studio Code 1.120 (1.9 million lines of TypeScript in 5,900 files), with its npm packages installed',
    ides: ['oxide', 'webstorm', 'openidea'],
  },
};

export interface Run {
  runs: number;
  window: number;
  /** Null for a run that hadn't settled by LIMIT. */
  ready: number | null;
  /** False for a run that hadn't settled: its "at rest" figures are its last minute. */
  settled?: boolean;
  /** For a run that hadn't settled: when its last build process ended. */
  built?: number | null;
  cpu: number;
  energy: number;
  peak: number;
  ready_mem?: number;
  idle_mem: number;
  idle_cpu: number;
  wakeups: number;
  procs: number;
  threads: number;
  written: number;
  parts: Record<string, number>;
  peak_parts: Record<string, number>;
}

export const RESULTS = data as unknown as Record<Project, Record<Mode, Partial<Record<Ide, Run>>>>;

/** A run of a project, which every IDE listed for it has. */
export function run(project: Project, mode: Mode, ide: Ide): Run {
  const r = RESULTS[project][mode][ide];
  if (!r) throw new Error(`no ${mode} run of ${project} in ${ide}`);
  return r;
}

/** Whether a run went quiet, so that its figures compare with others'. */
export const settled = (r: Run): boolean => r.ready != null && r.settled !== false;

export const gb = (b: number, digits = 1): string => `${(b / 2 ** 30).toFixed(digits)} GB`;
export const mb = (b: number): string => (b >= 2 ** 30 ? gb(b) : `${Math.round(b / 2 ** 20).toLocaleString('en')} MB`);
export const secs = (s: number): string => `${s.toFixed(1)} s`;

export interface BarGroup {
  title: string;
  ides: ReadonlyArray<Ide>;
  /** Null where there's no figure: said in words instead of a bar. */
  values: Partial<Record<Ide, number | null>>;
}

/** One measure for each of a project's IDEs, as a bar group. */
export function group(project: Project, mode: Mode, f: (r: Run) => number | null, title = PROJECTS[project].title): BarGroup {
  const ides = PROJECTS[project].ides;
  return { title, ides, values: Object.fromEntries(ides.map((i) => [i, f(run(project, mode, i))])) };
}
