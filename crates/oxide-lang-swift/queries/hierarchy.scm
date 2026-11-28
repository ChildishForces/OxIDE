; Swift's type hierarchy, for the gutter's implements / implemented
; markers (D-496). Captures: oxide_workbench::hierarchy_query. Protocol
; conformance is implicit, so a type's members that don't say `override`
; are candidates, found by name in what it conforms to.

; Protocols, and what they refine.
(protocol_declaration name: (type_identifier) @name) @interface
(protocol_declaration
  (inheritance_specifier inherits_from: (user_type) @super)) @interface

; An extension adds conformances and members to a type it doesn't declare.
(class_declaration declaration_kind: "extension") @implementation
(class_declaration
  declaration_kind: "extension"
  (inheritance_specifier inherits_from: (user_type) @super)) @implementation

; Classes, structs, enums and actors, with their superclass and protocols.
(class_declaration name: (type_identifier) @name) @type
(class_declaration
  (inheritance_specifier inherits_from: (user_type) @super)) @type

; A protocol's requirements.
(protocol_body (protocol_function_declaration name: (simple_identifier) @name) @member)
(protocol_body
  (protocol_property_declaration name: (pattern bound_identifier: (simple_identifier) @name)) @member
  (#set! what "property"))

; `override` certainly overrides.
(function_declaration
  (modifiers (member_modifier "override")) name: (simple_identifier) @name) @member.overriding
((property_declaration
  (modifiers (member_modifier "override")) name: (pattern bound_identifier: (simple_identifier) @name)) @member.overriding
  (#set! what "property"))

; A class's methods may be overridden in subclasses.
(class_declaration
  declaration_kind: "class"
  body: (class_body (function_declaration name: (simple_identifier) @name) @member.overridable))

; Any other member may implement a protocol's requirement.
(function_declaration name: (simple_identifier) @name) @member
((property_declaration name: (pattern bound_identifier: (simple_identifier) @name)) @member
  (#set! what "property"))
