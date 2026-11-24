; SCSS highlighting, after tree-sitter-scss's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-scss) over tree-sitter-css's (MIT,
; LICENSE-tree-sitter-css), modified: SCSS's own patterns first, then CSS's
; (OxIDE's first-match rule), Neovim's `@spell` dropped.

(comment) @comment
(js_comment) @comment

; Mixins, functions and their parameters.
(mixin_statement
  name: (identifier) @function)
(function_statement
  name: (identifier) @function)
(include_statement
  (identifier) @function)
(mixin_statement
  (parameters
    (parameter) @variable.parameter))
(function_statement
  (parameters
    (parameter) @variable.parameter))
(arguments
  (variable) @variable.parameter)

; `$variables`.
(variable) @constant

[
  "@at-root"
  "@debug"
  "@error"
  "@extend"
  "@forward"
  "@mixin"
  "@use"
  "@warn"
  "@function"
  "@return"
  "@include"
  "@while"
  "@each"
  "@for"
  "from"
  "through"
  "in"
] @keyword

; Custom properties (`--gap`).
((property_name) @variable
  (#match? @variable "^--"))

; Pseudo-classes and elements, attributes.
(pseudo_element_selector (tag_name) @attribute)
(pseudo_class_selector (class_name) @attribute)
(attribute_name) @attribute

; Selectors.
(tag_name) @tag
(nesting_selector) @tag
(universal_selector) @tag
(class_name) @type
(id_name) @type

; Declarations.
(property_name) @property
(feature_name) @property
(function_name) @function

; At-rules.
(at_keyword) @keyword
(important) @keyword
[
  "@media"
  "@import"
  "@charset"
  "@supports"
  "@keyframes"
  "and"
  "or"
  "not"
  "only"
] @keyword

; Values.
(string_value) @string
(color_value) @number
(integer_value) @number
(float_value) @number
(unit) @number
