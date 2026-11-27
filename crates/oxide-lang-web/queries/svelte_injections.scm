; Svelte: scripts and `{…}` expressions as TypeScript, styles as SCSS;
; after tree-sitter-svelte's `queries/injections.scm` (MIT), modified: not
; read from `lang`.

(script_element
  (raw_text) @injection.content
  (#set! injection.language "typescript"))

(style_element
  (raw_text) @injection.content
  (#set! injection.language "scss"))

((svelte_raw_text) @injection.content
  (#set! injection.language "typescript"))
