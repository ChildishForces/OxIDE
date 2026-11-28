; The shapes OxIDE's own ⌥Enter intentions work on, for Kotlin (D-512).
; Captures: oxide_workbench::intentions_query. kotlin-lsp offers most of
; these itself (IntelliJ's Kotlin intentions, D-504); dedupe keeps its.

(if_expression condition: (_) @if.condition . (block) @if.then) @if
(if_expression condition: (_) @if.condition . (block) @if.then . (block) @if.else) @if
(if_expression condition: (_) @if.condition . (block) @if.then . (if_expression) @if.elseif) @if

(binary_expression left: (_) @binary.left operator: _ @binary.operator right: (_) @binary.right) @binary
(unary_expression "!" argument: (_) @not.operand) @not
(parenthesized_expression (_) @paren.inner) @paren
; tree-sitter-kotlin-ng reads `true` and `false` as identifiers.
((identifier) @true (#eq? @true "true"))
((identifier) @false (#eq? @false "false"))

[
  (call_expression)
  (assignment)
] @effect

; Unwrap/Remove (D-507).
(if_expression condition: (_) . (block) @unwrap.body) @unwrap
((if_expression condition: (_) . (block) . (block) @unwrap.body) @unwrap
  (#set! title "else"))
(while_statement (block) @unwrap.body) @unwrap
(do_while_statement (block) @unwrap.body) @unwrap
(for_statement (block) @unwrap.body) @unwrap
(try_expression . (block) @unwrap.body) @unwrap
