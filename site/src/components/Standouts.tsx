import { useCallback, useEffect, useRef, useState, type CSSProperties, type JSX, type KeyboardEvent, type ReactNode } from 'react';

import { AgentsDiagram } from './AgentsDiagram.tsx';
import { showWhenDrawn } from '../lib/film.ts';
import { ArtPanel, Chip, CodeChip, MoreLink } from './art.tsx';
import { Reveal } from './Reveal.tsx';

/**
 * The home page's "what sets it apart": the things OxIDE does that set it
 * apart from IntelliJ, each from its page in the documentation, as a
 * carousel. Each is a picture on a colour field in OxIDE's colours under a
 * drafting grid (each its own, from scripts/art/, rendered by `npm run
 * brand`), with its heading, text and links under it: no cards.
 *
 * The row bleeds off the page's right edge, the next one showing, and goes
 * round: after the last comes the first again. Each slide is placed by how
 * far it is from the position (in slides), wrapped to within half the row
 * either side, so none is copied and none jumps where it can be seen. It
 * pans with the pointer (a mouse, pen or finger dragged; a trackpad's
 * sideways swipe) and settles on the nearest slide on a spring, a flick
 * carrying it on to the next; the arrows, the dots and the arrow keys move
 * it one at a time (a dot the shorter way round). The one in view is lit,
 * the others dimmed as they move off; clicking a dimmed one brings it in.
 */

interface Slide {
  title: string;
  art: string;
  /** The picture on the art, and how it's laid out in it. */
  picture?: ReactNode;
  /** Or a recording of OxIDE (public/screenshots/home, from scripts/home-media.sh). */
  clip?: { name: string; width: number; height: number };
  body: string;
  links: ReadonlyArray<{ href: string; label: string }>;
}

/** A voice, as the prompt's waveform draws one: how loud, in percent. */
const WAVE = [14, 22, 48, 80, 62, 34, 70, 96, 58, 30, 18, 42, 76, 88, 52, 26, 14, 36, 64, 44, 20, 56, 84, 60, 28, 14];

