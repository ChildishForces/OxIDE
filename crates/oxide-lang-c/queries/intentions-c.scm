; The shapes OxIDE's own ⌥Enter intentions work on, for C (C++: intentions.scm) (D-511).
; Captures: oxide_workbench::intentions_query.

(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then) @if
(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then
  alternative: (else_clause (compound_statement) @if.else)) @if
(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then
  alternative: (else_clause (if_statement) @if.elseif)) @if

(conditional_expression
  condition: (_) @ternary.condition
  consequence: (_) @ternary.then
  alternative: (_) @ternary.else) @ternary

(binary_expression left: (_) @binary.left operator: _ @binary.operator right: (_) @binary.right) @binary
(unary_expression operator: "!" argument: (_) @not.operand) @not
(parenthesized_expression (_) @paren.inner) @paren
(true) @true
(false) @false

[
  (call_expression)
  (assignment_expression)
  (update_expression)
] @effect

(return_statement (_) @return.value) @return
(expression_statement
  (assignment_expression left: (_) @assign.target operator: "=" right: (_) @assign.value)) @assign

; Unwrap/Remove (D-507).
(if_statement consequence: (compound_statement) @unwrap.body) @unwrap
((if_statement alternative: (else_clause (compound_statement) @unwrap.body)) @unwrap
  (#set! title "else"))
(while_statement body: (compound_statement) @unwrap.body) @unwrap
(do_statement body: (compound_statement) @unwrap.body) @unwrap
(for_statement body: (compound_statement) @unwrap.body) @unwrap
