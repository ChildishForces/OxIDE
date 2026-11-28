; reStructuredText injections for OxIDE (D-530): a `code-block` (or
; `code`, `sourcecode`) directive's content in the language it names.
((directive
  name: (type) @_type
  body: (body
    (arguments) @injection.language
    (content) @injection.content))
  (#match? @_type "^(code-block|code|sourcecode)$")
  ; Its text is the grammar's anonymous `text` tokens: the whole node.
  (#set! injection.include-children))
