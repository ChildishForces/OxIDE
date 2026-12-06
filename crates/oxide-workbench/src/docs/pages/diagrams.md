---
id: diagrams
title: Diagrams
group: Navigation
order: 33
summary: Show Diagram draws the project's structure (what its packages depend on, a package's modules) as a picture, with each part linked to its file, laid out as Settings ▸ Tools ▸ Diagrams says.
---
{{action:ide.showDiagram}} (**Tools ▸ Show Diagram…**) draws a picture of the project's structure. What it can draw comes from the project's language tooling: its packages and what they depend on, say, or the modules of the package you're in. When there's more than one, a list asks which. Each diagram opens in a tab of its own as a preview: the picture, then **Go to**, a list of what's in it, each linked to its file (click one to open it).

![Show Diagram's picture of a package's modules: each module a box, with arrows to the modules it uses](screenshot:diagram)

In the picture:

- the part you're in (the package or module of the active file) has a thick border;
- what comes from outside the project (a library) has a dashed border;
- arrows go from what uses something to what it uses; a dotted arrow is a tie only for tests or building, and a plain line joins a part to what it contains.

Show Diagram draws it again each time, from what the project is now. The diagram's page is kept with the project's other data (not in the project), so the tab can stay open, and it comes back with the project.

## Settings

In **Settings ▸ Tools ▸ Diagrams**:

| Setting | Default | What it does |
|---|---|---|
| **Layout direction** | Top to bottom | Which way the layers go: top to bottom, left to right, bottom to top or right to left. |
| **Edges** | Rounded | Edges drawn as curves, straight lines, or at right angles (Orthogonal). |
| **Space between nodes** | Normal | How far apart the nodes in a layer are: Compact, Normal, Roomy or Spacious. |
| **Space between layers** | Normal | How far apart the layers are. |
| **Show edge labels** | on | What a tie is (`dev`, `optional`) written on its edge. |
| **Show libraries** | on | What the project's packages depend on from elsewhere, besides its own. |
| **Show dependencies for tests and building** | off | Ties used only by tests or to build, with what only they bring (test modules too). |

A change applies the next time you show a diagram.
