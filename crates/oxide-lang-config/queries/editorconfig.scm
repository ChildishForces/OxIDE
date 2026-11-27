; EditorConfig, after tree-sitter-editorconfig's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-editorconfig), modified: section globs as
; TOML's tables (the type colour), punctuation plain.

[
  (comment_marker)
  (comment_text)
] @comment

[
  (wildcard)
  (recursive_wildcard)
  (single_character)
] @keyword

[
  (glob_literal)
  (set_text)
] @type

(escape) @string.escape

(key_text) @property

(integer) @number

(value_text) @string
