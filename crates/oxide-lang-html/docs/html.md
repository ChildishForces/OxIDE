---
id: lang-html
title: HTML
group: Languages
order: 42
summary: Editing HTML: closing tags filled in as you type, Wrap with Tag, completion and formatting from the HTML server, and Open in Browser through OxIDE's built-in web server.
---
OxIDE edits HTML (`.html`, `.htm`, `.xhtml`) with highlighting (including the JavaScript in `<script>` and the CSS in `<style>`), folding, and completion, documentation on hover and formatting from VS Code's HTML server, started with `npx` when it isn't installed.

## Closing tags

- Typing the `>` that ends a start tag adds its closing tag after the caret: `<div class="box">` becomes `<div class="box">|</div>`. Elements without a closing tag (`<br>`, `<img>`, `<input>` and the like) and self-closing tags (`<x />`) are left as they are, and so is a tag whose closing tag already follows.
- Typing `</` finishes the closing tag of the element that's still open: in `<ul><li>Item`, typing `</` gives `</li>`.

Both can be turned off in **Settings ▸ Editor ▸ General ▸ Smart Keys**.

## Wrap with Tag

Select some text (or leave the caret on a line), and choose **Wrap with Tag…** from the editor's context menu or with {{action:ide.findAction}}. Type the tag, with attributes if you like (`span class="note"`), and press Enter: the selection (or the line's text) is put inside it, with its closing tag after.

## Open in Browser

{{action:html.openInBrowser}}, or the globe at the top of an HTML file's editor, saves the file and opens it in your web browser. It's served by OxIDE's built-in web server, as IntelliJ's is, so the page's relative links (its stylesheets, scripts and images) load as they would from a website: the address is `http://127.0.0.1:<port>/<token>/` and the file's path in the project.

The server listens on this computer only and serves only the project's files, and every address carries a random token, so other programs and other web pages can't read your files through it. It starts the first time you open a file in the browser and stops when OxIDE quits.

**Settings ▸ Tools ▸ Web Browsers and Preview** chooses the browser (its application name, such as `Firefox`; empty for the system's default) and **Reload pages when files change**: on, an open page reloads by itself when you save a project file, so you see each change without switching to the browser. In [Safe Mode](doc:project-security) nothing is opened, because the page would run the project's scripts.
