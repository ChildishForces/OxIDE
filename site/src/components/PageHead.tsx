import type { JSX } from 'react';
import { useRouter } from '@ossido-labs/ossido';

import { SITE_URL } from '../lib/site.ts';

/** The preview's picture (`npm run link-preview` makes it). */
const PICTURE = `${SITE_URL}/brand/link-preview.jpg`;
const PICTURE_ALT = 'OxIDE, an IDE written in Rust, with its editor open on a Rust project';

/**
 * A page's title and description, and what a link to it shows in other apps.
 * One picture only: given a second (the square logo, for small thumbnails),
 * Apple's previews crop the two side by side.
 */
export function PageHead({ title, description }: { title: string; description: string }): JSX.Element {
  const { pathname } = useRouter();
  return (
    <>
      <title>{title}</title>
      <meta name="description" content={description} />
      <meta property="og:type" content="website" />
      <meta property="og:title" content={title} />
      <meta property="og:description" content={description} />
      {SITE_URL && <meta property="og:url" content={`${SITE_URL}${pathname}`} />}
      <meta property="og:image" content={PICTURE} />
      <meta property="og:image:width" content="1200" />
      <meta property="og:image:height" content="630" />
      <meta property="og:image:alt" content={PICTURE_ALT} />
      <meta name="twitter:card" content="summary_large_image" />
      <meta name="twitter:image" content={PICTURE} />
      <meta name="twitter:image:alt" content={PICTURE_ALT} />
    </>
  );
}
