; Python's class hierarchy, for the gutter's implements / implemented
; markers (D-499). Captures: oxide_workbench::hierarchy_query. Every method
; may be overridden; a method of a class with bases may override one
; (`@override` says so), found by name in the bases.

; Protocols are interfaces; other classes, types. Bases are supertypes
; (`metaclass=` isn't).
((class_definition
  name: (identifier) @name
  superclasses: (argument_list (identifier) @_protocol)) @interface
  (#eq? @_protocol "Protocol"))
(class_definition name: (identifier) @name) @type
(class_definition
  superclasses: (argument_list [(identifier) (attribute) (subscript)] @super)) @type

; `@override` (typing's) certainly overrides.
((class_definition body: (block (decorated_definition
  (decorator (identifier) @_d)
  definition: (function_definition name: (identifier) @name) @member.overriding)))
  (#eq? @_d "override"))
((class_definition body: (block (decorated_definition
  (decorator (attribute attribute: (identifier) @_d))
  definition: (function_definition name: (identifier) @name) @member.overriding)))
  (#eq? @_d "override"))

; `@abstractmethod` is implemented below.
((class_definition body: (block (decorated_definition
  (decorator (identifier) @_d)
  definition: (function_definition name: (identifier) @name) @member.abstract)))
  (#eq? @_d "abstractmethod"))
((class_definition body: (block (decorated_definition
  (decorator (attribute attribute: (identifier) @_d))
  definition: (function_definition name: (identifier) @name) @member.abstract)))
  (#eq? @_d "abstractmethod"))

; Any other method may be overridden, and may override a base's.
(class_definition body: (block
  (function_definition name: (identifier) @name) @member.overridable))
(class_definition body: (block (decorated_definition
  definition: (function_definition name: (identifier) @name) @member.overridable)))
