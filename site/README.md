# OxIDE's website

Downloads and documentation for OxIDE, built with [ossido](https://ossido.dev) (React pages, a
Rust server) and exported as a static site. It's a workspace of its own in OxIDE's repository
([ADR 0029](../docs/adr/0029-website-in-this-repository.md)): the app's build never touches it.

```sh
npm install
npm run content           # the newest release's documentation and download (needs gh, signed in)
npm run dev
```

| Page | What it shows | Where its data comes from |
|---|---|---|
| `/` | What OxIDE is, a screenshot, highlights, languages, the download | `content/release.json`, the docs' own titles and summaries |
| `/download` | The build, its SHA-256, installing, the tools to have | `content/release.json` |
| `/changelog` | What changed in each release | `content/changelog.json`: the notes at the top of each GitHub release, or its pull requests' titles; up to 0.3.14, `src/lib/changelog.ts` |
| `/benchmarks` | OxIDE beside other IDEs on the same projects | `content/benchmarks.json`, measured by [`tools/ide-bench`](../tools/ide-bench/README.md) |
| `/docs` | Every page by group, and search | `content/docs.json` |
| `/docs/<page>` | A page, the sidebar, On this page, previous and next | `content/docs.json` |

## The documentation

The pages are OxIDE's own: the ones its Help ▸ OxIDE Documentation window shows on a fresh install
(the default keymap, no plugins), including the reference pages it generates (every action and
shortcut, setting, language and run configuration type). OxIDE writes them.

None of it is committed. The changelog is read from the GitHub releases as the site is built: edit a
release there to change its words. Each release's run attaches `website-data.tar.gz` to the release, made
from the disk image people download (`cargo xtask site pack`), and the site is built from the
newest release's:

```sh
npm run content                       # the newest release's
npm run content -- v0.3.15            # another's
npm run content:local                 # this checkout's documentation, to see a change to it here
                                      # (builds OxIDE; the download stays the release's)
```

That puts in place `content/docs.json` (what `oxide docs export` writes, D-1044),
`content/modified.json` (each page's **Last modified**: the last commit that touched its source;
generated pages take the release's commit's), `content/release.json` and the screenshots, then makes
`public/search-index.json` and `src/styles/code.css` from them. The tests fail if a `doc:` link
points to a page or section that doesn't exist, or if a placeholder wasn't filled.

So the site always documents the version it offers, and **what's on `main` must build with the
newest release's data**: when the export's format changes, the site reads both the old and the new
until a release has the new.

The documentation looks like RustRover's (JetBrains' Writerside): light by default with a theme
switch (kept in `localStorage`, set before the first paint), a dark bar with OxIDE and its version,
search (`⌘K`) and **Get OxIDE**, a collapsible tree of the pages with the current one in blue,
breadcrumbs, **Last modified**, shortcuts as key caps (`⌘Cmd` `⇧Shift` `A`), copyable code blocks,
an "On this page" column and a page of cards for the whole set. The rest of the site keeps OxIDE's
dark look.

`crates/content` renders the pages (`pulldown-cmark`). Code comes coloured by OxIDE itself: the
export has each fenced block as tokens from OxIDE's grammar for its language, and the looks of
their classes in its light and dark themes, which become `src/styles/code.css`, so snippets look as they do in the IDE. Headings get the same anchors the IDE gives them,
so `doc:page#section` links land in the same place, and `doc:` links become `/docs/…`.

### Screenshots

The pages' screenshots are OxIDE's too (its D-1045): a page shows one as
`![What it shows](screenshot:NAME)`, and the export has both themes' pictures, put in
`public/screenshots/docs` (`NAME.light.png`, `NAME.dark.png`). The page shows the one for the
docs' theme. They're taken by `tools/docs-screenshots`; retake them
there; the next release brings them. The tests fail if a page names a picture that wasn't exported.

## The download

`content/release.json` has the version, minimum macOS and architectures, read from the app inside
the release's disk image; the image's size and SHA-256; whether it's notarized and stapled; and its
address on GitHub Releases, which serves it. A release that didn't get its data (or one from before
this) gets it from **Actions ▸ Website Data ▸ Run workflow**, with its tag.

## Building

```sh
npm run dev               # live, while editing
npm run build:static      # the site in out/static
OSSIDO_PORT=3107 npm run build:static   # while `npm run dev` has port 3000
npm run typecheck && npm run lint && npm test
```

`out/static` is plain files. `website.yml` publishes it to GitHub Pages, at
<https://oxide-ide.dev>, when `site/` changes on `main` and after each release. Its links
start at the domain's root, so it can't be served from a folder. Pages are folders with an `index.html`
(`/docs/git/index.html`).

## Design

[DESIGN.md](DESIGN.md) is the site's design system: its colours, type, spacing and components, and
when to use which. The values are in `src/styles/global.css` (`@theme` and the `type-*` utilities),
the shared pieces in `src/components/ui.tsx`. Change them together.

## Layout

- `src/routes/`: pages (`page.tsx`) and their data (`page.rs`); `docs/[page]/page.rs` lists every
  page for the static build (`#[static_paths]`).
- `src/content_types.rs`: the shapes pages are given. ossido reads it for the TypeScript types
  (`@ossido-labs/ossido/types`) and `crates/content` compiles it, so both sides share one definition.
- `src/components/`: the header, footer and download button; `docs/`: search, the sidebar, On this
  page, and a page's body (its links go through the router).
- `public/screenshots/home/`: the home page's recordings and pull request, made from the docs'
  pictures. Run `scripts/home-media.sh` after `npm run content` to bring them up to date (it needs ffmpeg).
  A video is always a `.film`: a still, with the video fading in over it once it has a frame to
  show (`src/lib/film.ts`), as a `poster` goes blank first.
  `phone.jpg` is the iPhone app in the simulator, paired with OxIDE's `fake-mac` example
  (`crates/oxide-companion`), its first session rewritten; it's retaken by hand.
- `public/brand/`, `public/screenshots/`: OxIDE's icon and the home page's
  screenshot. `npm run screenshot` retakes it: a headless `oxide --snapshot` of a copy of OxIDE's
  `axum-service` fixture, with the window's traffic lights drawn on where OxIDE's title bar puts
  them (`scripts/traffic-lights.swift`; a snapshot has only OxIDE's own content).
- `public/brand/link-preview.jpg`: the picture links to the site show in other apps, laid out in
  `scripts/link-preview.html`. Run `npm run link-preview` after `npm run screenshot` or `npm run brand`
  (it needs a Chromium browser). The site's address is `SITE_URL` in
  `src/lib/site.ts`.
- The icon (`public/brand/`, `favicon-32.png`, `apple-touch-icon.png`): `npm run brand` remakes them
  all, the shaped ones compiled from OxIDE's `packaging/macos/OxideLogo.icon` by `actool`, the
  square artwork rendered from the release's spec in `oxide-brand`, checked out beside this repository (`scripts/brand.sh`).