const SLIDES: ReadonlyArray<Slide> = [
  {
    title: 'Agents that know the IDE',
    art: 'agents',
    picture: <AgentsDiagram />,
    body: "Claude Code, or any agent that speaks the Agent Client Protocol, works in a chat tab beside your code. OxIDE hands it the IDE's own tools, so it searches, renames, builds, debugs and commits the way you would, and checks its work against the problems you see. Review its changes with notes, undo them, or give it a worktree of its own.",
    links: [
      { href: '/docs/coding-agents', label: 'Coding agents' },
      { href: '/docs/mcp-server', label: "The IDE's MCP server" },
    ],
  },
  {
    title: 'SwiftUI previews, live',
    art: 'previews',
    clip: { name: 'swiftui-preview', width: 1720, height: 1080 },
    body: 'Click the ▶ beside a preview and it renders in the Preview window, rebuilt as you edit, on the device you choose, in light or dark. It works, too: press its buttons and type in its fields.',
    links: [{ href: '/docs/live-preview', label: 'Live previews' }],
  },
  {
    title: 'Shaders, drawn as you type',
    art: 'shaders',
    clip: { name: 'shader-preview', width: 1720, height: 1064 },
    body: 'WGSL, GLSL and Metal files open with the shader drawn live beside them, on a plane or a sphere, its uniforms editable under the picture. WebGL and Three.js shaders too, with their textures.',
    links: [{ href: '/docs/shader-preview', label: 'Shader previews' }],
  },
  {
    title: 'Speak instead of typing',
    art: 'voice',
    picture: (
      <div className="flex w-full max-w-[380px] flex-col items-center gap-3">
        <div className="w-full rounded-snippet bg-ox-code/95 p-4 text-left text-[14px] leading-relaxed text-ox-text shadow-snippet ring-1 ring-white/10 lg:text-[15px]">
          Keep the header in view as the page scrolls, and<span className="ml-0.5 inline-block h-[1.1em] w-px translate-y-[0.2em] bg-white" />
          <div className="mt-4 flex items-center gap-3 text-[13px] text-ox-dim">
            <span className="h-2.5 w-2.5 rounded-full bg-rec" />
            <span className="flex h-6 flex-1 items-center gap-[3px]">
              {WAVE.map((h, i) => (
                <span key={i} className="w-[3px] rounded-full bg-ox-label" style={{ height: `${h}%` }} />
              ))}
            </span>
            0:04
          </div>
        </div>
        <Chip>Whisper, on this Mac</Chip>
      </div>
    ),
    body: "Your words are typed about a second after you say them, into the editor, a field or an agent's prompt. Whisper runs on your Mac, so nothing you say leaves it.",
    links: [{ href: '/docs/voice-input', label: 'Voice Input' }],
  },
  {
    title: 'Plugins in WebAssembly',
    art: 'plugins',
    picture: (
      <CodeChip title="my-plugin/">
        <span className="text-ox-dim">├ </span>plugin.toml{'\n'}
        <span className="text-ox-dim">├ </span>grammar/lang.wasm{'\n'}
        <span className="text-ox-dim">├ </span>queries/*.scm{'\n'}
        <span className="text-ox-dim">└ </span>
        <span className="text-code-name">plugin.wasm</span>
      </CodeChip>
    ),
    body: "Languages, themes and keymaps are data, with no code. Inspections, actions and code colouring are WebAssembly components, built against OxIDE's WIT interface.",
    links: [{ href: '/docs/plugins', label: 'Plugins' }],
  },
];

/** A round arrow button. */
function Arrow({ dir, onClick }: { dir: -1 | 1; onClick: () => void }): JSX.Element {
  return (
    <button
      type="button"
      aria-label={dir < 0 ? 'Previous' : 'Next'}
      onClick={onClick}
      className="flex h-10 w-10 items-center justify-center rounded-full border border-ox-line text-ox-text transition-colors hover:border-ox-dim hover:bg-white/5"
    >
      <svg aria-hidden width="16" height="16" viewBox="0 0 16 16" fill="none" className={dir < 0 ? 'rotate-180' : ''}>
        <path d="M3 8h10M9 4l4 4-4 4" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </button>
  );
}

/** The settling spring: its stiffness, critically damped. */
const STIFFNESS = 170;
/** A drag this far (px) is a pan, not a click. */
const SLOP = 6;
/** How far (in slides) a flick's speed (slides a second) carries it. */
const FLING = 0.18;

/** The one it starts on: "Agents that know the IDE". */
const START = 0;

/** The order the others come in when it's revealed, by offset. */
const ENTER_ORDER = [1, -1, 2, -2, 3, -3];

/** `a` modulo `n`, never negative. */
const mod = (a: number, n: number) => ((a % n) + n) % n;

/** Slide `i`'s offset from position `x`, wrapped to within half of `n` either side. */
const offset = (i: number, x: number, n: number) => mod(i - x + n / 2, n) - n / 2;

/** Where a slide at offset `d` goes: its own width and the gap, `d` times. */
const shift = (d: number) => `translate3d(calc(${d * 100}% + ${d} * var(--gap)), 0, 0)`;

/** How lit it is: dimmed as it leaves. */
const light = (d: number) => 1 - Math.min(Math.abs(d), 1) * 0.65;

/** The row's sizes (px), measured when they change rather than as it moves. */
interface Sizes {
  /** The first slide's left edge at rest. */
  edge: number;
  slide: number;
  /** From one slide to the next: its width and the gap. */
  step: number;
  view: number;
}

/**
 * Slide `el` at offset `d`. One more than a slide's width off the screen is
 * hidden, so the browser keeps no picture of it; nearer, it's kept ready.
 */
function place(el: HTMLElement, d: number, { edge, slide, step, view }: Sizes): void {
  const left = edge + d * step;
  const hidden = left > view + slide || left + slide < -slide;
  const visibility = hidden ? 'hidden' : '';
  if (el.style.visibility !== visibility) el.style.visibility = visibility;
  // Those off screen can't be tabbed into.
  const inert = Math.abs(d) > 1.5;
  if (el.inert !== inert) el.inert = inert;
  if (hidden) return;
  el.style.transform = shift(d);
  el.style.opacity = String(light(d));
}

/** Where it is: a dot each, the current one long. */
function Dots({ titles, current, go, className }: { titles: string[]; current: number; go: (i: number) => void; className: string }): JSX.Element {
  return (
    <div className={`-ml-2 items-center sm:-ml-1 ${className}`}>
      {titles.map((title, i) => (
        <button key={title} type="button" aria-label={title} aria-current={i === current} onClick={() => go(i)} className="group flex h-10 min-w-6 items-center justify-center px-2 sm:h-6 sm:min-w-0 sm:px-1">
          <span
            className={`block h-1.5 rounded-full transition-[width,background-color] duration-300 ${
              i === current ? 'w-8 bg-white' : 'w-1.5 bg-ox-faint group-hover:bg-ox-dim'
            }`}
          />
        </button>
      ))}
    </div>
  );
}

const TITLES = SLIDES.map((s) => s.title);

/**
 * A recording of OxIDE, played through once each time its slide comes to
 * the middle, then left on its last frame. Its first frame, a picture under
 * it, until it has one of its own to show, and alone for those who ask for
 * less motion.
 */
function Clip({ name, width, height, playing }: { name: string; width: number; height: number; playing: boolean }): JSX.Element {
  const video = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const el = video.current;
    if (!el || !playing || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const stopWaiting = showWhenDrawn(el);
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        seen.disconnect();
        el.currentTime = 0;
        // (Refused in Low Power Mode, say: the first frame stays.)
        el.play().catch(() => {});
      },
      { threshold: 0.6 },
    );
    seen.observe(el);
    return () => {
      seen.disconnect();
      stopWaiting();
      el.pause();
    };
  }, [playing]);
  return (
    // On a phone, its right half: the preview, where the code would be too small to read.
    <div aria-hidden className="film h-full w-full rounded-snippet shadow-window ring-1 ring-white/15 sm:h-auto">
      <img
        src={`/screenshots/home/${name}.jpg`}
        alt=""
        width={width}
        height={height}
        decoding="async"
        className="h-full w-full object-cover object-right sm:h-auto"
      />
      <video ref={video} muted playsInline preload="none" src={`/screenshots/home/${name}.mp4`} className="object-cover object-right" />
    </div>
  );
}

