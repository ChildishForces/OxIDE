import { useEffect, useRef, type JSX } from 'react';

import { animate, BACKGROUND, flash, indices, sample, SPEC } from '../lib/icon-gradient.ts';
import BLUR_FRAGMENT from '../shaders/mesh-gradient/blur.frag';
import FROST_FRAGMENT from '../shaders/mesh-gradient/frost.frag';
import GLASS_FRAGMENT from '../shaders/mesh-gradient/glass.frag';
import MESH_FRAGMENT from '../shaders/mesh-gradient/mesh.frag';
import MESH_VERTEX from '../shaders/mesh-gradient/mesh.vert';
import QUAD_VERTEX from '../shaders/mesh-gradient/quad.vert';

/**
 * The icon's gradient, animated (Three.js), in the page's colours: OxIDE
 * 0.2's mesh spec drawn as its Coons patches in the page's dark neutrals,
 * moving as the icon's animation moves it (the inner point and its handles
 * swinging), slowed down for a background and leaning toward the pointer,
 * with glows of blue and yellow drifting through now and then; all seen through
 * the icon's fluted glass (its strips, frost, dispersion and bright edges,
 * as oxide-mesh's glass.rs draws them): sharp at the top, blurring toward
 * the bottom (the spec's progressive blur). Drawn at the page's CSS
 * pixels, paused while off screen or in a background tab, and still for
 * people who ask their system for less motion. Three.js loads only when the
 * gradient mounts; without WebGL, the static gradient behind the canvas
 * shows.
 *
 * Five passes: the mesh into a texture, that texture frosted, the frosted
 * picture refracted through the strips, then blurred across and down (the
 * last onto the canvas). The shaders are in src/shaders/mesh-gradient.
 */

