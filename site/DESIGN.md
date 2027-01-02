# OxIDE's website: the design system

How the site looks, and why, for anyone (or any agent) changing it. The values live in
`src/styles/global.css`; this says what each is for. Change the two together.

## Principles

1. **It looks like the IDE.** The site's neutrals, blue and code colours are OxIDE's dark theme.
   Someone who downloads the app should recognise it.
2. **One spectacle.** The icon's fluted-glass gradient is the only showy thing. It opens and closes
   the home page, and a still relative (the art panels) backs the feature pictures. Everything
   else is quiet so that it can be loud.
3. **Blue means "you can act on this".** Buttons, links, the current item, and OxIDE's own bar in a
   chart. Never decoration, never a background wash.
4. **Show the evidence.** A claim sits next to its number, its shortcut or its documentation page.
   Where OxIDE doesn't come first, say so.
5. **Hairlines before boxes.** Space and a 1 px line separate things. A panel is for one thing that
   needs a frame.

## Colour

Tailwind names: `bg-ox-bg`, `text-ox-dim`, `border-ox-line`. The site is dark only; the
documentation has both themes (below). Ratios are against the page, `ox-bg`.

### Surfaces and lines

| Token | Value | For |
|---|---|---|
| `ox-bg` | `#121314` | The page |
| `ox-deep` | `#0c0d0e` | Behind a screenshot while it loads |
| `ox-code` | `#161719` | Drawn code snippets |
| `ox-card` | `#191a1c` | Panels |
| `ox-shell` | `#1e1f22` | A step up from a panel: a numbered step, a hovered card |
| `ox-popup` | `#242528` | Key caps, inline code |
| `ox-line-soft` | `#26282b` | The usual hairline: panels, dividers |
| `ox-line` | `#313338` | A stronger one: outlines of things you can press, index rows |

Over the glass gradient, lines and fills are white with some alpha (`white/[0.09]`, `white/[0.04]`)
rather than these greys, so they hold over any colour behind them.

### Text

| Token | Value | Ratio | For |
|---|---|---|---|
| `white` | `#ffffff` | 18.6 | Headings of pages, sections and features; lead figures |
| `ox-text` | `#dfe1e5` | 14.2 | Item headings, body text over the gradient |
| `ox-label` | `#d1d3d9` | 12.4 | Values, chips, captions over the gradient |
| `ox-dim` | `#9fa2a8` | 7.3 | Body text |
| `ox-muted` | `#868a91` | 5.4 | Captions and labels. The quietest colour text may be |
| `ox-faint` | `#6f737a` | 3.9 | Marks only (dots, bullets, chevrons). **Never text** |

### Blue

| Token | Value | For |
|---|---|---|
| `ox-action` | `#2b67e2` | Under white text: the Download button (5.1:1) |
| `ox-action-hover` | `#255ed6` | The same, hovered (5.8:1): deeper, not lighter |
| `ox-blue` | `#3574f0` | Marks with no text on them: the current page's dot |
| `ox-link` | `#6c9df8` | Links in text (6.9:1). Underlined on hover |

### Charts and code

| Token | Value | For |
|---|---|---|
| `data-oxide` | `#4c84f2` | OxIDE, and only OxIDE |
| `data-other` | `#55585e` | Every other IDE. Each is named on its row, so colour never carries it alone |
| `data-peer` | `#a9adb5` | The other IDEs' dots and lines, which are too small for `data-other`. Solid is the language's own IDE, a ring is OpenIDEA |
| `data-ide` | `#8e7be0` | The IDE's own part, in memory charts |
| `data-web` | `#d4863a` | Web views, in memory charts |
| `data-server` | `#33a892` | Language servers, in memory charts |
| `code-keyword` `code-name` `code-attr` `code-run` | `#cf8e6d` `#56a8f5` `#b3ae60` `#5fb865` | Drawn snippets |
| `rec` | `#ff5f57` | The recording dot |

Real code blocks take OxIDE's own colours from `src/styles/code.css`, which `npm run content`
generates. Don't edit it, and don't use these for it.

## Type

