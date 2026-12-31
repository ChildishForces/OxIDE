import { useEffect, useRef, useState, type JSX } from 'react';

import { Chip } from './art.tsx';

/**
 * "Agents that know the IDE", as a picture with data moving through it:
 * requests go from each agent into OxIDE, OxIDE calls its tools, and their
 * answers come back up. The connectors are routed as ELK lays out a graph:
 * straight vertical and horizontal runs with rounded corners, joining shared
 * channels above and below OxIDE. They're drawn between where the chips
 * actually are (they wrap differently at each width), measured as the
 * diagram resizes; the data, as pulses of light, is drawn along them on a
 * canvas each frame, paused while the diagram is (mostly) off screen. Still, with no data moving, for people who ask
 * their system for less motion.
 */

const AGENTS = ['Claude Code', 'Agents from the ACP registry', 'Your own agent'];

/** The MCP tools it names (the IDE's, and the documentation's). */
const TOOLS = ['get_file_problems', 'rename_refactoring', 'build_project', 'search_symbol', 'xdebug_evaluate', 'docs_search'];

type Point = [number, number];

/** How round a route's corners are (pixels; less where a run is short). */
const CORNER = 10;

/**
 * An orthogonal route through `points` (each run vertical or horizontal), as
 * ELK draws edges: straight runs, rounded corners.
 */
function route(points: Point[]): string {
  // Drop points that don't turn (repeats, and runs that carry straight on).
  const pts = points.filter((p, i) => {
    const prev = points[i - 1];
    const next = points[i + 1];
    if (prev && Math.abs(prev[0] - p[0]) < 0.5 && Math.abs(prev[1] - p[1]) < 0.5) return false;
    if (!prev || !next) return true;
    const straight = (Math.abs(prev[0] - p[0]) < 0.5 && Math.abs(p[0] - next[0]) < 0.5) || (Math.abs(prev[1] - p[1]) < 0.5 && Math.abs(p[1] - next[1]) < 0.5);
    return !straight;
  });
  let d = `M${pts[0][0].toFixed(1)} ${pts[0][1].toFixed(1)}`;
  for (let i = 1; i < pts.length - 1; i++) {
    const [a, p, b] = [pts[i - 1], pts[i], pts[i + 1]];
    const into = Math.hypot(p[0] - a[0], p[1] - a[1]);
    const out = Math.hypot(b[0] - p[0], b[1] - p[1]);
    const r = Math.min(CORNER, into / 2, out / 2);
    const from: Point = [p[0] - ((p[0] - a[0]) / into) * r, p[1] - ((p[1] - a[1]) / into) * r];
    const to: Point = [p[0] + ((b[0] - p[0]) / out) * r, p[1] + ((b[1] - p[1]) / out) * r];
    d += ` L${from[0].toFixed(1)} ${from[1].toFixed(1)} Q${p[0].toFixed(1)} ${p[1].toFixed(1)} ${to[0].toFixed(1)} ${to[1].toFixed(1)}`;
  }
  const last = pts[pts.length - 1];
  return `${d} L${last[0].toFixed(1)} ${last[1].toFixed(1)}`;
}

/** A chip's box, relative to the diagram. */
interface Box {
  x: number;
  left: number;
  right: number;
  top: number;
  bottom: number;
}

/** Boxes grouped into the rows they've wrapped into, top row first. */
function rowsOf(boxes: Box[]): Box[][] {
  const rows: Box[][] = [];
  for (const b of [...boxes].sort((p, q) => p.top - q.top)) {
    const row = rows.find((r) => Math.abs(r[0].top - b.top) < 4);
    if (row) row.push(b);
    else rows.push([b]);
  }
  return rows;
}

/** Where a route can pass through a row: the middle of the gap between two chips nearest `x`. */
function gapNear(row: Box[], x: number): number {
  const sorted = [...row].sort((p, q) => p.left - q.left);
  const gaps = sorted.slice(1).map((b, i) => (sorted[i].right + b.left) / 2);
  gaps.push(sorted[0].left - 10, sorted[sorted.length - 1].right + 10);
  return gaps.reduce((best, g) => (Math.abs(g - x) < Math.abs(best - x) ? g : best));
}

/**
 * A pulse's layers, head to tail: each a streak ending at the head, longer
 * and fainter than the last, so together they're bright at the head and
 * fade out along the tail (a stroke can't fade along a curve by itself).
 */
const LAYERS = [
  { length: 0.12, alpha: 0.6 },
  { length: 0.25, alpha: 0.38 },
  { length: 0.4, alpha: 0.24 },
  { length: 0.55, alpha: 0.16 },
  { length: 0.72, alpha: 0.1 },
  { length: 1, alpha: 0.06 },
];

