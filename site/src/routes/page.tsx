import type { JSX } from 'react';
import { Link } from '@ossido-labs/ossido';
import type { OssidoPage } from '@ossido-labs/ossido/types';
import type { DocLink } from '@ossido-labs/ossido/types';

import { ArtPanel, MoreLink } from '../components/art.tsx';
import { Measure } from '../components/bench.tsx';
import { DownloadButton } from '../components/DownloadButton.tsx';
import { GlassLink } from '../components/GlassLink.tsx';
import { PageHead } from '../components/PageHead.tsx';
import { MeshGradient } from '../components/MeshGradient.tsx';
import { Phone } from '../components/Phone.tsx';
import { Reveal } from '../components/Reveal.tsx';
import { Standouts } from '../components/Standouts.tsx';
import { Keys, Panel, Section, SectionHeading } from '../components/ui.tsx';
import { VERSIONS, gb, group, secs } from '../lib/benchmarks.ts';
import { releaseCaption } from '../lib/release.ts';

// The welcome page's own words (docs/welcome), for search engines. The hero
// says the same between its headline and the line beside it.
const TAGLINE =
  'An IDE in the spirit of IntelliJ, written from the ground up in Rust: native, fast, with no web view or virtual machine in the way.';

/** The benchmarks' headline numbers, each a figure and the bars behind it. */
const MEASURES = [
  {
    label: 'Time until ready',
    group: group('vscode', 'fresh', (r) => r.ready, "Opening VS Code's source"),
    format: secs,
    note: 'From launch until the IDE, and everything it started, has gone quiet.',
  },
  {
    label: 'Memory at rest',
    group: group('django', 'fresh', (r) => r.idle_mem, 'With Django open'),
    format: (v: number) => gb(v),
    note: 'Every process counted, web views and language servers included.',
  },
  {
    label: 'Wake-ups a second, at rest',
    group: group('ossido', 'fresh', (r) => r.wakeups, 'With ossido, a Rust project, open'),
    format: (v: number) => String(Math.round(v)),
    note: 'Fewer means longer on battery.',
  },
];

/** IntelliJ's macOS keymap, as OxIDE has it (docs/reference-actions). */
const SHORTCUTS: ReadonlyArray<[action: string, keys: string]> = [
  ['Search Everywhere', '⇧⇧'],
  ['Find Action', '⇧⌘A'],
  ['Recent Files', '⌘E'],
  ['Find Usages', '⌥F7'],
  ['Rename', '⇧F6'],
  ['Reformat Code', '⌥⌘L'],
];

/** Why OxIDE, when OpenIDEA already brings IntelliJ's way of working to Rust: the project's reasons. */
const WHY: ReadonlyArray<{ title: string; body: string }> = [
  {
    title: 'Native, not a web view',
    body: "OpenIDEA is a Tauri app with a web front end. That's a strength in many ways: it runs in a browser, and it's easy to extend. But in our experience a web view costs more memory than it's said to, and it isn't as quick as a native interface. OxIDE draws everything itself, with its own GPU renderer.",
  },
  {
    title: 'More than a language server',
    body: "OpenIDEA relies almost entirely on language servers. OxIDE uses them too, but wraps each language in a profile: its build tool's window and sync, OxIDE's own inspections and context actions beside the server's, run configurations and a debugger, all through IntelliJ's commands.",
  },
  {
    title: 'Every change reviewed',
    body: "An IDE can reach your SSH keys, tokens and cloud credentials. So we review every change to OxIDE with the care that deserves, however long it takes. We'd rather grow slowly than merge something we haven't understood.",
  },
];

/** What the iPhone app is for (docs/mobile-devices). */
const PHONE: ReadonlyArray<{ title: string; body: string }> = [
  {
    title: 'Unblock it',
    body: 'Answer its questions, approve its plan, and allow or refuse what it asks to run, build or push.',
  },
  {
    title: 'See what it made',
    body: 'Read the files it opens for you, and look at its screenshots, videos and SwiftUI previews.',
  },
  {
    title: 'Set off the next one',
    body: 'Start a session in any recent project, in a worktree of its own if you like, and pick the model.',
  },
];

