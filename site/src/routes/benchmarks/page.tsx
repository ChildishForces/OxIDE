import type { JSX, ReactNode } from "react";
import type { OssidoPage } from "@ossido-labs/ossido/types";

import {
  Dots,
  Memory,
  Overview,
  Second,
  Spans,
} from "../../components/bench-charts.tsx";
import { Bars, ResultsTable } from "../../components/bench.tsx";
import { PageHead } from "../../components/PageHead.tsx";
import { Reveal } from "../../components/Reveal.tsx";
import {
  INSTALLED,
  LIMIT,
  NAMES,
  PROJECTS,
  VERSIONS,
  gb,
  mb,
  run,
  secs,
  type Ide,
  type Project,
} from "../../lib/benchmarks.ts";

const ALL: ReadonlyArray<Project> = [
  "ossido",
  "video-vault",
  "vapor",
  "django",
  "vscode",
];

// The figures the words quote, each from the data.
const fresh = (p: Project, i: Ide) => run(p, "fresh", i);
const reopen = (p: Project, i: Ide) => run(p, "reopen", i);
const whole = (n: number): string => Math.round(n).toLocaleString("en");
const joules = (j: number): string => `${whole(j)} J`;
const ready = (s: number | null): string =>
  s == null ? `not by ${LIMIT / 60} minutes` : secs(s);

/** A question, what we found, and the charts and notes that show it. */
function Question({
  title,
  lead,
  children,
}: {
  title: string;
  /** The answer, in a sentence or two. */
  lead: ReactNode;
  children: ReactNode;
}): JSX.Element {
  return (
    <section className="pt-section">
      <Reveal>
        <h2 className="type-section text-white">{title}</h2>
        <p className="type-lead mt-4 max-w-measure text-ox-dim">{lead}</p>
      </Reveal>
      {children}
    </section>
  );
}

/** A chart on its card, under what it shows and how to read it. */
function Chart({
  title,
  note,
  children,
}: {
  /** What the chart shows, as a finding. */
  title: string;
  /** What's measured, and on what scale. */
  note: ReactNode;
  children: ReactNode;
}): JSX.Element {
  return (
    <Reveal className="mt-8 min-w-0 rounded-panel border border-ox-line-soft bg-ox-card p-5 sm:p-8">
      <h3 className="type-item text-balance text-white">{title}</h3>
      <p className="mb-7 mt-1.5 max-w-[80ch] text-sm text-ox-muted">{note}</p>
      {children}
    </Reveal>
  );
}

/** The reasons behind a chart, side by side under it. */
function Notes({ children }: { children: ReactNode }): JSX.Element {
  return (
    <div className="mt-10 grid gap-x-14 gap-y-9 lg:grid-cols-2">{children}</div>
  );
}

function Note({
  title,
  children,
}: {
  title: string;
  children: ReactNode;
}): JSX.Element {
  return (
    <div className="max-w-measure">
      <h3 className="font-medium text-ox-text">{title}</h3>
      <div className="mt-2 flex flex-col gap-3 leading-relaxed text-ox-dim">
        {children}
      </div>
    </div>
  );
}

