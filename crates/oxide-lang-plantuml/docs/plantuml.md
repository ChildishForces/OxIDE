---
id: lang-plantuml
title: PlantUML
group: Languages
order: 60
summary: PlantUML diagrams drawn in Markdown previews and in a preview beside .puml files, by PlantUML itself, downloaded once you agree and run with Java.
---
PlantUML describes diagrams as text: sequence, class, activity, state, component and use case diagrams, among others.

## Diagrams in documents

A Markdown code block fenced `plantuml` (or `puml`) shows as its picture in the preview. The block may start with `@startuml` and end with `@enduml`, or leave them out. A `.puml` (also `.plantuml`, `.iuml` or `.pu`) file opens with the picture beside its text, drawn again as you type. Diagrams follow the theme: in a dark theme, PlantUML draws its dark version.

## PlantUML and Java

OxIDE draws diagrams with PlantUML itself, its MIT edition. The first time a diagram needs it, OxIDE asks before downloading it (18 MB, from github.com) and keeps it in its own folder for next time. Choose **Not Now** and the diagrams show their text until OxIDE starts again, when it asks again.

PlantUML runs on Java, so a Java runtime must be on your computer: the one `JAVA_HOME` names, the one macOS reports as installed, one on your `PATH`, or one OxIDE downloaded for Java's language server. Without one, the preview says so.

Each diagram is drawn in the background, which takes a moment the first time (Java starting). Meanwhile the preview says it's being drawn. Drawn diagrams are kept, so showing the same one again is instant. A diagram with a mistake in it shows PlantUML's own picture of the mistake.

Everything happens on your computer: diagrams aren't sent to a PlantUML server.

## Editing

`'` starts a line comment and `/' … '/` is a block comment, for {{action:editor.commentWithLineComment}} and {{action:editor.commentWithBlockComment}}. New ▸ PlantUML File makes a `.puml` file.