Inter for everything; JetBrains Mono for code, paths and commands. Each role is one class that sets
size, line height, weight and spacing. **Colour is separate**: write `type-section text-white`.

| Class | Size | Weight | For |
|---|---|---|---|
| `wordmark` | any | 800, optical size 32 | The name OxIDE as a logo, nothing else |
| `type-display` | 42–88 px | 700, optical size 32 | The home page's headline. One on the site |
| `type-page` | 36–52 px | 600 | A page's `h1`; the closing download |
| `type-section` | 32–44 px | 600 | A section's `h2`; a figure to lead with |
| `type-feature` | 24–30 px | 600 | A heading inside a section |
| `type-item` | 18 px | 600 | An item in a panel, list or index |
| `type-lead` | 17 px | 400 | The paragraph under a heading |
| (default) | 16 px | 400 | Body text, with `leading-relaxed` |
| `type-caption` | 13 px | 400 | Captions, labels, small print |

- Headings are sentence case, with no full stop. Capitals only for the changelog's small New, Improved
  and Fixed labels.
- Text runs to `max-w-measure` (62 characters) at most.
- Numbers that line up or change use `tabular-nums`.
- Don't write a new `text-[clamp(…)]`. If no role fits, the hierarchy is probably wrong.

## Space and width

Tailwind's 4 px steps. The ones that matter:

| Token | Value | For |
|---|---|---|
| `px-page` | 20 px, or past the notch | Every page's side margins |
| `pt-section` | 80–136 px | Above each section. Sections have no space below |
| `max-w-bar` | 1400 px | The header and footer |
| `max-w-page` | 1200 px | Pages |
| `max-w-reading` | 880 px | A page that's one column of text (Download) |

Inside a section: 16 px from heading to lead, 40–48 px from there to the content. In a panel: 32 px.

## Corners, depth and lines

| Token | Value | For |
|---|---|---|
| `rounded-full` | capsule | Anything you press, and tags |
| `rounded-panel` | 16 px | Panels, art panels |
| `rounded-window` | 12 px | App windows (screenshots) |
| `rounded-snippet` | 8 px | Drawn code snippets |
| `rounded-key` | 5 px | Key caps |

Shadows are for things that float over the gradient or the art: `shadow-window`, `shadow-snippet`,
`shadow-icon`, and `shadow-glass` (the inner light on a glass capsule). A panel on the page has a
hairline and no shadow.

## Motion

| What | How |
|---|---|
| Hover and press | Tailwind's `transition-colors` (150 ms). An arrow moves 2 px |
| The header's glass, the menu | 200 ms |
| The hero, on load | `rise`: 18 px up over 0.9 s, parts 60–80 ms apart |
| Scrolled into view | `<Reveal>`: 20 px up over 0.8 s, once; neighbours 90 ms apart |
| A slow page (over 0.1 s) | Fades in over 0.3 s. The site: the icon with light passing over it (1.8 s), a line running under it (1.2 s). The documentation: the page's shape, breathing (1.8 s) |
| A recording | Fades in over its still in 0.3 s, once it has a frame to show |
| The carousel | A critically damped spring, following the pointer |

Everything arrives on `ease-arrive`. Only `transform` and `opacity` move. Everything is still for
people who ask for less motion, and the page is whole before JavaScript runs.

## Components

