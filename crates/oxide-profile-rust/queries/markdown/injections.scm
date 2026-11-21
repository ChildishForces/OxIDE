; Markdown (block) injections for OxIDE (D-080).
;
; Derived from tree-sitter-md 0.5.3 tree-sitter-markdown/queries/injections.scm
; Copyright (c) 2021 Matthias Deiml, MIT licence (see LICENSE-tree-sitter-md
; in the parent folder). Modified by OxIDE:
; - inline content keeps its unnamed children (emphasis and code-span
;   delimiters), as Helix does: without them the inline grammar never sees
;   `**` or backticks;
; - front matter and HTML injections dropped (no grammars for them yet).

(fenced_code_block
  (info_string
    (language) @injection.language)
  (code_fence_content) @injection.content)

((inline) @injection.content
 (#set! injection.language "markdown_inline")
 (#set! injection.include-unnamed-children))
