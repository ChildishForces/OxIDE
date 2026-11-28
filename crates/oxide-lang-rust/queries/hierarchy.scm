; Rust's trait hierarchy, for the gutter's implements / implemented
; markers (D-482, D-491). Captures: oxide_workbench::hierarchy_query.

; Traits, with their supertraits (`trait Shape: Debug + Clone`).
(trait_item
  name: (type_identifier) @name
  bounds: (trait_bounds
    [(type_identifier) (scoped_type_identifier) (generic_type)] @super)?) @interface

; A trait's items: required, or with a default.
(trait_item body: (declaration_list
  (function_signature_item name: (identifier) @name) @member))
(trait_item body: (declaration_list
  (function_item name: (identifier) @name) @member.provided))
(trait_item body: (declaration_list
  (associated_type name: (type_identifier) @name) @member
  (#set! what "type")))
(trait_item body: (declaration_list
  (const_item name: (identifier) @name value: (_)) @member.provided
  (#set! what "constant")))
(trait_item body: (declaration_list
  (const_item name: (identifier) @name !value) @member
  (#set! what "constant")))

; Types: implementations of traits for them, and their own `impl`s.
(struct_item name: (type_identifier) @name) @type
(enum_item name: (type_identifier) @name) @type
(union_item name: (type_identifier) @name) @type

; `impl Trait for Type`: each item implements (or overrides) the trait's.
(impl_item trait: (_) @super body: (declaration_list)) @implementation
(impl_item trait: (_) body: (declaration_list
  (function_item name: (identifier) @name) @member.overriding))
(impl_item trait: (_) body: (declaration_list
  (type_item name: (type_identifier) @name) @member.overriding
  (#set! what "type")))
(impl_item trait: (_) body: (declaration_list
  (const_item name: (identifier) @name) @member.overriding
  (#set! what "constant")))
