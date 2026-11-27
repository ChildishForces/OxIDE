; Patches and diffs, after tree-sitter-diff's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-diff), modified: additions and deletions as
; `diff.plus` and `diff.minus` (the theme's), hunk headers as labels.

[
  (addition)
  (new_file)
] @diff.plus

[
  (deletion)
  (old_file)
] @diff.minus

(commit) @constant

(location) @label

(command) @keyword
