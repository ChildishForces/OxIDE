; The shapes OxIDE's own ⌥Enter intentions work on, for Go (D-511).
; Captures: oxide_workbench::intentions_query. Blocks' statement lists are
; the branches. An if with an initializer (`if x := f(); x > 0`) isn't
; matched: merging it would lose the initializer.

(if_statement !initializer
  condition: (_) @if.condition
  consequence: (block (statement_list) @if.then)) @if
(if_statement !initializer
  condition: (_) @if.condition
  consequence: (block (statement_list) @if.then)
  alternative: (block (statement_list) @if.else)) @if
(if_statement !initializer
  condition: (_) @if.condition
  consequence: (block (statement_list) @if.then)
  alternative: (if_statement) @if.elseif) @if

(binary_expression left: (_) @binary.left operator: _ @binary.operator right: (_) @binary.right) @binary
(unary_expression operator: "!" operand: (_) @not.operand) @not
(parenthesized_expression (_) @paren.inner) @paren
(true) @true
(false) @false

[
  (call_expression)
  (unary_expression operator: "<-")
] @effect

; Unwrap/Remove (D-507).
(if_statement consequence: (block) @unwrap.body) @unwrap
((if_statement alternative: (block) @unwrap.body) @unwrap
  (#set! title "else"))
(for_statement body: (block) @unwrap.body) @unwrap