/** A pulse's glow: wider, fainter strokes under it (a blur would be redone every frame). */
const GLOW = [
  { width: 9, alpha: 0.07 },
  { width: 5, alpha: 0.14 },
];

/** How much longer each pulse takes than it first did (30% slower). */
const SLOWER = 1 / 0.7;

/** The longest a pulse gets, head to tail (pixels). */
const PULSE = 44;

/** How far (pixels) the data's canvas reaches past the diagram's sides, as routes round a full row do. */
const BLEED = 20;

/** A pulse of data: which connector it rides, which way, and its own beat. */
interface Packet {
  wire: number;
  /** Upward: a tool's answer going back to OxIDE. */
  back: boolean;
  /** Seconds to travel the connector. */
  dur: number;
  /** Where in its trip it starts (seconds). */
  offset: number;
}

export function AgentsDiagram(): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  const paths = useRef<Array<SVGPathElement | null>>([]);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [wires, setWires] = useState<string[]>([]);
  const [packets, setPackets] = useState<Packet[]>([]);

  // The connectors, from where the chips are.
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => {
      const r = el.getBoundingClientRect();
      const at = (node: Element): Box => {
        const b = node.getBoundingClientRect();
        return { x: b.left - r.left + b.width / 2, left: b.left - r.left, right: b.right - r.left, top: b.top - r.top, bottom: b.bottom - r.top };
      };
      const hubNode = el.querySelector('[data-node="oxide"]');
      if (!hubNode) return;
      const hub = at(hubNode);
      const agents = [...el.querySelectorAll('[data-node="agent"]')].map(at);
      const tools = [...el.querySelectorAll<HTMLElement>('[data-node="tool"]')].filter((t) => t.offsetWidth > 0).map(at);
      // Hidden, as the page is while the next one loads: nothing to join.
      if (agents.length === 0 || tools.length === 0) return;
      const agentRows = rowsOf(agents);
      const toolRows = rowsOf(tools);
      // The channels: the shared runs above and below OxIDE that the routes join.
      const above = (agentRows[agentRows.length - 1][0].bottom + hub.top) / 2;
      const below = (hub.bottom + toolRows[0][0].top) / 2;
      const next: string[] = [];
      const kinds: Array<'agent' | 'tool'> = [];
      // Agents: down into the channel above, along it, and down into OxIDE.
      // One in a row above the last goes down through a gap in the rows below it.
      for (const a of agents) {
        const row = agentRows.findIndex((rw) => rw.includes(a));
        const pts: Point[] = [[a.x, a.bottom]];
        let x = a.x;
        for (let k = row + 1; k < agentRows.length; k++) {
          const between = (agentRows[k - 1][0].bottom + agentRows[k][0].top) / 2;
          const gap = gapNear(agentRows[k], x);
          pts.push([x, between], [gap, between]);
          x = gap;
        }
        pts.push([x, above], [hub.x, above], [hub.x, hub.top]);
        next.push(route(pts));
        kinds.push('agent');
      }
      // Tools: down from OxIDE into the channel below, along it, and down to
      // the tool; one in a later row goes down through a gap in the rows above it.
      for (const t of tools) {
        const row = toolRows.findIndex((rw) => rw.includes(t));
        const pts: Point[] = [[hub.x, hub.bottom], [hub.x, below]];
        let x = t.x;
        if (row > 0) {
          x = gapNear(toolRows[0], t.x);
          pts.push([x, below]);
          for (let k = 1; k <= row; k++) {
            const between = (toolRows[k - 1][0].bottom + toolRows[k][0].top) / 2;
            const gap = k < row ? gapNear(toolRows[k], t.x) : t.x;
            pts.push([x, between], [gap, between]);
            x = gap;
          }
          pts.push([t.x, t.top]);
        } else {
          pts.push([t.x, below], [t.x, t.top]);
        }
        next.push(route(pts));
        kinds.push('tool');
      }
      setSize({ w: r.width, h: r.height });
      setWires(next);
      // Requests on every connector; answers back up each tool's. Each on
      // its own beat, so they don't move in step.
      const list: Packet[] = [];
      kinds.forEach((k, i) => {
        list.push({ wire: i, back: false, dur: (2.4 + (i % 3) * 0.5) * SLOWER, offset: i * 0.83 * SLOWER });
        if (k === 'tool') {
          list.push({ wire: i, back: true, dur: (2.8 + (i % 2) * 0.6) * SLOWER, offset: (i * 0.83 + 1.4) * SLOWER });
        }
      });
      setPackets(list);
    };
    measure();
    const seen = new ResizeObserver(measure);
    seen.observe(el);
    return () => seen.disconnect();
  }, []);

  // The data, drawn along its connector each frame.
  useEffect(() => {
    const el = box.current;
    const out = canvas.current;
    const ctx = out?.getContext('2d');
    if (!el || !out || !ctx || packets.length === 0) return;
    const still = window.matchMedia('(prefers-reduced-motion: reduce)');
    // (Soft light: a phone's third pixel wouldn't show.)
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    out.width = Math.round((size.w + BLEED * 2) * dpr);
    out.height = Math.round(size.h * dpr);
    ctx.lineCap = 'round';
    // Measured once, not every frame.
    const lines = wires.map((d, i) => ({ path: new Path2D(d), len: paths.current[i]?.getTotalLength() ?? 0 }));
    let frame = 0;
    let visible = false;
    const clear = () => {
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.clearRect(0, 0, out.width, out.height);
      ctx.setTransform(dpr, 0, 0, dpr, BLEED * dpr, 0);
    };
    const draw = (now: number) => {
      const t = now / 1000;
      clear();
      for (const p of packets) {
        const { path, len } = lines[p.wire];
        if (!len) continue;
        const phase = ((t + p.offset) % p.dur) / p.dur;
        // Its head travels along the connector (back up, for an answer),
        // entering from beyond the start and leaving past the end; each layer
        // is a dash of the connector ending at the head, slid along by its offset.
        const tail = Math.min(PULSE, len * 0.5);
        const forward = phase * (len + tail);
        const head = p.back ? len - forward : forward;
        // In at the start of its trip, out at the end.
        const fade = Math.min(1, phase / 0.15, (1 - phase) / 0.15);
        const streak = (length: number, width: number, alpha: number) => {
          const l = length * tail;
          // Forward, the streak runs back from the head; going up, it trails below it.
          const start = p.back ? head : head - l;
          ctx.setLineDash([l, len + tail * 2]);
          ctx.lineDashOffset = -start;
          ctx.lineWidth = width;
          ctx.globalAlpha = alpha * fade;
          ctx.stroke(path);
        };
        ctx.strokeStyle = p.back ? '#f3dca6' : '#ffffff';
        for (const g of GLOW) streak(0.4, g.width, g.alpha);
        for (const layer of LAYERS) streak(layer.length, p.back ? 1.75 : 2, layer.alpha);
      }
      frame = requestAnimationFrame(draw);
    };
    const play = () => {
      cancelAnimationFrame(frame);
      if (still.matches) clear();
      else if (visible) frame = requestAnimationFrame(draw);
    };
    // A sliver of it at the screen's edge isn't worth drawing for.
    const seen = new IntersectionObserver(
      (entries) => {
        visible = entries[entries.length - 1].intersectionRatio >= 0.25;
        play();
      },
      { threshold: 0.25 },
    );
    seen.observe(el);
    still.addEventListener('change', play);
    return () => {
      cancelAnimationFrame(frame);
      seen.disconnect();
      still.removeEventListener('change', play);
    };
  }, [packets, wires, size]);

  return (
    <div ref={box} className="relative flex flex-col items-center">
      {/* The connectors and their data, behind the chips. The chips are spaced
          wide (and their rows far apart), so the routes between them stay clear;
          closer below a laptop's width, to fit the smaller picture. */}
      <svg aria-hidden className="pointer-events-none absolute inset-0 overflow-visible" width={size.w} height={size.h}>
        {wires.map((d, i) => (
          <path
            key={i}
            ref={(p) => {
              paths.current[i] = p;
            }}
            d={d}
            fill="none"
            stroke="rgba(255,255,255,0.4)"
            strokeWidth="1"
            strokeDasharray="3 4"
          />
        ))}
      </svg>
      <canvas
        ref={canvas}
        aria-hidden
        className="pointer-events-none absolute top-0"
        style={{ left: -BLEED, width: size.w + BLEED * 2, height: size.h }}
      />

      <ul className="relative flex flex-wrap justify-center gap-x-3 gap-y-4 lg:gap-x-5 lg:gap-y-7">
        {AGENTS.map((a) => (
          <li key={a} data-node="agent">
            <Chip>{a}</Chip>
          </li>
        ))}
      </ul>
      <div
        data-node="oxide"
        className="relative my-9 flex items-center gap-3 rounded-xl bg-black/80 px-4 py-2 text-white ring-1 ring-white/10 lg:my-16 lg:px-5 lg:py-3"
      >
        <img src="/brand/oxide-64.png" alt="" width={32} height={32} className="h-8 w-8" />
        <span className="wordmark text-[18px]">OxIDE</span>
      </div>
      <ul className="relative flex max-w-[520px] flex-wrap justify-center gap-x-3 gap-y-4 lg:gap-x-5 lg:gap-y-7">
        {TOOLS.map((t, i) => (
          // The narrowest phones have room for three.
          <li key={t} data-node="tool" className={i > 2 ? 'max-[359px]:hidden' : undefined}>
            <Chip mono>{t}</Chip>
          </li>
        ))}
      </ul>
    </div>
  );
}
