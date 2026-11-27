; Ignore files (.gitignore, .dockerignore…), after
; tree-sitter-gitignore's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-gitignore), modified: patterns plain, as IntelliJ
; shows them; negation and wildcards as keywords.

[
  (comment_marker)
  (comment_text)
] @comment

[
  (negation)
  (set_negation)
] @keyword

[
  (wildcard)
  (recursive_wildcard)
  (single_character)
] @keyword

(escape) @string.escape

(class_name) @type
