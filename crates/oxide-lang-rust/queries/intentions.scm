; Unwrap/Remove for Rust (D-512). rust-analyzer's assists are Rust's
; ⌥Enter intentions (D-504), so there are no others here.

(if_expression consequence: (block) @unwrap.body) @unwrap
((if_expression alternative: (else_clause (block) @unwrap.body)) @unwrap
  (#set! title "else"))
(while_expression body: (block) @unwrap.body) @unwrap
(for_expression body: (block) @unwrap.body) @unwrap
(loop_expression body: (block) @unwrap.body) @unwrap
(unsafe_block (block) @unwrap.body) @unwrap
