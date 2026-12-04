---
id: lang-html
title: HTML
group: Languages
order: 42
summary: Editing HTML: closing tags filled in as you type, Emmet, Wrap with Tag, completion and formatting from the HTML server, and Open in Browser through OxIDE's built-in web server.
---
OxIDE edits HTML (`.html`, `.htm`, `.xhtml`) with highlighting (including the JavaScript in `<script>` and the CSS in `<style>`), folding, and completion, documentation on hover and formatting from VS Code's HTML server, started with `npx` when it isn't installed.

## Closing tags

- Typing the `>` that ends a start tag adds its closing tag after the caret: `<div class="box">` becomes `<div class="box">|</div>`. Elements without a closing tag (`<br>`, `<img>`, `<input>` and the like) and self-closing tags (`<x />`) are left as they are, and so is a tag whose closing tag already follows.
- Typing `</` finishes the closing tag of the element that's still open: in `<ul><li>Item`, typing `</` gives `</li>`.

Both can be turned off in **Settings ▸ Editor ▸ General ▸ Smart Keys**.

## Wrap with Tag

Select some text (or leave the caret on a line), and choose **Wrap with Tag…** from the editor's context menu or with {{action:ide.findAction}}. Type the tag, with attributes if you like (`span class="note"`), and press Enter: the selection (or the line's text) is put inside it, with its closing tag after.

## Extract Include File

Select whole elements and choose **Refactor ▸ Extract Include File…** (also in the editor's right-click menu under Refactor, and in {{action:refactoring.refactorThis}}). Give the new file a name (`.html` is added if you leave the ending off) and a folder, from the project's folder (the page's own folder to start with). The selection moves into the new file, with its indentation taken back to the left edge, and a server-side include takes its place: `<!--#include virtual="parts/nav.html" -->`, its path relative to the page. With **Replace other occurrences in this file** ticked, the same fragment anywhere else in the page is replaced too. A selection that cuts an element in half can't be extracted, and a file that's already there is never overwritten.

## Emmet

Type an Emmet abbreviation and press {{keys:editor.expandLiveTemplateByTab}} to expand it, as in IntelliJ (after live templates, which go first). It works in HTML, in Vue, Svelte and Astro templates, in JSX and TSX (where a lone name expands only if it's an HTML element's, so identifiers stay as they are), and in CSS, SCSS and LESS:

| Abbreviation | Expands to |
|---|---|
| `div.card#main` | `<div id="main" class="card"></div>` |
| `ul>li.item$*3` | a list of three items, `item1` to `item3` |
| `nav>a[href=/]{Home}+a` | a link with its text, then another |
| `(header>h1)+main` | groups; `^` climbs back up a level |
| `img`, `a`, `input` | with their usual attributes (`src` and `alt`, `href`, `type="text"`) |
| `m10-20` (CSS) | `margin: 10px 20px;` |
| `w50p`, `fz1.5r`, `c#3` | `width: 50%;`, `font-size: 1.5rem;`, `color: #333;` |
| `df`, `pos:a`, `jc:sb` | `display: flex;`, `position: absolute;`, `justify-content: space-between;` |

A name left out comes from its parent (`ul>.x` is an `li`, a row's cells are `td`s, else `div`), `$` numbers repeats (`$$` pads them), and in JSX `class` is `className` and `for` is `htmlFor`. The caret goes to the first empty attribute or element; {{keys:editor.expandLiveTemplateByTab}} moves on to the next.

**Code ▸ Surround with Emmet…** asks for an abbreviation and puts the selection (or the caret's line) inside it: `div.box` wraps it, and `ul>li*` (a `*` without a number) makes a list item of each selected line.

## Documentation and browser support

Hover over an element or attribute, or press {{action:editor.quickDocumentation}}, for its description from MDN, with how widely browsers support it (its Baseline badge and status) and whether it's deprecated. {{action:editor.externalDocumentation}} opens its MDN page in your browser; so it does in style sheets (CSS, SCSS and LESS), for properties, at-rules, pseudo-classes and functions.

## Dropping files in

Drag a file from the Project view, or from another app, into an HTML file, and the tag for it goes in where you let go, its path relative to the page: `<link rel="stylesheet">` for a style sheet, `<script src>` for a script, `<img>` for a picture, `<video>` or `<audio>` for media, and `<a href>` for anything else.

## Open in Browser

{{action:html.openInBrowser}}, or the globe at the top of an HTML file's editor, saves the file and opens it in your web browser. It's served by OxIDE's built-in web server, as IntelliJ's is, so the page's relative links (its stylesheets, scripts and images) load as they would from a website: the address is `http://127.0.0.1:<port>/<token>/` and the file's path in the project.

The server listens on this computer only and serves only the project's files, and every address carries a random token, so other programs and other web pages can't read your files through it. It starts the first time you open a file in the browser and stops when OxIDE quits.

**Settings ▸ Tools ▸ Web Browsers and Preview** chooses the browser (its application name, such as `Firefox`; empty for the system's default) and **Reload pages when files change**: on, an open page reloads by itself when you save a project file, so you see each change without switching to the browser. In [Safe Mode](doc:project-security) nothing is opened, because the page would run the project's scripts.
