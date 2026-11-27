; .gitattributes, after tree-sitter-gitattributes' `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-gitattributes), modified: OxIDE's capture
; names; patterns plain and wildcards as keywords (as ignore files);
; git's own attributes (text, eol, diff, merge, filter…) as keywords.

(comment) @comment

[
  (pattern_negation)
  (redundant_escape)
  (trailing_slash)
  (ignored_value)
] @error

(macro_tag) @keyword

(macro_def
  macro_name: (_) @property)

(attribute
  (builtin_attr) @keyword)

(attribute
  (attr_name) @property)

[
  (attr_reset)
  (attr_unset)
  (attr_set)
] @operator

(string_value) @string

(boolean_value) @constant.builtin

[
  (ansi_c_escape)
  (escaped_char)
] @string.escape

[
  (wildcard)
  (range_negation)
] @keyword

(character_class) @constant
