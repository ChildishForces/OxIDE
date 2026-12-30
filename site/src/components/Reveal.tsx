import { useEffect, useRef, type ElementType, type JSX, type ReactNode } from 'react';

/**
 * Fades its children up as they scroll into view, once. `delay` (ms)
 * staggers neighbours. Shown at once for people who ask for less motion, and
 * before JavaScript runs (the page is whole without it).
 */
export function Reveal({
  children,
  delay = 0,
  as: Tag = 'div',
  className = '',
}: {
  children: ReactNode;
  delay?: number;
  as?: ElementType;
  className?: string;
}): JSX.Element {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    // Already on screen when the page loads: no fade, nothing jumps.
    const r = el.getBoundingClientRect();
    if (r.top < window.innerHeight * 0.9) return;
    el.dataset.reveal = 'hidden';
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        el.style.transitionDelay = `${delay}ms`;
        el.dataset.reveal = 'shown';
        seen.disconnect();
      },
      { rootMargin: '0px 0px -8% 0px' },
    );
    seen.observe(el);
    return () => seen.disconnect();
  }, [delay]);
  return (
    <Tag ref={ref} className={className}>
      {children}
    </Tag>
  );
}