export function Standouts(): JSX.Element {
  const n = SLIDES.length;
  const track = useRef<HTMLDivElement>(null);
  const [current, setCurrent] = useState(START);
  // Near the screen: every slide's art is loaded and drawn before it's swiped to.
  const [near, setNear] = useState(false);
  const cards = useRef<Array<HTMLElement | null>>([]);
  const sizes = useRef<Sizes | null>(null);
  // The position (in slides), where it's going, and its speed; kept out of
  // React's state, as it changes every frame.
  const motion = useRef({ x: START, target: START, v: 0, frame: 0, last: 0 });
  // A pan just ended: the click it ends with isn't one.
  const panned = useRef(false);

  /** Every slide placed for the position; the current one told. */
  const layout = useCallback(() => {
    const by = sizes.current;
    if (!by) return;
    const { x } = motion.current;
    cards.current.forEach((el, i) => el && place(el, offset(i, x, n), by));
    setCurrent(mod(Math.round(x), n));
  }, [n]);

  /** Moves towards the target on the spring, a frame at a time. */
  const run = useCallback(() => {
    const m = motion.current;
    cancelAnimationFrame(m.frame);
    m.last = performance.now();
    const step = (now: number) => {
      const dt = Math.min((now - m.last) / 1000, 1 / 30);
      m.last = now;
      const a = STIFFNESS * (m.target - m.x) - 2 * Math.sqrt(STIFFNESS) * m.v;
      m.v += a * dt;
      m.x += m.v * dt;
      if (Math.abs(m.target - m.x) < 0.0005 && Math.abs(m.v) < 0.005) {
        m.x = m.target;
        m.v = 0;
        layout();
        return;
      }
      layout();
      m.frame = requestAnimationFrame(step);
    };
    m.frame = requestAnimationFrame(step);
  }, [layout]);

  /** To position `to` (in slides): at once for those who ask for less motion. */
  const settle = useCallback(
    (to: number) => {
      const m = motion.current;
      m.target = to;
      if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
        cancelAnimationFrame(m.frame);
        m.x = to;
        m.v = 0;
        layout();
        return;
      }
      run();
    },
    [layout, run],
  );

  /** One on (or back), from where it's going. */
  const step = useCallback((dir: number) => settle(Math.round(motion.current.target) + dir), [settle]);

  /** Slide `i`, the shorter way round. */
  const go = useCallback(
    (i: number) => {
      const t = Math.round(motion.current.target);
      settle(t + offset(i, t, n));
    },
    [n, settle],
  );

  // Panning: the pointer dragged, and a trackpad's sideways swipe.
  useEffect(() => {
    const el = track.current;
    if (!el) return;
    const m = motion.current;
    const width = () => sizes.current?.step ?? 1;

    let drag: { id: number; startX: number; startY: number; from: number; panning: boolean; samples: [number, number][] } | null = null;

    const down = (e: PointerEvent) => {
      // (A second finger is a pinch, not a pan.)
      if (e.button !== 0 || !e.isPrimary) return;
      cancelAnimationFrame(m.frame);
      m.v = 0;
      drag = { id: e.pointerId, startX: e.clientX, startY: e.clientY, from: m.x, panning: false, samples: [[e.timeStamp, m.x]] };
    };
    const move = (e: PointerEvent) => {
      if (!drag || e.pointerId !== drag.id) return;
      const dx = e.clientX - drag.startX;
      const dy = e.clientY - drag.startY;
      if (!drag.panning) {
        // Up or down first: the page scrolls (a finger), not this.
        if (Math.abs(dy) > SLOP && Math.abs(dy) > Math.abs(dx)) {
          drag = null;
          settle(Math.round(m.x));
          return;
        }
        if (Math.abs(dx) < SLOP) return;
        drag.panning = true;
        el.setPointerCapture(e.pointerId);
        el.dataset.panning = '';
      }
      m.x = drag.from - dx / width();
      m.target = m.x;
      drag.samples.push([e.timeStamp, m.x]);
      if (drag.samples.length > 6) drag.samples.shift();
      layout();
    };
    const up = (e: PointerEvent) => {
      if (!drag || e.pointerId !== drag.id) return;
      const d = drag;
      drag = null;
      delete el.dataset.panning;
      if (!d.panning) {
        // A tap that stopped it on its way: on to the nearest.
        if (m.x !== Math.round(m.x)) settle(Math.round(m.x));
        return;
      }
      panned.current = true;
      // (Only the click that ends it: none comes after a touch.)
      setTimeout(() => (panned.current = false), 0);
      // Its speed over the last few moves, in slides a second.
      const [t0, x0] = d.samples[0];
      const [t1, x1] = d.samples[d.samples.length - 1];
      const v = t1 > t0 ? ((x1 - x0) / (t1 - t0)) * 1000 : 0;
      m.v = v;
      // Where the flick takes it, but never more than one past where it began.
      const to = Math.round(m.x + v * FLING);
      settle(Math.max(Math.round(d.from) - 1, Math.min(Math.round(d.from) + 1, to)));
    };

    let wheelEnd = 0;
    const wheel = (e: WheelEvent) => {
      // Sideways only (a trackpad's swipe, Shift and the wheel): up and down scroll the page.
      const dx = e.deltaX || (e.shiftKey ? e.deltaY : 0);
      if (Math.abs(dx) <= Math.abs(e.shiftKey ? 0 : e.deltaY)) return;
      e.preventDefault();
      cancelAnimationFrame(m.frame);
      m.v = 0;
      m.x += dx / width();
      m.target = m.x;
      layout();
      clearTimeout(wheelEnd);
      wheelEnd = window.setTimeout(() => settle(Math.round(m.x)), 120);
    };

    el.addEventListener('pointerdown', down);
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
    el.addEventListener('wheel', wheel, { passive: false });
    return () => {
      cancelAnimationFrame(m.frame);
      clearTimeout(wheelEnd);
      el.removeEventListener('pointerdown', down);
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      el.removeEventListener('wheel', wheel);
    };
  }, [layout, settle]);

  // Measured, and placed by it, now and whenever the row's width changes.
  useEffect(() => {
    const el = track.current;
    const card = cards.current[0];
    if (!el || !card) return;
    const measure = () => {
      const slide = card.offsetWidth;
      const gap = parseFloat(getComputedStyle(el).columnGap) || 0;
      sizes.current = { edge: parseFloat(getComputedStyle(card).marginLeft) || 0, slide, step: slide + gap, view: el.clientWidth };
      layout();
    };
    measure();
    const resized = new ResizeObserver(measure);
    resized.observe(el);
    resized.observe(card);
    return () => resized.disconnect();
  }, [layout]);

  useEffect(() => {
    const el = track.current;
    if (!el) return;
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        setNear(true);
        seen.disconnect();
      },
      { rootMargin: '800px 0px' },
    );
    seen.observe(el);
    return () => seen.disconnect();
  }, []);

  // Revealed: the others come in after the first, one after another. Not
  // if it's on screen as the page loads, nor for less motion.
  useEffect(() => {
    const el = track.current;
    if (!el || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    if (el.getBoundingClientRect().top < window.innerHeight * 0.9) return;
    el.dataset.enter = 'hidden';
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        el.dataset.enter = 'shown';
        seen.disconnect();
      },
      { rootMargin: '0px 0px -8% 0px' },
    );
    seen.observe(el);
    return () => seen.disconnect();
  }, []);

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      e.preventDefault();
      step(e.key === 'ArrowRight' ? 1 : -1);
    }
  };

  return (
    <section className="overflow-x-clip pt-section" aria-roledescription="carousel" aria-label="What sets it apart">
      <div className="mx-auto max-w-page px-page">
        <Reveal className="flex flex-wrap items-end justify-between gap-6">
          <div>
            <h2 className="type-section max-w-[20ch] text-white">
              What sets it apart
            </h2>
            <p className="mt-4 type-lead max-w-measure text-ox-dim">
              OxIDE works the way IntelliJ does. Here's what it does differently.
            </p>
          </div>
          <div className="hidden gap-2 sm:flex">
            <Arrow dir={-1} onClick={() => step(-1)} />
            <Arrow dir={1} onClick={() => step(1)} />
          </div>
        </Reveal>
        {/* A phone's controls: over the slides, where they're on screen with the picture. */}
        <Reveal className="mt-6 flex items-center justify-between sm:hidden">
          <Dots titles={TITLES} current={current} go={go} className="flex" />
          <div className="flex gap-2">
            <Arrow dir={-1} onClick={() => step(-1)} />
            <Arrow dir={1} onClick={() => step(1)} />
          </div>
        </Reveal>
      </div>

      {/* The slides in one cell, each moved from the page's left margin. */}
      <Reveal>
        <div
          ref={track}
          tabIndex={0}
          onKeyDown={onKey}
          onClickCapture={(e) => {
            if (panned.current) {
              panned.current = false;
              e.preventDefault();
              e.stopPropagation();
            }
          }}
          className="mt-5 grid cursor-grab gap-x-[var(--gap)] touch-pan-y select-none outline-none [--edge:max(20px,env(safe-area-inset-left),calc((100vw-1200px)/2+20px))] [--gap:12px] [--slide:calc(100vw-56px)] data-[panning]:cursor-grabbing sm:mt-12 sm:[--gap:24px] sm:[--slide:min(72vw,860px,130svh)] [&_a]:[-webkit-user-drag:none]"
        >
          {SLIDES.map((s, i) => {
            const on = i === current;
            const d = offset(i, START, n);
            return (
              <article
                key={s.art}
                ref={(el) => {
                  cards.current[i] = el;
                }}
                aria-roledescription="slide"
                aria-label={`${i + 1} of ${n}: ${s.title}`}
                // A dimmed one is brought in, its links not followed.
                onClickCapture={
                  on
                    ? undefined
                    : (e) => {
                        e.preventDefault();
                        go(i);
                      }
                }
                className={`ml-[var(--edge)] w-[var(--slide)] [grid-area:1/1] will-change-transform ${on ? '' : 'cursor-pointer'}`}
                style={{
                  transform: shift(d),
                  opacity: light(d),
                }}
              >
                <div
                  data-enter-slide={d === 0 ? undefined : ''}
                  style={
                    {
                      // From its side, each in its turn: the next, the one before, then those further out.
                      '--enter-x': d < 0 ? '-32px' : '48px',
                      '--enter-delay': `${300 + ENTER_ORDER.indexOf(d) * 240}ms`,
                    } as CSSProperties
                  }
                >
                  <ArtPanel
                    art={s.art}
                    eager={near}
                    className="pointer-events-none flex aspect-[4/5] min-h-[380px] items-center justify-center rounded-panel p-4 sm:aspect-[16/10] sm:min-h-0 sm:p-6 lg:p-12"
                  >
                    {s.clip ? <Clip {...s.clip} playing={on} /> : s.picture}
                  </ArtPanel>
                  <div className="mt-6 grid gap-3 sm:mt-8 sm:gap-4 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)] lg:gap-10">
                    <h3 className="type-feature text-white">{s.title}</h3>
                    <div className="flex flex-col gap-4">
                      <p className="text-[16px] leading-relaxed text-ox-dim">{s.body}</p>
                      <div className="flex flex-wrap gap-x-6 gap-y-2">
                        {s.links.map((l) => (
                          <MoreLink key={l.href} href={l.href}>
                            {l.label}
                          </MoreLink>
                        ))}
                      </div>
                    </div>
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      </Reveal>

      <div className="mx-auto mt-10 hidden max-w-page px-page sm:block">
        <Dots titles={TITLES} current={current} go={go} className="flex" />
      </div>
    </section>
  );
}
