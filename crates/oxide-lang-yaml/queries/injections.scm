; Shell in CI files (S24, OxIDE's own): GitHub Actions' `run:`, GitLab
; CI's `script:`, `before_script:` and `after_script:` (a line, a block
; scalar, or a list of either), each its own bash document.

(block_mapping_pair
  key: (flow_node) @_key
  value: (flow_node) @injection.content
  (#match? @_key "^(run|script|before_script|after_script)$")
  (#set! injection.language "bash"))

(block_mapping_pair
  key: (flow_node) @_key
  value: (block_node (block_scalar) @injection.content)
  (#match? @_key "^(run|script|before_script|after_script)$")
  (#set! injection.language "bash"))

(block_mapping_pair
  key: (flow_node) @_key
  value: (block_node
    (block_sequence
      (block_sequence_item (flow_node) @injection.content)))
  (#match? @_key "^(script|before_script|after_script)$")
  (#set! injection.language "bash"))

(block_mapping_pair
  key: (flow_node) @_key
  value: (block_node
    (block_sequence
      (block_sequence_item (block_node (block_scalar) @injection.content))))
  (#match? @_key "^(script|before_script|after_script)$")
  (#set! injection.language "bash"))
