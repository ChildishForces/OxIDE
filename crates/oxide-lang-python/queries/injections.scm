; Python's injections for OxIDE (D-531): the pattern given to `re`'s
; functions, as a regular expression.
((call
  function: (attribute
    object: (identifier) @_re
    attribute: (identifier) @_fn)
  arguments: (argument_list
    .
    (string
      (string_content) @injection.content)))
  (#eq? @_re "re")
  (#match? @_fn "^(compile|match|fullmatch|search|findall|finditer|sub|subn|split)$")
  (#set! injection.language "regex"))
