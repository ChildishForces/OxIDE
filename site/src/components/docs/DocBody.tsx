import { useEffect, type JSX } from 'react';
import { useRouter } from '@ossido-labs/ossido';

import { showWhenDrawn } from '../../lib/film.ts';

/**
 * A page's rendered Markdown. Links to the site's other pages go through
 * the router (no full reload); a link with a section scrolls to it once the
 * page has drawn.
 */
export function DocBody({ id, html }: { id: string; html: string }): JSX.Element {
  const router = useRouter();

  // A section asked for in the address (a link from another page, or one
  // opened directly): scroll to it once this page is drawn.
  useEffect(() => {
    const hash = decodeURIComponent(window.location.hash.slice(1));
    if (hash) document.getElementById(hash)?.scrollIntoView();
  }, [id]);

  // Videos of features working (OxIDE's D-1064): the docs' theme's one
  // plays while it's in view, silent and looping; the other theme's isn't
  // loaded. Each fades in over its still once it has a frame to show. For
  // less motion they stay on the still, with controls.
  useEffect(() => {
    const videos = [...document.querySelectorAll<HTMLVideoElement>('.prose .shot video')];
    if (videos.length === 0) return;
    const still = window.matchMedia('(prefers-reduced-motion: reduce)');
    const inView = new Set<HTMLVideoElement>();
    const sync = () => {
      for (const v of videos) {
        // Hidden: the other theme's.
        const shown = v.offsetParent !== null;
        v.controls = still.matches && shown;
        if (shown && inView.has(v) && !still.matches) {
          void v.play().catch(() => {});
        } else if (!v.paused) {
          v.pause();
        }
      }
    };
    const seen = new IntersectionObserver((entries) => {
      for (const e of entries) {
        const v = e.target as HTMLVideoElement;
        if (e.isIntersecting) inView.add(v);
        else inView.delete(v);
      }
      sync();
    });
    for (const v of videos) seen.observe(v);
    const waiting = videos.map(showWhenDrawn);
    // The docs' theme switch changes which one is shown.
    const theme = new MutationObserver(sync);
    theme.observe(document.documentElement, { attributes: true, attributeFilter: ['data-docs-theme'] });
    still.addEventListener('change', sync);
    return () => {
      seen.disconnect();
      for (const stop of waiting) stop();
      theme.disconnect();
      still.removeEventListener('change', sync);
    };
  }, [id]);

  return (
    <div
      className="prose"
      onClick={(e) => {
        // A code block's Copy button.
        const copy = (e.target as HTMLElement).closest('[data-copy]');
        if (copy instanceof HTMLElement) {
          const code = copy.parentElement?.querySelector('pre')?.textContent ?? '';
          void navigator.clipboard.writeText(code).then(() => {
            copy.textContent = 'Copied';
            window.setTimeout(() => (copy.textContent = 'Copy'), 1500);
          });
          return;
        }
        if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        const a = (e.target as HTMLElement).closest('a');
        const href = a?.getAttribute('href');
        if (!a || !href || !href.startsWith('/') || a.target) return;
        e.preventDefault();
        const [path, hash] = href.split('#');
        if (path === window.location.pathname) {
          if (hash) {
            history.pushState(null, '', `#${hash}`);
            document.getElementById(hash)?.scrollIntoView();
          }
          return;
        }
        router.push(href);
      }}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
