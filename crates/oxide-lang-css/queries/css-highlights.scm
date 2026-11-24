; CSS highlighting, after tree-sitter-css's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-css), modified: ordered for OxIDE's first-match
; rule (specific patterns before general ones), punctuation and operators
; left plain, IntelliJ's colours through the platform's capture names.

(comment) @comment

; Custom properties (`--gap`).
((property_name) @variable
  (#match? @variable "^--"))
((plain_value) @variable
  (#match? @variable "^--"))

; Pseudo-classes and elements, attributes.
(pseudo_element_selector (tag_name) @attribute)
(pseudo_class_selector (class_name) @attribute)
(attribute_name) @attribute
(attribute_selector (plain_value) @string)

; Selectors.
(tag_name) @tag
(nesting_selector) @tag
(universal_selector) @tag
(class_name) @type
(id_name) @type
(namespace_name) @type

; Declarations.
(property_name) @property
(feature_name) @property
(function_name) @function

; At-rules.
(at_keyword) @keyword
(to) @keyword
(from) @keyword
(important) @keyword
[
  "@media"
  "@import"
  "@charset"
  "@namespace"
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