/** The version control systems it works with (docs/git, jj and lore). */
const VCS: ReadonlyArray<{ title: string; href: string; body: string }> = [
  {
    title: 'Git',
    href: '/docs/git',
    body: 'Commit part of a file, rebase from the log, settle conflicts in the merge tool, and keep worktrees side by side.',
  },
  {
    title: 'Jujutsu',
    href: '/docs/jj',
    body: 'Describe, split and squash the current change, and undo what you did from the operation log.',
  },
  {
    title: 'Lore',
    href: '/docs/lore',
    body: "Epic Games' system, with file locks: a padlock shows who has the picture or map you were about to edit.",
  },
];

/** The highlights' pages in a line each: their own summaries list everything, too much for an index. */
const IN_SHORT: Readonly<Record<string, string>> = {
  editor: 'Multiple carets, folding, sticky lines, inlay hints, bookmarks and a minimap.',
  'search-everywhere': 'Files, classes, symbols, actions and text, from one box.',
  'code-actions': 'Quick fixes, Generate, Change Signature, Move, and renaming in place.',
  completion: 'Imports added for you, Parameter Info and Quick Documentation.',
  git: 'Committing, branches, the log, blame, stashes and merge conflicts.',
  debugger: 'Conditional breakpoints, watches, Memory View and disassembly.',
  'run-configurations': "The run widget, the gutter's ▶ markers and the Run tool window.",
  tests: "Run them from the gutter, rerun the failed ones, go to a failure's source.",
  terminal: 'Tabs and splits, kept across restarts with their own command history.',
};

/** The languages with Rust's page first, the rest in the documentation's order. */
const rustFirst = (all: DocLink[]): DocLink[] => [...all].sort((a, b) => Number(b.id === 'profile-rust') - Number(a.id === 'profile-rust'));

/** A page of the documentation, as a line of an index. */
function IndexEntry({ id, title, summary }: DocLink): JSX.Element {
  return (
    <Link href={`/docs/${id}`} className="group flex h-full flex-col border-t border-ox-line py-5 transition-colors hover:border-ox-muted">
      <span className="type-item flex items-center justify-between gap-4 text-ox-text">
        {title}
        <span aria-hidden className="text-ox-muted transition-transform group-hover:translate-x-0.5 group-hover:text-ox-text">
          →
        </span>
      </span>
      <span className="mt-1.5 line-clamp-3 text-[15px] leading-relaxed text-ox-dim">{IN_SHORT[id] ?? summary}</span>
    </Link>
  );
}

