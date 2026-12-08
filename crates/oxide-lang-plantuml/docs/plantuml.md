---
id: lang-plantuml
title: PlantUML
group: Languages
order: 60
summary: PlantUML diagrams drawn in Markdown previews and in a preview beside .puml files, by PlantUML itself, downloaded once you agree and run with Java.
---
PlantUML describes diagrams as text: sequence, class, activity, state, component, use case, object, deployment and timing diagrams, mind maps and Gantt charts, among others. OxIDE draws them with PlantUML itself, on your computer, beside the text that describes them and in Markdown documents.

```text
@startuml
actor User
User -> "todo-service": POST /todos
"todo-service" -> Store: create(todo)
Store --> "todo-service": Todo
"todo-service" --> User: 201 Created
@enduml
```

## PlantUML files

A `.puml` file (also `.plantuml`, `.iuml` or `.pu`) opens with its picture beside its text, drawn again as you type. Buttons at the right of the tab's header show the **Editor**, the **Preview** or both (**Editor and Preview**, the default); see [File previews](doc:file-previews) for the preview's other controls.

![A PlantUML sequence diagram's text beside its picture, drawn by PlantUML](screenshot:plantuml-preview)

The file may start with `@startuml` and end with `@enduml`, or leave them out. The text isn't highlighted: OxIDE has no grammar for PlantUML's language.

### Editing

`'` starts a line comment and `/' … '/` is a block comment, for {{action:editor.commentWithLineComment}} and {{action:editor.commentWithBlockComment}}. The Project view's **New ▸ PlantUML File** makes a `.puml` file.

## Diagrams in documents

A Markdown code block fenced `plantuml` (or `puml`) shows as its picture in the document's preview, where the block's text would be, and in what **Markdown to HTML…** and **Markdown to PDF…** export (see [Markdown](doc:markdown)). As in a file, the block may start with `@startuml` and end with `@enduml`, or leave them out.

## How diagrams are drawn

Diagrams follow the theme: in a dark theme, PlantUML draws its dark version, and switching themes draws them again.

Each diagram is drawn in the background, which takes a moment the first time (Java starting). Meanwhile the preview says it's being drawn. Drawn diagrams are kept, so showing the same one again is instant. A diagram with a mistake in it shows PlantUML's own picture of the mistake, with the line it's on.

Everything happens on your computer: diagrams aren't sent to a PlantUML server.

### PlantUML and Java

OxIDE draws diagrams with PlantUML itself, its MIT edition. The first time a diagram needs it, OxIDE asks before downloading it (18 MB, from github.com) and keeps it in its own folder for next time. Choose **Not Now** and the diagrams show their text until OxIDE starts again, when it asks again.

PlantUML runs on Java, so a Java runtime must be on your computer: the one `JAVA_HOME` names, the one macOS reports as installed, one on your `PATH`, or one OxIDE downloaded for Java's language server. Without one, the preview says so.