/** `#rrggbb` → [r, g, b] in 0..1 (sRGB, as the page's CSS has them). */
function rgb(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

/** Drawn at the page's CSS pixels: the strips' edges are meant to be sharp. */
const SCALE = 1;
/** Lattice steps per patch: smooth curves. */
const STEPS = 24;
/** The icon's loop is 3 s, for a preview; a background takes it far slower. */
const SLOWER = 12;
/** How far the inner point leans toward the pointer. */
const PULL = 0.12;
/** oxide-mesh measures effects' pixel lengths against a 600 px side. */
const REFERENCE_SIDE = 600;
/**
 * The progressive blur, as the 0.2 spec has it: no blur at the top, 26
 * reference pixels at the bottom. For a tall section it stays sharp down to
 * `from` (a fraction of the box) and only then eases in.
 */
const BLUR = { top: 0, bottom: 26, from: 0.4 };

export function MeshGradient({
  className = '',
  /** How much of the gradient shows over the plain base (0..1). */
  strength = 1,
  base = '#121314',
  /** Where its loop starts (seconds), so two on a page don't look alike. */
  seed = 0,
  /**
   * Its own shaping for the hero: darker behind the text, faded out at the
   * bottom. Off where the page shapes it instead (a CSS mask).
   */
  fades = true,
  /**
   * The box height (CSS pixels) whose proportions it keeps: its glass, its
   * flashes and its fades are sized as they'd be in a box this tall, however
   * tall the box is. Leave it out to size them to the box.
   */
  sizedFor,
}: {
  className?: string;
  strength?: number;
  base?: string;
  seed?: number;
  fades?: boolean;
  sizedFor?: number;
}): JSX.Element {
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    let cleanup = () => {};
    let cancelled = false;

    void import('three').then((THREE) => {
      if (cancelled) return;
      let renderer: InstanceType<typeof THREE.WebGLRenderer>;
      try {
        renderer = new THREE.WebGLRenderer({ canvas: el, antialias: false, powerPreference: 'low-power' });
      } catch {
        return; // No WebGL: the static gradient stays.
      }
      renderer.setPixelRatio(1);

      // Pass 1. The spec's canvas units (0..1, y down) fill the view, as
      // ColorFlow stretches a mesh to its canvas.
      const meshScene = new THREE.Scene();
      const meshCamera = new THREE.OrthographicCamera(0, 1, 0, 1, -1, 1);
      const verts = ((SPEC.cols - 1) * STEPS + 1) * ((SPEC.rows - 1) * STEPS + 1);
      const positions = new Float32Array(verts * 3);
      const colors = new Float32Array(verts * 3);
      const geometry = new THREE.BufferGeometry();
      const position = new THREE.BufferAttribute(positions, 3).setUsage(THREE.DynamicDrawUsage);
      const color = new THREE.BufferAttribute(colors, 3).setUsage(THREE.DynamicDrawUsage);
      geometry.setAttribute('position', position);
      geometry.setAttribute('a_color', color);
      geometry.setIndex(new THREE.BufferAttribute(indices(STEPS), 1));
      const meshMaterial = new THREE.ShaderMaterial({
        vertexShader: MESH_VERTEX,
        fragmentShader: MESH_FRAGMENT,
        side: THREE.DoubleSide, // the y-down view flips the winding
      });
      const mesh = new THREE.Mesh(geometry, meshMaterial);
      mesh.frustumCulled = false; // its bounds change every frame
      meshScene.add(mesh);

      // Passes 2 to 5: a full-screen triangle pair each.
      const target = () =>
        new THREE.WebGLRenderTarget(1, 1, { depthBuffer: false, minFilter: THREE.LinearFilter, magFilter: THREE.LinearFilter });
      const meshTarget = target();
      const frostTarget = target();
      const glassTarget = target();
      const blurTarget = target();
      const quadCamera = new THREE.Camera();
      const quad = new THREE.PlaneGeometry(2, 2);
      const g = SPEC.glass;
      const frostUniforms = {
        u_src: { value: meshTarget.texture },
        u_res: { value: new THREE.Vector2(1, 1) },
        u_radius: { value: 0 },
      };
      const glassUniforms = {
        u_src: { value: frostTarget.texture },
        u_res: { value: new THREE.Vector2(1, 1) },
        u_cells: { value: g.cells },
        u_angle: { value: (g.angle * Math.PI) / 180 },
        u_eta: { value: 1 / g.ior },
        u_distortion: { value: 0 },
        u_aberration: { value: BACKGROUND.aberration },
        u_fresnel: { value: BACKGROUND.fresnel },
        u_r0: { value: ((1 - g.ior) / (1 + g.ior)) ** 2 },
      };
      const blurUniforms = (src: unknown, dir: [number, number]) => ({
        u_src: { value: src },
        u_res: { value: new THREE.Vector2(1, 1) },
        u_inset: { value: new THREE.Vector2(0, 0) },
        u_design: { value: 1 },
        u_dir: { value: new THREE.Vector2(...dir) },
        u_top: { value: 0 },
        u_bottom: { value: 0 },
        u_fades: { value: fades ? 1 : 0 },
        u_from: { value: BLUR.from },
        u_base: { value: new THREE.Vector3(...rgb(base)) },
        u_intensity: { value: strength },
      });
      const acrossUniforms = blurUniforms(glassTarget.texture, [1, 0]);
      const downUniforms = blurUniforms(blurTarget.texture, [0, 1]);
      const pass = (fragmentShader: string, uniforms: Record<string, { value: unknown }>, final = false) => {
        const material = new THREE.ShaderMaterial({
          vertexShader: QUAD_VERTEX,
          fragmentShader,
          uniforms,
          defines: final ? { FINAL: '' } : {},
          depthTest: false,
        });
        const scene = new THREE.Scene();
        const m = new THREE.Mesh(quad, material);
        m.frustumCulled = false;
        scene.add(m);
        return { scene, material };
      };
      const frost = pass(FROST_FRAGMENT, frostUniforms);
      const glass = pass(GLASS_FRAGMENT, glassUniforms);
      const across = pass(BLUR_FRAGMENT, acrossUniforms);
      const downward = pass(BLUR_FRAGMENT, downUniforms, true);

      let fit = 1;
      const resize = () => {
        const w = Math.max(1, Math.round(el.clientWidth * SCALE));
        const h = Math.max(1, Math.round(el.clientHeight * SCALE));
        if (el.width === w && el.height === h) return;
        renderer.setSize(w, h, false);
        for (const t of [meshTarget, frostTarget, glassTarget, blurTarget]) t.setSize(w, h);
        for (const u of [frostUniforms, glassUniforms, acrossUniforms, downUniforms]) u.u_res.value.set(w, h);
        // The icon's cells are counted down its height; its pixel lengths
        // scale with that too, so the strips keep the icon's proportions.
        // With `sizedFor`, that height is the canvas it would have in a box
        // that tall (the box plus the canvas's overhang), not this one.
        const box = el.parentElement!;
        const overhang = (el.clientHeight - box.clientHeight) * SCALE;
        const sized = sizedFor ? Math.min(h, sizedFor * SCALE + overhang) : h;
        fit = sized / h;
        const scale = sized / REFERENCE_SIDE;
        glassUniforms.u_cells.value = (g.cells * h) / sized;
        frostUniforms.u_radius.value = BACKGROUND.frost * 20 * scale;
        glassUniforms.u_distortion.value = g.distortion * scale;
        for (const u of [acrossUniforms, downUniforms]) {
          u.u_design.value = Math.min(box.clientHeight, sizedFor ?? box.clientHeight) * SCALE;
          u.u_top.value = BLUR.top * scale;
          u.u_bottom.value = BLUR.bottom * scale;
          u.u_inset.value.set(
            ((el.clientWidth - box.clientWidth) / 2) * SCALE,
            ((el.clientHeight - box.clientHeight) / 2) * SCALE,
          );
        }
      };

      const still = window.matchMedia('(prefers-reduced-motion: reduce)');
      const pointer = { x: 0.5, y: 0.5, tx: 0.5, ty: 0.5 };
      const onMove = (e: PointerEvent) => {
        const r = el.getBoundingClientRect();
        pointer.tx = (e.clientX - r.left) / r.width;
        pointer.ty = (e.clientY - r.top) / r.height;
      };

      let frame = 0;
      let visible = true;
      const start = performance.now() - seed * 1000;
      const loop = SPEC.animation.duration * SLOWER;
      const draw = (now: number) => {
        resize();
        pointer.x += (pointer.tx - pointer.x) * 0.03;
        pointer.y += (pointer.ty - pointer.y) * 0.03;
        const seconds = (now - start) / 1000;
        const phase = (seconds % loop) / loop;
        sample(animate(phase, { at: [pointer.x, pointer.y], by: PULL }, BACKGROUND), STEPS, positions, colors, false);
        flash(positions, colors, seconds, el.width / el.height, fit);
        position.needsUpdate = true;
        color.needsUpdate = true;
        renderer.setRenderTarget(meshTarget);
        renderer.render(meshScene, meshCamera);
        renderer.setRenderTarget(frostTarget);
        renderer.render(frost.scene, quadCamera);
        renderer.setRenderTarget(glassTarget);
        renderer.render(glass.scene, quadCamera);
        renderer.setRenderTarget(blurTarget);
        renderer.render(across.scene, quadCamera);
        renderer.setRenderTarget(null);
        renderer.render(downward.scene, quadCamera);
        if (!still.matches && visible && !document.hidden) frame = requestAnimationFrame(draw);
      };
      const play = () => {
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(draw);
      };

      const seen = new IntersectionObserver(([entry]) => {
        visible = entry.isIntersecting;
        if (visible) play();
      });
      seen.observe(el);
      const onVisibility = () => !document.hidden && play();
      document.addEventListener('visibilitychange', onVisibility);
      window.addEventListener('pointermove', onMove, { passive: true });
      const onResize = () => still.matches && play();
      window.addEventListener('resize', onResize);
      still.addEventListener('change', play);
      el.dataset.ready = 'true';
      play();

      cleanup = () => {
        cancelAnimationFrame(frame);
        seen.disconnect();
        document.removeEventListener('visibilitychange', onVisibility);
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('resize', onResize);
        still.removeEventListener('change', play);
        geometry.dispose();
        quad.dispose();
        meshMaterial.dispose();
        frost.material.dispose();
        glass.material.dispose();
        across.material.dispose();
        downward.material.dispose();
        for (const t of [meshTarget, frostTarget, glassTarget, blurTarget]) t.dispose();
        renderer.dispose();
        renderer.forceContextLoss();
        delete el.dataset.ready;
      };
    });

    return () => {
      cancelled = true;
      cleanup();
    };
  }, [strength, base, seed, fades, sizedFor]);

  return (
    <div aria-hidden className={`pointer-events-none overflow-hidden ${className}`}>
      {/* What shows without WebGL (and before the first frame): the page's dark with a trace of its blue. */}
      <div className="absolute inset-0 bg-[radial-gradient(ellipse_45%_60%_at_45%_45%,rgba(53,116,240,0.08),transparent_70%),radial-gradient(ellipse_40%_45%_at_10%_20%,rgba(57,59,64,0.35),transparent_70%)]" />
      {/* Larger than its box, so the glass and blur have picture past its edges. */}
      <canvas ref={canvas} className="mesh-canvas absolute -inset-16 h-[calc(100%+8rem)] w-[calc(100%+8rem)]" />
      {/* Fine grain over it: no banding in the soft gradients. */}
      <div className="grain absolute inset-0" />
    </div>
  );
}
