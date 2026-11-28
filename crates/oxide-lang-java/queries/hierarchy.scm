; Java's type hierarchy, for the gutter's implements / implemented markers
; (D-500). Captures: oxide_workbench::hierarchy_query. OxIDE's Java server
; answers both ends exactly (super methods, IntelliJ's implementation
; search), so methods without `@Override` are candidates its declaration
; settles.

; Interfaces, with the interfaces they extend.
(interface_declaration name: (identifier) @name) @interface
(interface_declaration
  (extends_interfaces (type_list [(type_identifier) (scoped_type_identifier) (generic_type)] @super))) @interface

; Classes, records and enums, with their superclass and interfaces.
(class_declaration name: (identifier) @name) @type
(class_declaration
  superclass: (superclass [(type_identifier) (scoped_type_identifier) (generic_type)] @super)) @type
(class_declaration
  interfaces: (super_interfaces (type_list [(type_identifier) (scoped_type_identifier) (generic_type)] @super))) @type
(record_declaration name: (identifier) @name) @type
(record_declaration
  interfaces: (super_interfaces (type_list [(type_identifier) (scoped_type_identifier) (generic_type)] @super))) @type
(enum_declaration name: (identifier) @name) @type
(enum_declaration
  interfaces: (super_interfaces (type_list [(type_identifier) (scoped_type_identifier) (generic_type)] @super))) @type

; `@Override` (or `@java.lang.Override`) certainly overrides.
((method_declaration
  (modifiers (marker_annotation name: (identifier) @_a))
  name: (identifier) @name) @member.overriding
  (#eq? @_a "Override"))
((method_declaration
  (modifiers (marker_annotation name: (scoped_identifier name: (identifier) @_a)))
  name: (identifier) @name) @member.overriding
  (#eq? @_a "Override"))

; An interface's methods: a body (`default`) is overridden, not implemented.
(interface_body (method_declaration name: (identifier) @name body: (block)) @member.provided)
(interface_body (method_declaration name: (identifier) @name) @member)

; A class's: abstract ones are implemented below, others may be
; overridden, and may themselves override (candidates).
(class_body (method_declaration (modifiers "abstract") name: (identifier) @name) @member.abstract)
(class_body (method_declaration name: (identifier) @name) @member.overridable)
(enum_body_declarations (method_declaration name: (identifier) @name) @member.overridable)
