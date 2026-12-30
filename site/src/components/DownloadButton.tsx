import type { JSX } from 'react';
import type { Release } from '@ossido-labs/ossido/types';

import { releaseCaption } from '../lib/release.ts';

function DownloadIcon(): JSX.Element {
  return (
    <svg viewBox="0 0 16 16" aria-hidden className="h-4 w-4" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M8 2v8.5M4.5 7 8 10.5 11.5 7M3 13.5h10" />
    </svg>
  );
}

export function DownloadButton({
  release,
  large = false,
  wide = false,
  caption = true,
  center = false,
}: {
  release: Release;
  large?: boolean;
  /** As wide as a phone, on a phone. */
  wide?: boolean;
  /** The version and requirements under it (off when shown elsewhere). */
  caption?: boolean;
  center?: boolean;
}): JSX.Element {
  return (
    <div className={`flex flex-col gap-2 ${center ? 'items-center' : 'items-start'} ${wide ? 'w-full sm:w-auto' : ''}`}>
      <a
        href={release.url}
        download={release.file}
        className={`inline-flex items-center gap-2.5 rounded-full bg-ox-action font-medium text-white transition-colors hover:bg-ox-action-hover ${
          large ? 'px-7 py-3 text-[16px]' : 'px-5 py-2.5 text-[15px]'
        } ${wide ? 'w-full justify-center sm:w-auto' : ''}`}
      >
        <DownloadIcon />
        Download for macOS
      </a>
      {caption && <span className="type-caption text-ox-muted">{releaseCaption(release)}</span>}
    </div>
  );
}
