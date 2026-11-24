; JSON highlighting, after tree-sitter-json's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-json), modified: keys as properties (IntelliJ's
; purple, not strings), before strings (OxIDE's first-match rule).

(comment) @comment

(pair
  key: (string) @property)

(escape_sequence) @escape

(string) @string

(number) @number

[
  (null)
  (true)
  (false)
] @constant.builtin
