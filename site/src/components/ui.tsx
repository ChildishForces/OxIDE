import type { JSX, ReactNode } from 'react';

import { Reveal } from './Reveal.tsx';

/**
 * The site's shared pieces, as DESIGN.md has them: a page's sections and
 * their headings, panels, tags and key caps. (Buttons are DownloadButton and
 * GlassLink; text links with an arrow, MoreLink in art.tsx.)
 */

/** A section of a page: its space above, at the page's width and margins. */
export function Section({ className = '', children }: { className?: string; children: ReactNode }): JSX.Element {
  return <section className={`mx-auto max-w-page px-page pt-section ${className}`}>{children}</section>;
}

/** A section's heading, and what it's about. */
export function SectionHeading({ title, className = '', children }: { title: string; className?: string; children?: ReactNode }): JSX.Element {
  return (
    <Reveal className={className}>
      <h2 className="type-section text-white">{title}</h2>
      {children && <div className="type-lead mt-4 max-w-measure text-ox-dim">{children}</div>}
    </Reveal>
  );
}

/** A surface a step above the page, with a hairline: for one thing that needs a frame, never one in another. */
export function Panel({ className = '', children }: { className?: string; children: ReactNode }): JSX.Element {
  return <div className={`overflow-hidden rounded-panel border border-ox-line-soft bg-ox-card ${className}`}>{children}</div>;
}

/** A panel divided in three, a short point in each. At most one on a page. */
export function PanelRow({ items, className = '' }: { items: ReadonlyArray<{ title: string; body: string }>; className?: string }): JSX.Element {
  return (
    <Panel className={`grid divide-y divide-ox-line-soft md:grid-cols-3 md:divide-x md:divide-y-0 ${className}`}>
      {items.map((item) => (
        <div key={item.title} className="p-8">
          <h3 className="type-item text-ox-text">{item.title}</h3>
          <p className="mt-2 leading-relaxed text-ox-dim">{item.body}</p>
        </div>
      ))}
    </Panel>
  );
}

/** A state, in a word or three: "alpha", "Marketplace coming soon". Not a link. */
export function Tag({ small = false, children }: { small?: boolean; children: ReactNode }): JSX.Element {
  return (
    <span
      className={`inline-block rounded-full border border-white/[0.09] bg-white/[0.04] font-medium text-ox-label shadow-glass ${
        small ? 'px-2.5 py-0.5 text-[12px]' : 'px-3 py-1 text-[13px]'
      }`}
    >
      {children}
    </span>
  );
}

/** What a key is called, for those who hear it rather than see it. */
const KEY_NAMES: Record<string, string> = { '⇧': 'Shift', '⌘': 'Command', '⌥': 'Option', '⌃': 'Control', '↩': 'Return' };

/** A shortcut, a cap for each key: `<Keys keys="⇧⌘A" />`. */
export function Keys({ keys }: { keys: string }): JSX.Element {
  // A function key (F6) is one cap.
  const caps = keys.match(/F\d+|./gu) ?? [];
  return (
    <span className="inline-flex shrink-0 gap-1">
      <span className="sr-only">{caps.map((k) => KEY_NAMES[k] ?? k).join(' ')}</span>
      {caps.map((k, i) => (
        <kbd
          key={i}
          aria-hidden
          className="inline-flex h-7 min-w-7 items-center justify-center rounded-key border border-ox-line bg-ox-popup px-1.5 font-sans text-[13px] text-ox-label"
        >
          {k}
        </kbd>
      ))}
    </span>
  );
}
