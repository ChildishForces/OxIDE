; The shapes OxIDE's own ⌥Enter intentions work on, for JavaScript,
; TypeScript and TSX (D-505). Captures: oxide_workbench::intentions_query.

(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then) @if
(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then
  alternative: (else_clause (statement_block) @if.else)) @if
(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then
  alternative: (else_clause (if_statement) @if.elseif)) @if

(ternary_expression
  condition: (_) @ternary.condition
  consequence: (_) @ternary.then
  alternative: (_) @ternary.else) @ternary

(binary_expression
  left: (_) @binary.left
  operator: _ @binary.operator
  right: (_) @binary.right) @binary

(unary_expression operator: "!" argument: (_) @not.operand) @not
(parenthesized_expression (_) @paren.inner) @paren
(true) @true
(false) @false

[
  (call_expression)
  (new_expression)
  (assignment_expression)
  (augmented_assignment_expression)
  (update_expression)
  (await_expression)
  (yield_expression)
] @effect

(return_statement (_) @return.value) @return
(expression_statement
  (assignment_expression left: (_) @assign.target right: (_) @assign.value)) @assign

; Unwrap/Remove (⇧⌘⌦, D-507): a statement replaced by its block's contents.
(if_statement consequence: (statement_block) @unwrap.body) @unwrap
((if_statement alternative: (else_clause (statement_block) @unwrap.body)) @unwrap
  (#set! title "else"))
(while_statement body: (statement_block) @unwrap.body) @unwrap
(do_statement body: (statement_block) @unwrap.body) @unwrap
(for_statement body: (statement_block) @unwrap.body) @unwrap
(for_in_statement body: (statement_block) @unwrap.body) @unwrap
(try_statement body: (statement_block) @unwrap.body) @unwrap
