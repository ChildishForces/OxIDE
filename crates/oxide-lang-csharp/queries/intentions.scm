; The shapes OxIDE's own ⌥Enter intentions work on, for C# (D-511).
; Captures: oxide_workbench::intentions_query.

(if_statement condition: (_) @if.condition consequence: (_) @if.then) @if
(if_statement
  condition: (_) @if.condition
  consequence: (_) @if.then
  alternative: (block) @if.else) @if
(if_statement
  condition: (_) @if.condition
  consequence: (_) @if.then
  alternative: (if_statement) @if.elseif) @if

(conditional_expression
  condition: (_) @ternary.condition
  consequence: (_) @ternary.then
  alternative: (_) @ternary.else) @ternary

(binary_expression left: (_) @binary.left operator: _ @binary.operator right: (_) @binary.right) @binary
(prefix_unary_expression "!" (_) @not.operand) @not
(parenthesized_expression (_) @paren.inner) @paren
((boolean_literal) @true (#eq? @true "true"))
((boolean_literal) @false (#eq? @false "false"))

[
  (invocation_expression)
  (object_creation_expression)
  (assignment_expression)
  (postfix_unary_expression)
  (await_expression)
] @effect
(prefix_unary_expression ["++" "--"]) @effect

(return_statement (_) @return.value) @return
(expression_statement
  (assignment_expression left: (_) @assign.target operator: "=" right: (_) @assign.value)) @assign

; Unwrap/Remove (D-507).
(if_statement consequence: (block) @unwrap.body) @unwrap
((if_statement alternative: (block) @unwrap.body) @unwrap
  (#set! title "else"))
(while_statement body: (block) @unwrap.body) @unwrap
(do_statement body: (block) @unwrap.body) @unwrap
(for_statement body: (block) @unwrap.body) @unwrap
(foreach_statement body: (block) @unwrap.body) @unwrap
(try_statement body: (block) @unwrap.body) @unwrap
(using_statement body: (block) @unwrap.body) @unwrap
(lock_statement (block) @unwrap.body) @unwrap
