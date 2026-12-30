import { useEffect } from 'react';

/**
 * Keeps the page still while something's open over it, without its shifting
 * sideways as a desktop browser's scroll bar goes: the bar's width is kept as
 * padding while it's gone.
 */
export function useStillPage(still: boolean): void {
  useEffect(() => {
    if (!still) return;
    const html = document.documentElement;
    const { overflow, paddingRight } = html.style;
    const bar = window.innerWidth - html.clientWidth;
    html.style.overflow = 'hidden';
    if (bar > 0) html.style.paddingRight = `${bar}px`;
    return () => {
      html.style.overflow = overflow;
      html.style.paddingRight = paddingRight;
    };
  }, [still]);
}