| Component | Where | Use |
|---|---|---|
| `DownloadButton` | `DownloadButton.tsx` | The one solid blue button. One per view. `wide` fills a phone's width |
| `GitHubLink` | `GitHubLink.tsx` | GitHub's mark, linking to the repository. The headers' last item; on a phone, beside the menu's button (the documentation's bar has no room for it there) |
| `GlassLink` | `GlassLink.tsx` | The second choice beside it, or a panel's main link. `wide` where the button beside it is |
| `MoreLink` | `art.tsx` | A link onwards, with an arrow |
| `Section`, `SectionHeading` | `ui.tsx` | Every section of a page |
| `Panel` | `ui.tsx` | One framed thing. Never a panel in a panel |
| `PanelRow` | `ui.tsx` | Three short points side by side. At most one on a page |
| `Tag` | `ui.tsx` | A state ("alpha"). Not a link |
| `Keys` | `ui.tsx` | A shortcut, a cap for each key, read out by name |
| `Measure` | `bench.tsx` | A figure over the bars it comes from. Side by side only from 1024 px, so the bars have room |
| `Bars`, `ResultsTable` | `bench.tsx` | The benchmarks page: plain bars, and every figure in a table |
| `Overview` | `bench-charts.tsx` | Every IDE as a multiple of OxIDE, on a doubling scale |
| `Spans` | `bench-charts.tsx` | First open (dot) joined to reopening (ring). There the ring means the run, not OpenIDEA, so rows are named |
| `Memory` | `bench-charts.tsx` | Memory at rest in its parts, with a mark at the peak |
| `Second`, `Dots` | `bench-charts.tsx` | A count drawn as one second of lines; one measure across every project |
| `ArtPanel`, `Chip`, `CodeChip` | `art.tsx` | A feature's picture: art, and dark pieces that read on it |
| `Standouts` | `Standouts.tsx` | The home page's carousel. One on the site. A slide has a drawn picture, or a recording that plays once as it comes to the middle |
| `DocsSearch` | `docs/DocsSearch.tsx` | The documentation's search: a button in its bar, and the dialog it opens. Fills a phone's screen |
| `PageHead` | `PageHead.tsx` | Every page's title and description, and its link preview |
| `Phone` | `Phone.tsx` | A screenshot of the iPhone app, in a phone's edge |
| `MeshGradient` | `MeshGradient.tsx` | The glass gradient. The home page's top and bottom only |

**States.** Hover brightens a border or fill, and never dims text. Keyboard focus is a 2 px blue
outline, 2 px clear, set once in `global.css`; the carousel's track is the one exception. The
current item has `aria-current` and a look of its own, not only a colour.

**Icons.** Line icons on a 16 px grid, 1.5–1.6 px strokes, round ends, in `currentColor`. Only where
one says something: not beside every heading. No emoji.

**Pictures.** Screenshots are of the real app and shown whole. Never redraw the interface for
marketing. Drawn snippets are for ideas, not for pretending to be the app.

## The documentation

Its own look, after RustRover's documentation: light by default, dark when chosen. Its colours are
`d-*` (`text-d-muted`, `border-d-line`), defined twice in `global.css`, on `.docs` and on
`html[data-docs-theme='dark'] .docs`. Its text is styled by `.prose`.

- Every new `d-*` colour needs a value in both themes.
- Don't use `ox-*` inside a documentation page, or `d-*` outside one. The bar is the exception: it's
  the site's, and always dark.

| | Light | Dark |
|---|---|---|
| Page | `#ffffff` | `#121314` |
| Text | `#19191c` | `#dfe1e5` |
| Sidebar | `#f4f4f4` | `#191a1c` |
| Code block | `#f7f8fa` | `#161719` |
| Link | `#4f86ea` | `#6c9df8` |
| Tip | `#e7f3ea` | `#1f3325` |
| Note | `#fdf3dc` | `#3a3221` |

**Known gap:** the light theme's link colour is 3.5:1 on white, under the 4.5:1 that text needs. It
matches RustRover's. `#2b67e2` (`ox-action`) would be 5.1:1.

## Voice

- Plain words and short sentences. Say what it does: "Click the ▶ beside a preview and it renders".
- Specific beats superlative. "Whisper runs on your Mac", not "blazing-fast AI voice".
- Contractions are fine. Exclamation marks and "revolutionary" aren't.
- Every number comes from `content/benchmarks.json`, with the version it was measured on. Every
  shortcut comes from the documentation.
- Be generous about other IDEs. Say what they do well before what OxIDE does differently.
- Menu paths use ▸: **File ▸ Open…**

## Before you ship a change

- [ ] Headings use a `type-*` role; there's one `h1`.
- [ ] No new hex colour, shadow or radius in a component: it's a token, or it becomes one here.
- [ ] Text is `ox-muted` or brighter; white text on blue is on `ox-action`.
- [ ] One solid blue button in view.
- [ ] No two neighbouring sections share a layout.
- [ ] It works at 375 px wide, with a keyboard, and with motion off.
