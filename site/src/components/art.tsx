import { useEffect, useRef, useState, type JSX, type ReactNode } from 'react';
import { Link } from '@ossido-labs/ossido';

import { drawArt } from '../lib/art-grid.ts';

/**
 * The pieces the site's feature pictures are made of: art panels (colour
 * fields under a drafting grid)
 * (scripts/art/, rendered by `npm run brand`), the dark chips and small code
 * windows that read on them, and the arrowed links under a feature.
 */

/** Panels waiting to be drawn: one a frame, so several becoming ready together don't hold one up. */
const waiting = new Set<() => void>();
let pump = 0;

function drawSoon(draw: () => void): void {
  waiting.add(draw);
  if (pump) return;
  const next = () => {
    const [first] = waiting;
    waiting.delete(first);
    first?.();
    pump = waiting.size ? requestAnimationFrame(next) : 0;
  };
  pump = requestAnimationFrame(next);
}

/**
 * A panel of colour: `public/art/<art>.avif`, loaded as it nears the screen.
 * Lightened over the page's background, so nothing in it is darker than the
 * page.
 *
 * The image is the colour field alone; it's toned, and its grain and grid
 * drawn over it, on a canvas at the screen's own pixels (lib/art-grid.ts),
 * redrawn as the panel changes size or moves to a screen of another
 * density. Until that's drawn (or where WebGL isn't to be had), the plain
 * field shows.
 *
 * `eager` loads it now, for one that's off to the side of the screen and
 * about to be brought in.
 */
export function ArtPanel({
  art,
  eager = false,
  className = '',
  children,
}: {
  art: string;
  eager?: boolean;
  className?: string;
  children: ReactNode;
}): JSX.Element {
  const img = useRef<HTMLImageElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [drawn, setDrawn] = useState(false);

  useEffect(() => {
    const image = img.current;
    const out = canvas.current;
    if (!image || !out) return;
    const paint = () => {
      if (image.complete && image.naturalWidth && drawArt(out, image)) setDrawn(true);
    };
    const draw = () => drawSoon(paint);
    const resized = new ResizeObserver(draw);
    resized.observe(out);
    image.addEventListener('load', draw);
    // Another screen's density (the window moved, or the page zoomed).
    let density: MediaQueryList | null = null;
    const watchDensity = () => {
      density?.removeEventListener('change', onDensity);
      density = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      density.addEventListener('change', onDensity);
    };
    const onDensity = () => {
      watchDensity();
      draw();
    };
    watchDensity();
    draw();
    return () => {
      waiting.delete(paint);
      resized.disconnect();
      image.removeEventListener('load', draw);
      density?.removeEventListener('change', onDensity);
    };
  }, [art]);

  return (
    <div className={`relative isolate overflow-hidden bg-ox-bg ${className}`}>
      {/* Hidden once the drawn field has faded in over it. */}
      <img
        ref={img}
        src={`/art/${art}.avif`}
        alt=""
        loading={eager ? 'eager' : 'lazy'}
        decoding="async"
        className={`absolute inset-0 -z-10 h-full w-full object-cover mix-blend-lighten transition-[visibility] delay-500 ${drawn ? 'invisible' : ''}`}
      />
      <canvas
        ref={canvas}
        aria-hidden
        className={`absolute inset-0 -z-10 h-full w-full transition-opacity duration-500 ${drawn ? 'opacity-100' : 'opacity-0'}`}
      />
      {children}
    </div>
  );
}

/**
 * A dark chip that reads on the bright gradient, smaller below a laptop's
 * width, where the pictures are. (No backdrop blur: over a smooth field it
 * can't be seen, and it's redone every frame the picture moves.)
 */
export function Chip({ mono = false, children }: { mono?: boolean; children: ReactNode }): JSX.Element {
  return (
    <span
      className={`inline-block rounded-full bg-black/75 px-2.5 py-1 text-white shadow-sm ring-1 ring-white/10 lg:px-3 lg:py-1.5 ${
        mono ? 'font-mono text-[11px] lg:text-[12px]' : 'text-[12px] lg:text-[13px]'
      }`}
    >
      {children}
    </span>
  );
}

/** A small dark code window, for the cards' pictures. */
export function CodeChip({ title, narrow = false, children }: { title: string; narrow?: boolean; children: ReactNode }): JSX.Element {
  return (
    <div className={`w-full ${narrow ? 'max-w-[200px]' : 'max-w-[260px]'} overflow-hidden rounded-snippet bg-ox-code/95 text-left shadow-snippet ring-1 ring-white/10`}>
      <div className="border-b border-white/10 px-3 py-1.5 text-[11px] text-ox-dim">{title}</div>
      <pre className="px-3 py-2.5 font-mono text-[12px] leading-[1.6] text-ox-label">{children}</pre>
    </div>
  );
}

export function MoreLink({ href, children }: { href: string; children: ReactNode }): JSX.Element {
  return (
    <Link href={href} className="group text-ox-link hover:underline">
      {children}
      {/* Kept with the last word, where the link wraps. */}
      {'\u00a0'}
      <span aria-hidden className="inline-block transition-transform group-hover:translate-x-0.5">
        →
      </span>
    </Link>
  );
}
