; Go's interfaces and what implements them, for the gutter's implements /
; implemented markers (D-497). Captures: oxide_workbench::hierarchy_query.
; Interfaces are implicit and methods sit outside their types, so concrete
; types and methods are candidates, found by gopls's implementation, which
; answers both ways (a type or method → the interfaces it satisfies).

; Interfaces, with the interfaces they embed.
(type_spec name: (type_identifier) @name type: (interface_type)) @interface
(type_spec
  type: (interface_type (type_elem [(type_identifier) (qualified_type)] @super))) @interface

; An interface's methods.
(interface_type (method_elem name: (field_identifier) @name) @member)

; Other named types may implement interfaces.
((type_spec
  name: (type_identifier) @name
  type: [(struct_type) (type_identifier) (qualified_type) (generic_type) (pointer_type)
         (slice_type) (array_type) (map_type) (function_type) (channel_type)]) @member.candidate
  (#set! what "type"))

; Methods may implement an interface's.
(method_declaration name: (field_identifier) @name) @member.candidate
