import { useState, type JSX } from 'react';

/** Copies `text`, and says so for a moment. */
export function CopyButton({ text, label = 'Copy' }: { text: string; label?: string }): JSX.Element {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      onClick={() => {
        void navigator.clipboard.writeText(text).then(() => {
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1500);
        });
      }}
      className="shrink-0 rounded-md border border-ox-line px-2.5 py-1 text-xs text-ox-dim transition-colors hover:bg-ox-shell hover:text-ox-text"
    >
      <span aria-live="polite">{copied ? 'Copied' : label}</span>
    </button>
  );
}
