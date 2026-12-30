import type { JSX, ReactNode } from 'react';
import { Link } from '@ossido-labs/ossido';
import type { OssidoPage } from '@ossido-labs/ossido/types';

import { PageHead } from '../../components/PageHead.tsx';
import { DownloadButton } from '../../components/DownloadButton.tsx';
import { sizeLabel, versionLabel } from '../../lib/release.ts';
import { longDate } from '../../lib/dates.ts';
import { CopyButton } from '../../components/CopyButton.tsx';

function Row({ label, children }: { label: string; children: ReactNode }): JSX.Element {
  return (
    <div className="grid gap-1 border-b border-ox-line-soft px-5 py-3.5 last:border-b-0 sm:grid-cols-[180px_1fr] sm:gap-4">
      <dt className="text-sm text-ox-muted">{label}</dt>
      <dd className="min-w-0 text-[15px] text-ox-label">{children}</dd>
    </div>
  );
}

function Step({ n, title, children }: { n: number; title: string; children: ReactNode }): JSX.Element {
  return (
    <li className="flex gap-4">
      <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-ox-shell text-sm font-semibold text-ox-text">
        {n}
      </span>
      <div className="pt-0.5">
        <h3 className="font-medium text-ox-text">{title}</h3>
        <div className="mt-1 leading-relaxed text-ox-dim">{children}</div>
      </div>
    </li>
  );
}

function Code({ children }: { children: string }): JSX.Element {
  return <code className="rounded bg-ox-popup px-1.5 py-0.5 font-mono text-[0.86em] text-ox-text">{children}</code>;
}

const DownloadPage: OssidoPage<'/download'> = ({ release }) => {
  const date = longDate(release.date);
  const verify = `shasum -a 256 ~/Downloads/${release.file}`;
  return (
    <main className="mx-auto max-w-reading px-page py-16">
      <PageHead
        title={`Download OxIDE ${release.version}`}
        description={`Download OxIDE ${versionLabel(release)} for macOS.`}
      />

      <h1 className="type-page text-white">Download OxIDE</h1>
      <p className="mt-3 text-lg text-ox-dim">
        {versionLabel(release)} for macOS on {release.architecture}.
        {release.channel ? ' An early build: expect rough edges.' : ''}
      </p>
      <div className="mt-8">
        <DownloadButton release={release} large />
      </div>

      <h2 className="mt-16 text-xl font-semibold text-ox-text">This build</h2>
      <dl className="mt-4 overflow-hidden rounded-xl border border-ox-line-soft bg-ox-card">
        <Row label="Version">{versionLabel(release)}</Row>
        <Row label="Published">{date}</Row>
        <Row label="File">
          <a href={release.url} download={release.file} className="text-ox-link hover:underline">
            {release.file}
          </a>{' '}
          <span className="text-ox-muted">({sizeLabel(release.size)})</span>
        </Row>
        <Row label="Runs on">
          macOS {release.minimum_macos} or later, {release.architecture}
        </Row>
        <Row label="Signed">
          {release.notarized ? 'Developer ID, notarized by Apple' : 'Not notarized: macOS will ask before opening it'}
        </Row>
        <Row label="SHA-256">
          <div className="flex items-start gap-3">
            <code className="min-w-0 break-all font-mono text-[13px] text-ox-label">{release.sha256}</code>
            <CopyButton text={release.sha256} />
          </div>
        </Row>
      </dl>
      <p className="mt-3 text-sm text-ox-muted">
        To check the download, run <Code>{verify}</Code> in Terminal and compare what it prints with the SHA-256 above.
      </p>

      <h2 className="mt-16 text-xl font-semibold text-ox-text">Installing</h2>
      <ol className="mt-6 flex flex-col gap-6">
        <Step n={1} title="Open the disk image">
          Double-click <Code>{release.file}</Code> in Downloads.
        </Step>
        <Step n={2} title="Drag OxIDE to Applications">
          Then eject the disk image.
        </Step>
        <Step n={3} title="Open a project">
          Start OxIDE and choose <strong className="text-ox-label">File ▸ Open…</strong> to open a project folder. It reopens
          your projects next time. See{' '}
          <Link href="/docs/getting-started" className="text-ox-link hover:underline">
            Getting started
          </Link>
          .
        </Step>
        <Step n={4} title="Optionally, the oxide command">
          <strong className="text-ox-label">Tools ▸ Create Command-line Launcher…</strong> adds an <Code>oxide</Code>{' '}
          command, so <Code>oxide ~/code/my-service</Code> opens a folder from a terminal.
        </Step>
      </ol>

      <h2 className="mt-16 text-xl font-semibold text-ox-text">Your languages' tools</h2>
      <p className="mt-3 leading-relaxed text-ox-dim">
        OxIDE doesn't bundle languages' compilers and servers: it uses the ones you have, installed as you normally would.
        For code insight and running code:
      </p>
      <ul className="mt-4 flex flex-col gap-2.5 leading-relaxed text-ox-dim">
        <li>
          <strong className="text-ox-label">Rust:</strong> rustup, with rust-analyzer (
          <Code>rustup component add rust-analyzer</Code>).{' '}
          <Link href="/docs/profile-rust" className="text-ox-link hover:underline">
            Rust and Cargo
          </Link>
        </li>
        <li>
          <strong className="text-ox-label">Swift:</strong> Xcode.{' '}
          <Link href="/docs/profile-swift" className="text-ox-link hover:underline">
            Swift, SwiftPM and Xcode
          </Link>
        </li>
        <li>
          <strong className="text-ox-label">JavaScript and TypeScript:</strong> Node, Bun or Deno; for code insight, the
          project's TypeScript 7, or typescript-language-server.{' '}
          <Link href="/docs/profile-typescript" className="text-ox-link hover:underline">
            JavaScript and TypeScript
          </Link>
        </li>
        <li>
          <strong className="text-ox-label">Version control:</strong> Git.{' '}
          <Link href="/docs/git" className="text-ox-link hover:underline">
            Git
          </Link>
        </li>
      </ul>
      <p className="mt-4 text-sm text-ox-muted">
        The{' '}
        <Link href="/docs/reference-languages" className="text-ox-link hover:underline">
          languages reference
        </Link>{' '}
        says which server and debugger each language uses.
      </p>

      <h2 className="mt-16 text-xl font-semibold text-ox-text">Updates</h2>
      <p className="mt-3 leading-relaxed text-ox-dim">
        There are no automatic updates yet: new builds come as a new download from this page.
      </p>
    </main>
  );
};

export default DownloadPage;
