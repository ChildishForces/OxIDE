; TypeScript's (and TSX's) class and interface hierarchy, for the gutter's
; implements / implemented markers (D-492). Captures:
; oxide_workbench::hierarchy_query. Up: the supertypes' definitions, then a
; member by name (tsserver has no "go to base"); down: implementations.

; Classes, with what they extend (`B`, `ns.B`, `B<T>`; not a mixin's call)
; and implement.
(class_declaration
  name: (type_identifier) @name
  (class_heritage
    (extends_clause value: [(identifier) (member_expression)] @super)?
    (implements_clause [(type_identifier) (nested_type_identifier) (generic_type)] @super)?)?) @type
(abstract_class_declaration
  name: (type_identifier) @name
  (class_heritage
    (extends_clause value: [(identifier) (member_expression)] @super)?
    (implements_clause [(type_identifier) (nested_type_identifier) (generic_type)] @super)?)?) @type

; Interfaces, with the interfaces they extend.
(interface_declaration
  name: (type_identifier) @name
  (extends_type_clause [(type_identifier) (nested_type_identifier) (generic_type)] @super)?) @interface

; An interface's members.
(interface_body (method_signature name: (property_identifier) @name) @member)
(interface_body (property_signature name: (property_identifier) @name) @member
  (#set! what "property"))

; A class's members: `override` certainly overrides; abstract ones are
; implemented; the others may be overridden, and may themselves implement
; or override their class's supertypes' (candidates, found by name).
(class_body (method_definition (override_modifier) name: (property_identifier) @name) @member.overriding)
(class_body (abstract_method_signature name: (property_identifier) @name) @member.abstract)
(class_body
  (method_definition name: (property_identifier) @name) @member.overridable
  (#not-eq? @name "constructor"))