const BenchmarksPage: OssidoPage<"/benchmarks"> = () => {
  const ws = fresh("vscode", "webstorm");
  const wakeups = ALL.map((p) => fresh(p, "oxide").wakeups);
  return (
    <main className="mx-auto max-w-page px-page py-20">
      <PageHead
        title="Benchmarks · OxIDE"
        description="OxIDE beside RustRover, Xcode, PyCharm, WebStorm and OpenIDEA, opening the same Rust, Swift, Python and TypeScript projects on the same Mac: memory, time to ready, energy, and what each costs at rest."
      />

      <h1 className="type-page text-white">Benchmarks</h1>
      <p className="type-lead mt-4 max-w-[66ch] text-ox-dim">
        How much of your Mac does an IDE take? We opened five real projects, in
        Rust, Swift, Python and TypeScript, in OxIDE, in each language's own IDE
        and in OpenIDEA, one after another on the same Mac. We counted
        everything each one started: its own processes, its web view, its
        language servers and the builds they ran.
      </p>
      <p className="type-caption mt-4 text-ox-muted">
        Measured in December 2026: OxIDE {VERSIONS.oxide} on the 31st, the others on the
        7th.
      </p>

      <div className="mt-16">
        <Overview
          projects={ALL}
          measures={[
            { name: "Time until ready", of: (r) => r.ready, format: secs },
            {
              name: "Energy to get ready",
              of: (r) => r.energy,
              format: joules,
            },
            {
              name: "Memory at rest",
              of: (r) => r.idle_mem,
              format: (b) => gb(b, 2),
            },
            { name: "Peak memory", of: (r) => r.peak, format: (b) => gb(b, 2) },
            {
              name: "Wake-ups at rest",
              of: (r) => r.wakeups,
              format: (n) => `${whole(n)} a second`,
            },
          ]}
        />
      </div>

      <Question
        title="How long until I can work?"
        lead="Every window was on screen within a few seconds, and most in about one. Ready means more: the project loaded, its code analysed, and the IDE quiet again."
      >
        <Chart
          title="OxIDE was ready first everywhere but Vapor's first open, where Xcode was"
          note="Time until ready, on the first open and on reopening. Each project is on its own scale, from zero."
        >
          <Spans
            label="Time until ready"
            projects={ALL}
            of={(r) => r.ready}
            format={secs}
            needsSettled
            className="lg:grid-cols-2"
          />
        </Chart>
        <Notes>
          <Note title="Rust: the build is the wait">
            <p>
              On a first open, RustRover and OpenIDEA build the project's
              dependencies, and most of their wait is cargo. Rust Glancer, which
              OxIDE runs, reads the source instead. The build hasn't gone away:
              cargo checks the project when you save, and that's when the
              compiler's errors appear.
            </p>
          </Note>
          <Note title="Swift: Xcode builds Vapor first">
            <p>
              Vapor and its 29 packages have to be built before they can be
              indexed, which takes minutes in every IDE. OxIDE's sourcekit-lsp
              builds with Swift Package Manager; Xcode has its own build system,
              and got there in {whole(fresh("vapor", "xcode").cpu)} CPU-seconds
              to OxIDE's {whole(fresh("vapor", "oxide").cpu)}.
            </p>
            <p>
              OpenIDEA built it in about the same time as OxIDE, but its web
              view went on redrawing, keeping about half of a core busy, until
              we stopped it. It did the same when reopening.
            </p>
          </Note>
          <Note title="Python: not the same work up front">
            <p>
              PyCharm indexes the whole project and its interpreter as it opens,
              which is what makes its search and refactoring across the project
              instant. Pyright, which OxIDE and OpenIDEA run, analyses the open
              file and what it imports, and the rest when it's asked.
            </p>
          </Note>
          <Note title="TypeScript: much the same twice">
            <p>
              VS Code's own source is one of the largest TypeScript projects
              there is. OxIDE took{" "}
              {ready(fresh("vscode", "oxide").ready)} to open it and{" "}
              {ready(reopen("vscode", "oxide").ready)} to reopen it, and
              OpenIDEA was no quicker the second time. Both run
              TypeScript's own server.
            </p>
          </Note>
        </Notes>
      </Question>

      <Question
        title="Where does my memory go?"
        lead="Into three things: the IDE itself, the web view some of them draw with, and the language servers that understand your code. How they share it out differs a lot."
      >
        <Chart
          title="OxIDE settled lowest on all five, but peaked higher than OpenIDEA on Rust"
          note="Memory after a minute at rest, first open, all on one scale. The upright mark is the most it reached on the way there."
        >
          <Memory projects={ALL} mode="fresh" />
        </Chart>
        <Notes>
          <Note title="The interface">
            <p>
              OxIDE's took about {mb(fresh("ossido", "oxide").parts.app)} with
              ossido open, all of it native. OpenIDEA's own process is under 100
              MB there, but its interface is a WebKit web view: together, about{" "}
              {mb(
                fresh("ossido", "openidea").parts.app +
                  fresh("ossido", "openidea").parts["web view (WebKit)"],
              )}
              . RustRover's Java process took{" "}
              {gb(fresh("ossido", "rustrover").parts.app)}, with its analysis
              inside it.
            </p>
          </Note>
          <Note title="The Rust servers, and their peak">
            <p>
              At rest with ossido, Rust Glancer kept about{" "}
              {mb(
                fresh("ossido", "oxide").parts["other language servers"] ?? 0,
              )}
              , where OpenIDEA's rust-analyzer kept{" "}
              {gb(fresh("ossido", "openidea").parts["rust-analyzer"] ?? 0)}.
              While it indexes, though, OxIDE peaks at{" "}
              {gb(fresh("ossido", "oxide").peak)} to{" "}
              {gb(fresh("video-vault", "oxide").peak)} for a few seconds before
              it lets go.
            </p>
          </Note>
          <Note title="VS Code: mostly TypeScript's server">
            <p>
              OxIDE and OpenIDEA both run it, and it holds the whole project:
              about{" "}
              {gb(
                fresh("vscode", "oxide").parts["other language servers"] ?? 0,
              )}{" "}
              of OxIDE's {gb(fresh("vscode", "oxide").idle_mem)}.
            </p>
          </Note>
          <Note title="WebStorm hadn't started that server">
            <p>
              Its {gb(ws.idle_mem)} is nearly all its own engine. It starts TypeScript's
              server when it's needed, which it hadn't been by the end of our
              minute at rest, and that memory comes on top. Reopening, WebStorm
              took less than OxIDE: {gb(reopen("vscode", "webstorm").idle_mem)}{" "}
              to {gb(reopen("vscode", "oxide").idle_mem)}.
            </p>
          </Note>
        </Notes>
      </Question>

      <Question
        title="What does it cost while I'm not using it?"
        lead="An IDE spends most of its day open and waiting. Each time it wakes the processor, it pulls it out of its deepest rest, and on a laptop that costs battery."
      >
        <div className="grid gap-x-6 lg:grid-cols-2">
          <Chart
            title={`OxIDE woke the processor ${whole(fresh("ossido", "oxide").wakeups)} times a second; RustRover, ${whole(fresh("ossido", "rustrover").wakeups)}`}
            note="One second at rest with ossido open, a line for each wake-up. They're spaced evenly to show how many, not when."
          >
            <Second project="ossido" />
          </Chart>
          <Chart
            title="It was the quietest on every project"
            note="Wake-ups a second over a minute at rest, first open. OpenIDEA never settled with Vapor, so that dot is its last minute."
          >
            <Dots
              label="Wake-ups a second at rest"
              projects={ALL}
              of={(r) => r.wakeups}
              format={(n) => `${whole(n)} a second`}
              max={420}
              ticks={[0, 100, 200, 300, 400]}
            />
          </Chart>
        </div>
        <Notes>
          <Note title="Processor time">
            <p>
              OxIDE stayed between {whole(Math.min(...wakeups))} and{" "}
              {whole(Math.max(...wakeups))} wake-ups a second. With ossido open
              it used about{" "}
              {(fresh("ossido", "oxide").idle_cpu * 100).toFixed(0)} % of one
              core; RustRover and OpenIDEA used nearly four times that.
            </p>
          </Note>
          <Note title="What's left running">
            <p>
              With ossido open, OxIDE is{" "}
              {whole(fresh("ossido", "oxide").procs)} processes and about{" "}
              {whole(fresh("ossido", "oxide").threads)} threads. OpenIDEA is{" "}
              {whole(fresh("ossido", "openidea").procs)} and{" "}
              {whole(fresh("ossido", "openidea").threads)}, and RustRover{" "}
              {whole(fresh("ossido", "rustrover").procs)} and{" "}
              {whole(fresh("ossido", "rustrover").threads)}.
            </p>
          </Note>
        </Notes>
      </Question>

      <Question
        title="What does it cost to get there?"
        lead="Time isn't the whole price of opening a project. There's the energy it takes, and what gets written to your disk."
      >
        <Chart
          title="OxIDE used the least energy, except on Vapor's first open"
          note="Energy used getting ready, in joules, as macOS accounts it to each process. Each project is on its own scale, from zero."
        >
          <Spans
            label="Energy used getting ready"
            projects={ALL}
            of={(r) => r.energy}
            format={joules}
            needsSettled
            className="lg:grid-cols-2"
          />
        </Chart>
        <Chart
          title="On Rust and Swift, a first open in OxIDE isn't the lightest on your disk"
          note="Written to disk from launch until a minute at rest. Each project is on its own scale, from zero."
        >
          <Spans
            label="Written to disk"
            projects={ALL}
            of={(r) => r.written}
            format={mb}
            needsSettled
            className="lg:grid-cols-2"
          />
        </Chart>
        <Notes>
          <Note title="Some of the work comes later">
            <p>
              On the larger Rust app, the build is most of the others' work:{" "}
              {whole(fresh("video-vault", "rustrover").cpu)} CPU-seconds for
              RustRover and {whole(fresh("video-vault", "openidea").cpu)} for
              OpenIDEA, against {whole(fresh("video-vault", "oxide").cpu)} for
              OxIDE. Some of that comes back when OxIDE's cargo check runs on
              your first save, but you're editing by then, not waiting.
            </p>
          </Note>
          <Note title="What gets written">
            <p>
              Reopening a Rust project, OpenIDEA wrote a few megabytes and OxIDE
              about {mb(reopen("ossido", "oxide").written)}, as Rust Glancer
              brought its index up to date. RustRover wrote over 300 MB each
              time, and its caches grew by half a gigabyte over the benchmark.
              On an SSD that's wear, and on a full disk it's space.
            </p>
          </Note>
        </Notes>
        <Chart
          title={`The app itself is ${mb(INSTALLED.oxide ?? 0)}`}
          note="Installed size, as the Finder counts it. Xcode's platforms install apart from it, so it isn't compared."
        >
          <Bars
            label="Installed size"
            format={mb}
            groups={[
              {
                title: "Before any project is opened",
                ides: [
                  "oxide",
                  "openidea",
                  "webstorm",
                  "pycharm",
                  "rustrover",
                ],
                values: INSTALLED,
              },
            ]}
          />
        </Chart>
      </Question>

      {/* Every number */}
      <section className="mt-20 border-t border-ox-line-soft pt-14">
        <h2 className="type-feature text-white">
          All the results
        </h2>
        <p className="mt-3 max-w-[64ch] text-ox-dim">
          Medians of each IDE's runs. Memory counts every process the IDE
          started, and the builds they ran.
        </p>
        <div className="mt-8 flex flex-col gap-3">
          {ALL.map((p) => (
            <details
              key={p}
              className="group rounded-xl border border-ox-line-soft bg-ox-card/40 open:bg-transparent"
            >
              <summary className="flex cursor-pointer list-none items-center justify-between gap-4 px-5 py-4 [&::-webkit-details-marker]:hidden">
                <span>
                  <span className="font-medium text-ox-text">
                    {PROJECTS[p].title}
                  </span>{" "}
                  <span className="text-ox-muted">
                    · {PROJECTS[p].language} ·{" "}
                    {PROJECTS[p].ides.map((i) => NAMES[i]).join(", ")}
                  </span>
                </span>
                <span
                  aria-hidden
                  className="text-ox-faint transition-transform group-open:rotate-90"
                >
                  ›
                </span>
              </summary>
              <div className="flex flex-col gap-8 px-5 pb-6">
                {(["fresh", "reopen"] as const).map((m) => (
                  <div key={m}>
                    <h3 className="font-medium text-ox-text">
                      {m === "fresh" ? "First open" : "Reopened"}
                    </h3>
                    <p className="mb-3 mt-1 text-sm text-ox-muted">
                      {m === "fresh"
                        ? "A fresh copy, nothing built or indexed."
                        : "The copy opened before, its build and indexes kept."}
                    </p>
                    <ResultsTable project={p} mode={m} />
                  </div>
                ))}
              </div>
            </details>
          ))}
        </div>
      </section>

      {/* Method */}
      <section className="mt-16 grid gap-10 border-t border-ox-line-soft pt-14 lg:grid-cols-2">
        <div>
          <h2 className="type-feature text-white">
            How we measured
          </h2>
          <ul className="mt-5 flex list-disc flex-col gap-3 pl-5 leading-relaxed text-ox-dim marker:text-ox-faint">
            <li>
              A MacBook Pro with an M4 Max (16 cores) and 48 GB of memory, on
              macOS 27.2, in December 2026. The display on, each IDE's window in
              front, and nothing else asked of the Mac.
            </li>
            <li>
              {(
                [
                  "oxide",
                  "rustrover",
                  "xcode",
                  "pycharm",
                  "webstorm",
                  "openidea",
                ] as const
              )
                .map((i) => `${NAMES[i]} ${VERSIONS[i]}`)
                .join(", ")}
              , each with the settings we use every day and the same toolchains:
              Swift 6.4 from Xcode, Python 3.13, Node 24.
            </li>
            <li>
              Five projects:{" "}
              {ALL.map((p, n) => (
                <span key={p}>
                  {n === ALL.length - 1 ? "and " : ""}
                  {PROJECTS[p].name}, {PROJECTS[p].about}
                  {n === ALL.length - 1 ? "." : "; "}
                </span>
              ))}
            </li>
            <li>
              Each IDE opened each project once to warm up, then twice from a
              fresh copy at a new path and once more reopening, with one file
              opened in each. They first took turns, so none had a quieter
              machine. When OxIDE {VERSIONS.oxide} came out we ran it again by
              itself, on the same Mac and the same revisions of the projects,
              without its phone companion.
            </li>
            <li>
              Every process counted: the IDE's own, everything it started, and
              the helpers macOS runs on its behalf, like WebKit's web content
              process. Memory is macOS's footprint for each process, the figure
              Activity Monitor shows.
            </li>
            <li>
              Ready is when the IDE and everything it started averaged under a
              tenth of a core for ten seconds. Then a minute at rest. A run that
              hadn't settled after {LIMIT / 60} minutes was stopped there.
            </li>
          </ul>
        </div>
        <div>
          <h2 className="type-feature text-white">
            What it doesn't tell you
          </h2>
          <ul className="mt-5 flex list-disc flex-col gap-3 pl-5 leading-relaxed text-ox-dim marker:text-ox-faint">
            <li>
              How quick each one feels to type in, or how good its completions
              and refactorings are. JetBrains' IDEs and Xcode do a great deal
              that a language server doesn't, and that's part of what their
              memory buys.
            </li>
            <li>
              The JetBrains IDEs ran with the plugins we use every day,
              JetBrains' AI Assistant among them. A fresh install would likely
              use less.
            </li>
            <li>
              Two of OpenIDEA's settings were changed so it could be measured
              like the others: it was pointed at Xcode's Swift toolchain, and it
              no longer reopened the last project at launch.
            </li>
            <li>
              One of Xcode's Vapor runs was left out: it followed a run we'd
              stopped partway through, and built for ten minutes where every
              other run took four. A third run took its place.
            </li>
            <li>
              A few runs each, on one Mac, with its usual background apps
              running throughout. Runs of the same IDE mostly landed within a
              few seconds of each other, but your projects and your machine will
              differ.
            </li>
            <li>
              We make OxIDE. We've tried to be fair, and we've shown where it
              doesn't win.
            </li>
          </ul>
        </div>
      </section>
    </main>
  );
};

export default BenchmarksPage;
