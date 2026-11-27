; LuaJIT's FFI declarations as C: `ffi.cdef [[ … ]]`, after
; tree-sitter-lua's `queries/injections.scm` (MIT).
((function_call
  name: [
    (identifier) @_cdef
    (_
      _
      (identifier) @_cdef)
  ]
  arguments: (arguments
    (string
      content: _ @injection.content)))
  (#eq? @_cdef "cdef")
  (#set! injection.language "c"))
