---
id: profile-python
title: Python projects
group: Languages
order: 95
summary: How OxIDE works with Python projects: the interpreter and virtual environments, the Python Packages tool window, uv, Poetry and pip, pyright and Ruff, running, testing with pytest or unittest, and debugging with debugpy.
icon: main.py
---
OxIDE supports Python in two parts. The Python language is always on. It gives you highlighting, structure, the pyright language server (with Ruff beside it where it's installed), the gutter's ▶, the **Python** and **Python Tests** run configuration types, and debugging with debugpy. The Python profile turns on for a Python project. It adds the project's interpreter setting, the **Python Packages** tool window, and the **Sync Python Environment** and **Create Virtual Environment** commands. See [Languages and profiles](doc:languages-and-profiles) for how languages and profiles fit together.

## Editing Python

- **Highlighting** in PyCharm's colors: keywords, function and class declarations, decorators, parameters, `self`, built-ins, f-strings with their expressions, and docstrings.
- **Folding and structure:** classes and functions fold, stay pinned as sticky lines, and are listed in the Structure tool window, **File Structure** ({{action:ide.fileStructure}}) and the breadcrumbs.
- **Comments:** {{action:editor.commentWithLineComment}} comments a line with `#`.
- **Files it knows:** `.py` and `.pyi`, scripts whose first line runs `python` or `python3` (`#!/usr/bin/env python3`), and `requirements*.txt` files (their own icon and `#` comments).
- **New files:** the Project view's **New ▸ Python File**.
- **Surround With** ({{action:editor.surroundWith}}): `if`, `if / else`, `while`, `for`, `try / except`, `try / finally` and `with` around the selected lines.

### Code insight

With pyright: completion with types, Go to Declaration ({{action:editor.gotoDeclaration}}) and Find Usages ({{action:editor.findUsages}}), type checking and other problems as you type, hover and Quick Documentation, parameter info, inlay hints for inferred types, and Rename ({{action:refactoring.rename}}) across the project.

![Completion in Python from pyright: it knows `store.todos` is a list, and offers a list's methods](screenshot:python-completion)

### Context actions

{{action:editor.showIntentionActions}} offers pyright's and Ruff's fixes, and PyCharm's own intentions:

| Context action | What it does |
|---|---|
| **Add import** | Imports the name at the caret from the standard library or the project's own top-level definitions, after the last import or into an existing `from … import` line |
| **Convert to f-string** | From a `+` chain, `"…".format(…)` or `%` formatting |
| **Convert dict literal to dict constructor**, and back | `{"a": 1}` ↔ `dict(a=1)` |
| **Convert function to lambda**, and back | A `def` that only returns ↔ `f = lambda …: …` |
| **Convert to double-quoted / single-quoted / triple-quoted string** | Changes the string's quotes |
| **Convert 'import module' to 'from module import'**, and back | Rewrites every `module.name` in the file |
| **Insert documentation string stub** | A reStructuredText docstring with `:param:` for each parameter and `:return:` |
| **Remove redundant parentheses** | Around a condition, a returned or assigned value |
| **Convert static method to function** | Moves a `@staticmethod` out of its class, and updates its calls |
| **Create function / class from usage** | A stub for a called name nothing defines |

## When the Python profile is active

The profile turns on when the project's folder has a `pyproject.toml`, `setup.py`, `setup.cfg`, `requirements.txt`, `Pipfile`, `uv.lock` or `poetry.lock`. When you open a Python file on its own, OxIDE opens the nearest folder above it that has one of them.

## The interpreter

Everything that runs Python uses the project's interpreter: run configurations, tests, the debugger, and pyright (so the packages you installed resolve in the editor).

- **Automatic** (the default) uses the project's virtual environment: a `.venv`, `venv` or `env` folder in the project, as uv, `python -m venv` and Poetry's in-project setting make them. In a Poetry project without one, OxIDE asks Poetry where its environment for the project is. Without any environment, it's `python3` from your path.
- **To choose one,** set **Python interpreter** in Settings ▸ Languages & Frameworks ▸ Python to a Python executable's path.

A run configuration's own **Interpreter** field overrides both. When the project's interpreter changes, OxIDE restarts the language servers so pyright sees it.

## The Python Packages tool window

The **Python Packages** tool window is on the right. It shows:

- **The environment:** its folder, its Python version, what made it (uv, virtualenv or venv), and which tool manages the project (uv or Poetry);
- **Dependencies:** what the project declares, with the version installed, or *not installed*, and where it's declared: `project`, a dependency group (`dev`), an extra (`optional: docs`), or a requirements file. OxIDE reads `pyproject.toml` (its `[project]`, `[dependency-groups]` and Poetry's tables) and every `requirements*.txt` in the project's folder;
- **Installed:** every package in the environment, with its version.

Type in the filter to keep what matches. Double-click a dependency, or press Enter on it, to open the file that declares it.

The window is read from the project's files, without running Python. It's read again when `pyproject.toml`, a requirements file or a lock file changes, after a sync, and when you click **Refresh**. A package installed from the terminal shows after **Refresh**.

## Sync Python Environment and Create Virtual Environment

**Sync Python Environment** (the window's ▶, or {{action:ide.findAction}}) installs what the project declares, with the tool it uses:

| The project has | Sync runs |
|---|---|
| `uv.lock` or `[tool.uv]` | `uv sync` |
| `poetry.lock` or `[tool.poetry]` | `poetry install` |
| otherwise, a `requirements.txt` | `pip install -r requirements.txt` in the environment |
| otherwise, a `pyproject.toml` or `setup.py` | `pip install -e .` in the environment |

**Create Virtual Environment** makes `.venv` in the project: with `uv venv` in a uv project, otherwise with `python3 -m venv .venv`. Then sync to install the project's packages into it.

Each command's output is in the Build tool window's **Sync** tab, with a Stop button. OxIDE finds uv and Poetry on your path, and in `~/.local/bin` and `~/.cargo/bin` where their installers put them.

## Folders in a Python project

Virtual environments (`.venv`, `venv`) and the caches Python and its tools write (`__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `.tox`, `.nox`) are left out of the project view and of searches.

## The language servers

pyright gives completion, navigation, hover, problems and the rest. OxIDE runs `pyright-langserver` from your path, or fetches it with npx when it isn't installed. Ruff's server runs beside it where Ruff is installed (in the project's environment, `~/.local/bin`, `~/.cargo/bin` or your path): its lint problems join pyright's, its fixes join {{action:editor.showIntentionActions}}, and {{action:editor.reformatCode}} formats with Ruff, since pyright has no formatter.

## Running Python from the gutter

A ▶ appears in the gutter beside:

- `if __name__ == "__main__":`, to run the file;
- in a test file (`test*.py` or `*_test.py`), each `test` function, each test class (`Test…`, or a `unittest.TestCase`) and each of its `test` methods.

Click it, or press {{action:run.runContext}} with the caret on its line, to run it, or {{action:debug.debugContext}} to debug it. Each makes a temporary configuration you can keep.

## The Python run configuration type

Runs a **script** (its path) or a **module** (`python -m`), with **Parameters**, **Interpreter options** (such as `-X dev`), an **Interpreter** (empty: the project's) and a **Working directory**. From the ▶, the script runs in its own folder.

## Python tests and their results

The **Python Tests** type runs pytest or unittest:

- **Test runner:** Automatic uses pytest where the project does (a `pytest.ini` or `conftest.py`, pytest in `pyproject.toml`, `setup.cfg`, `tox.ini` or a requirements file, or pytest installed in the environment), otherwise unittest, which comes with Python.
- **Tests:** a file or folder; **Test:** `Class::test`, a class or a function in it. Empty: every test.
- **Arguments** are passed to pytest.

Results show in the test runner as tests run: passed, failed (with the failure and the test's output), skipped. Tests are named `file::Class::test`, as pytest names them, for both runners. Rerun Failed Tests and running a test from the tree work as with other languages. A project with tests suggests a "pytest in …" or "unittest in …" configuration.

## Debugging with debugpy

Debugging uses debugpy, Microsoft's Python debugger, with the project's interpreter: the debugger stops at breakpoints, steps, and shows threads, frames and variables, with values inline in the editor. Only your code is stepped into. View Breakpoints offers stopping on uncaught exceptions (on) and on raised exceptions (off).

Debugging uses the project environment's debugpy when it has one. If it doesn't, OxIDE asks once to download debugpy from PyPI (about 5 MB), checks it, keeps it in its own folder, and uses it for every project without its own. Nothing is installed into your environment.
