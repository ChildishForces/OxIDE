; Regular expressions for OxIDE (D-531), from tree-sitter-regex's
; queries/highlights.scm (MIT, LICENSE-tree-sitter-regex), modified: in
; IntelliJ's RegExp colours, syntax characters (groups, classes,
; quantifiers, alternation, anchors) as keywords, escapes as string escapes,
; group names as properties; literal characters keep the string's colour.

[
  (identity_escape)
  (control_letter_escape)
  (character_class_escape)
  (control_escape)
] @string.escape

[
  (start_assertion)
  (end_assertion)
  (boundary_assertion)
  (non_boundary_assertion)
] @keyword

(group_name) @property

[
  "("
  ")"
  "(?"
  "(?:"
  "(?<"
  "(?P<"
  "(?P="
  ">"
  "["
  "]"
  "{"
  "}"
  "[:"
  ":]"
  "*"
  "+"
  "?"
  "|"
  "="
  "!"
] @keyword

(count_quantifier
  [
    (decimal_digits) @number
    "," @keyword
  ])

(inline_flags_group
  "-"? @keyword
  ":"? @keyword)
(flags) @keyword

(character_class
  [
    "^" @keyword
    (class_range "-" @keyword)
  ])

(posix_class_name) @constant
