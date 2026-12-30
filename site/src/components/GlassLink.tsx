import type { JSX, ReactNode } from 'react';
import { Link } from '@ossido-labs/ossido';

/**
 * A secondary action as a frosted capsule: a faint fill that blurs what's
 * behind it, and Liquid Glass's edge (a hairline, catching a little light
 * along the top). Beside the blue Download capsule.
 */
export function GlassLink({ href, wide = false, children }: { href: string; /** As wide as a phone, on a phone. */ wide?: boolean; children: ReactNode }): JSX.Element {
  return (
    <Link
      href={href}
      className={`rounded-full border border-white/[0.09] bg-white/[0.04] px-7 py-3 text-[16px] font-medium text-ox-text shadow-glass backdrop-blur-sm transition-colors hover:border-white/[0.14] hover:bg-white/10 ${wide ? 'w-full text-center sm:w-auto' : ''}`}
    >
      {children}
    </Link>
  );
}
