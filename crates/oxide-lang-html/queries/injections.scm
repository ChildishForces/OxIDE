; tree-sitter-html's `queries/injections.scm` (MIT, LICENSE-tree-sitter-html):
; scripts are JavaScript, styles CSS.

((script_element
  (raw_text) @injection.content)
  (#set! injection.language "javascript"))

((style_element
  (raw_text) @injection.content)
  (#set! injection.language "css"))
