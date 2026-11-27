; C++, after tree-sitter-cpp's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-cpp), modified: OxIDE's first-match order. C's query
; (c.scm) follows it, as upstream's C++ query extends C's.

; Functions
(call_expression
  function: (qualified_identifier
    name: (identifier) @function))
(template_function
  name: (identifier) @function)
(template_method
  name: (field_identifier) @function.method)
(function_declarator
  declarator: (qualified_identifier
    name: (identifier) @function))
(function_declarator
  declarator: (field_identifier) @function)
(function_declarator
  declarator: (destructor_name) @function)

; Types
((namespace_identifier) @type
  (#match? @type "^[A-Z]"))
(namespace_identifier) @module
(auto) @keyword

; Constants
(this) @keyword
(null
  "nullptr" @keyword)

[
  "catch"
  "class"
  "co_await"
  "co_return"
  "co_yield"
  "constexpr"
  "constinit"
  "consteval"
  "delete"
  "explicit"
  "final"
  "friend"
  "mutable"
  "namespace"
  "noexcept"
  "new"
  "override"
  "private"
  "protected"
  "public"
  "template"
  "throw"
  "try"
  "typename"
  "using"
  "concept"
  "requires"
  "virtual"
  "operator"
] @keyword

(raw_string_literal) @string
