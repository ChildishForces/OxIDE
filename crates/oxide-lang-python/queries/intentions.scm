; The shapes OxIDE's own ⌥Enter intentions work on, for Python (D-510).
; Captures: oxide_workbench::intentions_query.

(if_statement condition: (_) @if.condition consequence: (block) @if.then) @if
(if_statement
  condition: (_) @if.condition
  consequence: (block) @if.then
  alternative: (else_clause body: (block) @if.else)) @if
(if_statement
  condition: (_) @if.condition
  consequence: (block) @if.then
  alternative: (elif_clause) @if.elseif) @if

; `a if c else b`
(conditional_expression
  . (_) @ternary.then . (_) @ternary.condition . (_) @ternary.else .) @ternary

(boolean_operator left: (_) @binary.left operator: _ @binary.operator right: (_) @binary.right) @binary
; A comparison of two operands (not a chain like `a < b < c`).
(comparison_operator . (_) @binary.left operators: _ @binary.operator . (_) @binary.right .) @binary

(not_operator argument: (_) @not.operand) @not
(parenthesized_expression (_) @paren.inner) @paren
(true) @true
(false) @false

[
  (call)
  (assignment)
  (augmented_assignment)
  (await)
  (named_expression)
  (yield)
] @effect

(return_statement (_) @return.value) @return
(expression_statement
  (assignment left: (_) @assign.target right: (_) @assign.value)) @assign

; Unwrap/Remove (D-507).
(if_statement consequence: (block) @unwrap.body) @unwrap
((if_statement alternative: (else_clause body: (block) @unwrap.body)) @unwrap
  (#set! title "else"))
(while_statement body: (block) @unwrap.body) @unwrap
(for_statement body: (block) @unwrap.body) @unwrap
(try_statement body: (block) @unwrap.body) @unwrap
(with_statement body: (block) @unwrap.body) @unwrap