const IndexPage: OssidoPage<'/'> = ({ release, highlights, languages }) => {
  return (
    <main>
      <PageHead
        title="OxIDE: an IDE written in Rust"
        description={TAGLINE}
      />

      {/* Hero: pulled up under the site's sticky header (--bar), so its background shows through the
          header's blur. */}
      <section className="relative -mt-[var(--bar)] -mb-12 overflow-hidden">
        {/* No taller than the hero (a phone's is shorter than 1400 px), so its fade at the bottom is
            always seen rather than cut off by the section's edge. */}
        <MeshGradient className="absolute inset-x-0 top-0 h-[1400px] max-h-full" sizedFor={900} />
        {/* The headline, and what goes with it beside its last line; under it where there's no room. */}
        <div className="relative mx-auto grid max-w-page gap-x-8 gap-y-7 px-page pt-[calc(var(--bar)+clamp(2.5rem,6vw,5rem))] pb-12 lg:grid-cols-[minmax(0,7fr)_minmax(400px,5fr)] lg:items-end lg:pb-16">
          <div>
            <img
              src="/brand/oxide-art-640.jpg"
              alt=""
              width={72}
              height={72}
              className="rise h-[72px] w-[72px] rounded-[17px] shadow-icon ring-1 ring-white/10"
            />
            <h1 style={{ animationDelay: '80ms' }} className="rise type-display mt-7 text-white">
              An IDE <span className="block">written in Rust</span>
            </h1>
          </div>
          <div className="lg:pb-2">
            <p style={{ animationDelay: '160ms' }} className="rise max-w-[40ch] text-balance text-[clamp(17px,1.6vw,20px)] leading-relaxed text-ox-text">
              In the spirit of IntelliJ, from the ground up: native, fast, with no web view or virtual machine in the way.
            </p>
            <div style={{ animationDelay: '240ms' }} className="rise mt-7 flex flex-wrap items-center gap-3">
              <DownloadButton release={release} large wide caption={false} />
              <GlassLink href="/docs/getting-started" wide>Get started</GlassLink>
            </div>
            <p style={{ animationDelay: '300ms' }} className="rise type-caption mt-4 text-ox-label">
              {releaseCaption(release)}
            </p>
          </div>
        </div>

        <div style={{ animationDelay: '380ms' }} className="rise relative mx-auto max-w-page px-page pb-16">
          {/* The window as macOS draws one: a dark outline, a deep soft shadow, and a light inner edge. */}
          <figure className="relative overflow-hidden rounded-window bg-ox-deep shadow-window">
            <img
              src="/screenshots/editor.jpg"
              alt="OxIDE editing a Rust web service: the Project tool window, the editor with rust-analyzer's inlay hints, and the run widget"
              width={2400}
              height={1543}
              className="block h-auto w-full"
            />
            <span aria-hidden className="pointer-events-none absolute inset-0 rounded-window ring-1 ring-inset ring-white/10" />
          </figure>
        </div>
      </section>

      {/* Light on your Mac: the benchmarks' headline numbers, straight after the claim they back up */}
      <Section>
        <SectionHeading title="Light on your Mac">
          <p>
            We opened Rust, Swift, Python and TypeScript projects in OxIDE, in each language's own IDE and in OpenIDEA,
            counting every process each one started.
          </p>
        </SectionHeading>
        <div className="mt-12 grid gap-y-12 lg:grid-cols-3 lg:divide-x lg:divide-ox-line-soft">
          {MEASURES.map((m, i) => (
            <Reveal key={m.label} delay={i * 90} className="lg:px-9 lg:first:pl-0 lg:last:pr-0">
              <Measure label={m.label} group={m.group} format={m.format}>
                {m.note}
              </Measure>
            </Reveal>
          ))}
        </div>
        <div className="mt-10 flex flex-wrap items-baseline justify-between gap-x-8 gap-y-3 border-t border-ox-line-soft pt-5">
          <MoreLink href="/benchmarks">See the benchmarks, and where OxIDE doesn't come first</MoreLink>
          <span className="type-caption text-ox-muted">Measured with OxIDE {VERSIONS.oxide}, on one Mac.</span>
        </div>
      </Section>

      {/* The iPhone app: agents, away from the desk */}
      <Section>
        <div className="grid grid-cols-1 items-center gap-x-16 gap-y-10 lg:grid-cols-2">
          <Reveal>
            <ArtPanel art="stack" className="flex justify-center rounded-panel px-4 py-8 sm:py-14">
              <Phone />
            </ArtPanel>
          </Reveal>
          <div>
            <SectionHeading title="Answer your agents from your phone">
              <p>
                An agent works until it needs you, then it waits. With OxIDE on your iPhone, it needn't wait until you're
                back at your desk.
              </p>
            </SectionHeading>
            <dl className="mt-8">
              {PHONE.map((f) => (
                <div key={f.title} className="border-t border-ox-line-soft py-4">
                  <dt className="font-medium text-ox-text">{f.title}</dt>
                  <dd className="mt-1 leading-relaxed text-ox-dim">{f.body}</dd>
                </div>
              ))}
            </dl>
            <p className="border-t border-ox-line-soft pt-5 leading-relaxed text-ox-dim">
              Your phone connects straight to your Mac, over your network or VPN, with no server in between. It's off until
              you turn it on.
            </p>
            <div className="mt-5">
              <MoreLink href="/docs/mobile-devices">How it works, and how it's kept safe</MoreLink>
            </div>
          </div>
        </div>
      </Section>

      {/* Pull requests, and the version control systems */}
      <Section>
        <SectionHeading title="The whole pull request, beside the code">
          <p>
            Read the conversation, check the build, review the files and merge, in a tab next to the code it changes. Agents
            can push a branch and open one for you, and OxIDE asks you first.
          </p>
        </SectionHeading>
        <Reveal delay={90} className="mt-10">
          <figure className="relative overflow-hidden rounded-window bg-ox-bg shadow-window">
            {/* On a phone, its left side at a size that can be read. */}
            <img
              src="/screenshots/home/pull-request.jpg"
              alt="A GitHub pull request open in OxIDE: its conversation, commits, checks and changed files, with reviewers and labels beside them"
              width={2104}
              height={1290}
              loading="lazy"
              className="block aspect-[4/5] w-full object-cover object-left-top sm:aspect-auto sm:h-auto"
            />
            <span aria-hidden className="pointer-events-none absolute inset-0 rounded-window ring-1 ring-inset ring-white/10" />
          </figure>
        </Reveal>
        <Reveal className="mt-14">
          <h3 className="type-feature text-white">Not only Git</h3>
          <p className="mt-3 max-w-measure leading-relaxed text-ox-dim">
            The same Commit window, log, diffs and blame work in all three. OxIDE finds out which one your project uses.
          </p>
          <ul className="mt-6 grid gap-x-10 md:grid-cols-3">
            {VCS.map((v) => (
              <li key={v.title} className="border-t border-ox-line-soft py-5">
                <MoreLink href={v.href}>{v.title}</MoreLink>
                <p className="mt-2 leading-relaxed text-ox-dim">{v.body}</p>
              </li>
            ))}
          </ul>
        </Reveal>
      </Section>

      {/* What sets it apart */}
      <Standouts />

      {/* Familiar: IntelliJ's keys, everyone's settings, and the languages */}
      <Section>
        <div className="grid items-center gap-x-16 gap-y-10 lg:grid-cols-2">
          <SectionHeading title="Your hands already know it">
            <p>
              IntelliJ's macOS keymap, menus and tool windows, from the first launch. Or bring VS Code's, Sublime Text's,
              Xcode's or another editor's keys and settings.
            </p>
            <div className="mt-6 flex flex-wrap gap-x-6 gap-y-2 text-base">
              <MoreLink href="/docs/keymap">Keymap</MoreLink>
              <MoreLink href="/docs/import-settings">Import your settings</MoreLink>
            </div>
          </SectionHeading>
          <Reveal delay={90}>
            <Panel>
              <dl className="divide-y divide-ox-line-soft">
                {SHORTCUTS.map(([action, keys]) => (
                  <div key={action} className="flex items-center justify-between gap-4 px-5 py-3 sm:px-6">
                    <dt className="text-ox-text">{action}</dt>
                    <dd>
                      <Keys keys={keys} />
                    </dd>
                  </div>
                ))}
              </dl>
            </Panel>
          </Reveal>
        </div>

        <Reveal className="mt-16 grid gap-x-16 gap-y-6 border-t border-ox-line-soft pt-10 lg:grid-cols-2">
          <div>
            <h3 className="type-feature text-white">One IDE for your whole stack</h3>
            <p className="mt-3 max-w-measure leading-relaxed text-ox-dim">
              JetBrains spreads its languages across separate IDEs: RustRover, GoLand, Rider, PyCharm, WebStorm. OxIDE is one
              app. Each language's profile brings its server, debugger, run configurations and tool windows, and turns on when
              it fits the project. Rust comes first; the{' '}
              <Link href="/docs/reference-languages" className="text-ox-link hover:underline">
                languages reference
              </Link>{' '}
              lists every one OxIDE knows.
            </p>
          </div>
          <ul className="flex flex-wrap content-start gap-2">
            {rustFirst(languages).map((l) => (
              <li key={l.id}>
                <Link
                  href={`/docs/${l.id}`}
                  title={l.summary}
                  className="inline-block rounded-full border border-ox-line px-3.5 py-2 text-sm text-ox-label transition-colors hover:border-ox-muted hover:text-white"
                >
                  {l.title}
                </Link>
              </li>
            ))}
          </ul>
        </Reveal>
      </Section>

      {/* Why another one: OxIDE beside OpenIDEA. Prose, so set as prose: no cards. */}
      <Section className="grid gap-x-16 gap-y-10 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)]">
        <div>
          <SectionHeading title="Why another one?" className="lg:sticky lg:top-[calc(var(--bar)+2rem)]">
            <p>
              OpenIDEA already brings IntelliJ's way of working to Rust, and it's growing fast. We love it. OxIDE was
              started in OpenIDEA. We also think there's room for more than one Rust-based JetBrains style IDE and OxIDE
              makes different choices.
            </p>
          </SectionHeading>
        </div>
        <div className="divide-y divide-ox-line-soft">
          {WHY.map((w) => (
            <Reveal key={w.title} className="py-8 first:border-t first:border-ox-line-soft lg:first:border-t-0 lg:first:pt-2 last:pb-0">
              <h3 className="type-feature text-white">{w.title}</h3>
              <p className="type-lead mt-3 max-w-measure text-ox-dim">{w.body}</p>
            </Reveal>
          ))}
        </div>
      </Section>

      {/* Highlights, from the documentation: an index */}
      <Section>
        <SectionHeading title="What's in it">
          <p>A few of the things OxIDE does, each with its page in the documentation.</p>
        </SectionHeading>
        <ul className="mt-10 grid gap-x-10 sm:grid-cols-2 lg:grid-cols-3">
          {highlights.map((h) => (
            <li key={h.id}>
              <IndexEntry {...h} />
            </li>
          ))}
        </ul>
      </Section>

      {/* Closing download */}
      <section className="relative mt-section overflow-hidden border-t border-ox-line-soft">
        {/* The hero's background again, softer, hanging from the top in a half ellipse 150% of the
            section's size: hard along the top, eased out to nothing at the sides and the bottom. */}
        <div className="absolute inset-0 [mask-image:radial-gradient(ellipse_75%_150%_at_50%_0%,black,rgba(0,0,0,0.7)_25%,rgba(0,0,0,0.3)_45%,rgba(0,0,0,0.08)_58%,transparent_66.7%)]">
          <MeshGradient className="absolute inset-0" strength={0.8} seed={18} fades={false} />
        </div>
        <Reveal className="relative mx-auto flex max-w-page flex-col items-center px-page pt-28 pb-32 text-center">
          <img
            src="/brand/oxide-art-640.jpg"
            alt=""
            width={80}
            height={80}
            loading="lazy"
            className="h-20 w-20 rounded-[19px] shadow-icon ring-1 ring-white/10"
          />
          <h2 className="type-page mt-8 text-white">
            {release.channel ? `Try the ${release.channel}` : 'Download OxIDE'}
          </h2>
          <p className="type-lead mt-4 max-w-[48ch] text-ox-label">
            {release.channel ? "It's an early build, so expect rough edges. " : ''}
            Install it by dragging OxIDE to Applications.
          </p>
          <div className="mt-9 flex w-full flex-wrap items-center justify-center gap-3">
            <DownloadButton release={release} large wide caption={false} />
            <GlassLink href="/docs" wide>Read the documentation</GlassLink>
          </div>
          <p className="type-caption mt-4 text-ox-label">
            {releaseCaption(release)}
            <span className="hidden sm:inline"> · </span>
            <Link href="/download" className="mt-1 block text-ox-link hover:underline sm:mt-0 sm:inline">
              Requirements, checksum and installing
            </Link>
          </p>
        </Reveal>
      </section>
    </main>
  );
};

export default IndexPage;
