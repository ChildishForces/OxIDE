; JSX, before the rest (in .js, .jsx and .tsx files).
; Adapted from tree-sitter-javascript 0.25.0's highlights-jsx.scm (MIT;
; see LICENSE-tree-sitter-javascript). Modified: components (capitalised
; names, and dotted ones) as types; the brackets as tags, as IntelliJ
; shows them.

(jsx_opening_element
  name: (identifier) @tag (#match? @tag "^[a-z][^.]*$"))
(jsx_closing_element
  name: (identifier) @tag (#match? @tag "^[a-z][^.]*$"))
(jsx_self_closing_element
  name: (identifier) @tag (#match? @tag "^[a-z][^.]*$"))

(jsx_opening_element
  name: [(identifier) (member_expression)] @type)
(jsx_closing_element
  name: [(identifier) (member_expression)] @type)
(jsx_self_closing_element
  name: [(identifier) (member_expression)] @type)

(jsx_attribute (property_identifier) @attribute)

(jsx_opening_element ["<" ">"] @tag)
(jsx_closing_element ["</" ">"] @tag)
(jsx_self_closing_element ["<" "/>"] @tag)
