#!/usr/bin/env python3
"""Make OxIDE's predefined keymaps (`keymaps/*.toml`) from IntelliJ
Community's (`intellij/*.xml`, Apache-2.0; see intellij/LICENSE.txt and
NOTICE.txt). D-902.

Each keymap is IntelliJ's resolved through its parents (a macOS keymap whose
parent is `$default` gets the default's shortcuts with Ctrl made Cmd, as
IntelliJ does). An OxIDE action named in `intellij-ids.tsv` gets the
keymap's shortcuts only where they differ from IntelliJ's macOS keymap
("Mac OS X 10.5+", the one OxIDE's defaults follow), so OxIDE's own choices
stay wherever a keymap agrees with IntelliJ's macOS one.

Run it again after changing the table or the XML files:

    python3 crates/oxide-keymaps/generate.py
"""

import os
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = os.path.join(HERE, "intellij")
OUT = os.path.join(HERE, "keymaps")
BASE = "Mac OS X 10.5+"

# (OxIDE id, name shown, IntelliJ keymap)
KEYMAPS = [
    ("intellij-classic", "IntelliJ IDEA Classic", "Mac OS X"),
    ("macos-system", "macOS System Shortcuts", "macOS System Shortcuts"),
    ("vscode", "VS Code (macOS)", "VSCode OSX"),
    ("sublime", "Sublime Text (macOS)", "Sublime Text (Mac OS X)"),
    ("eclipse", "Eclipse (macOS)", "Eclipse (Mac OS X)"),
    ("xcode", "Xcode", "Xcode"),
    ("visual-studio-mac", "Visual Studio for Mac", "Visual Studio for Mac"),
    ("visual-studio", "Visual Studio (macOS)", "Visual Studio OSX"),
    ("resharper", "ReSharper (macOS)", "ReSharper OSX"),
    ("qt-creator", "Qt Creator (macOS)", "QtCreator (Mac OS X)"),
]

KEYS = {
    "SLASH": "/", "OPEN_BRACKET": "[", "CLOSE_BRACKET": "]", "BACK_SPACE": "backspace",
    "LEFT": "left", "RIGHT": "right", "UP": "up", "DOWN": "down", "ENTER": "enter",
    "ESCAPE": "escape", "TAB": "tab", "DELETE": "delete", "HOME": "home", "END": "end",
    "PAGE_UP": "pageup", "PAGE_DOWN": "pagedown", "SPACE": "space", "MINUS": "minus",
    "EQUALS": "=", "COMMA": ",", "PERIOD": ".", "SEMICOLON": ";", "QUOTE": "'",
    "BACK_QUOTE": "`", "BACK_SLASH": "\\",
}


def load():
    files = {}
    for f in os.listdir(SOURCE):
        if f.endswith(".xml"):
            root = ET.parse(os.path.join(SOURCE, f)).getroot()
            files[root.get("name")] = root
    return files


def stroke(ks, to_cmd):
    """An IntelliJ keystroke ("meta shift Z") as OxIDE writes it
    ("shift+cmd+z"), or None if OxIDE has no such key (numpad, mouse)."""
    parts = ks.split()
    mods, key = set(parts[:-1]), parts[-1]
    mods = {"ctrl" if m == "control" else m for m in mods}
    if to_cmd and "ctrl" in mods:
        mods = (mods - {"ctrl"}) | {"meta"}
    up = key.upper()
    if up in KEYS:
        k = KEYS[up]
    elif len(key) == 1 and key.isalnum():
        k = key.lower()
    elif up.startswith("F") and up[1:].isdigit() and int(up[1:]) <= 12:
        k = up.lower()
    else:
        return None
    order = [("ctrl", "ctrl"), ("alt", "alt"), ("shift", "shift"), ("meta", "cmd")]
    return "".join(o + "+" for m, o in order if m in mods) + k


def own(root, to_cmd):
    """A keymap file's own actions: id -> shortcuts (OxIDE's notation)."""
    out = {}
    for a in root.findall("action"):
        shortcuts = []
        for k in a.findall("keyboard-shortcut"):
            first = stroke(k.get("first-keystroke"), to_cmd)
            second = k.get("second-keystroke")
            second = stroke(second, to_cmd) if second else None
            if first is None or (k.get("second-keystroke") and second is None):
                continue
            s = first + (", " + second if second else "")
            if s not in shortcuts:
                shortcuts.append(s)
        out[a.get("id")] = shortcuts
    return out


def resolve(files, name):
    root = files[name]
    parent = root.get("parent")
    mine = own(root, False)
    if parent is None:
        return mine
    if parent == "$default":
        # A macOS keymap over the default one: its Ctrl is Cmd.
        base = own(files["$default"], True)
    else:
        base = resolve(files, parent)
    out = dict(base)
    out.update(mine)
    return out


def toml_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    files = load()
    ids = []
    for line in open(os.path.join(HERE, "intellij-ids.tsv")):
        if line.startswith("#") or not line.strip():
            continue
        ox, ij = line.rstrip("\n").split("\t")
        ids.append((ox, ij))
    base = resolve(files, BASE)
    os.makedirs(OUT, exist_ok=True)
    for f in os.listdir(OUT):
        if f.endswith(".toml"):
            os.remove(os.path.join(OUT, f))
    for kid, title, source in KEYMAPS:
        km = resolve(files, source)
        lines = [
            f"# Made by generate.py from IntelliJ Community's \"{source}\" keymap",
            "# (Apache-2.0: intellij/LICENSE.txt, intellij/NOTICE.txt). Modified:",
            "# IntelliJ's actions renamed as OxIDE's, only where it differs from",
            "# IntelliJ's macOS keymap. Don't edit; run generate.py.",
            f"id = {toml_str(kid)}",
            f"name = {toml_str(title)}",
            "",
            "[keys]",
        ]
        n = 0
        for ox, ij in sorted(ids):
            mine, theirs = km.get(ij), base.get(ij)
            if mine is None or mine == theirs:
                continue
            keys = ", ".join(toml_str(k) for k in mine)
            lines.append(f"{toml_str(ox)} = [{keys}]")
            n += 1
        with open(os.path.join(OUT, kid + ".toml"), "w") as out:
            out.write("\n".join(lines) + "\n")
        print(f"{kid}: {n} actions")


if __name__ == "__main__":
    main()
