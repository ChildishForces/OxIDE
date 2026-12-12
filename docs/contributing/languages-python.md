# Python

`oxide-lang-python` serves Python, and its tooling (`src/tooling/python/`) manages environments and packages with uv, Poetry or pip. The language model is in [languages.md](languages.md) and [ADR 0021](../adr/0021-languages-own-their-tooling.md); language servers in general are in [`../core.md`](../core.md); Python debugging is in the run-debug-test guide (D-522, D-525).

## The grammar

- tree-sitter-python, in PyCharm's colors: decorators as annotations, `self`/`cls` as keywords, docstrings as doc comments, called classes as types. Upstream's leading `(identifier) @variable` is moved last. Scripts are recognized by `#!` `python`, `python3`, `pypy` or `uv`; `requirements*.txt` by name (D-401).
- Regular expressions are injected into the first argument of `re.*` calls (D-531).

## Servers

- pyright (`pyright-langserver --stdio`, else fetched through the package manager with `--package=pyright`) (D-401, D-408).
- pyright gets `python.pythonPath` set to the project's interpreter (through `settings_for`); otherwise it asked the first `python` on `PATH` and missed the venv's packages (D-523).
- Ruff runs as a companion with problems (`ruff server`), found in the project's `.venv`/`venv`/`env` (at the root or above), then `~/.local/bin`, `~/.cargo/bin`, `PATH`; never fetched. Why: pyright plus Ruff is the usual setup outside VS Code (Pylance is Microsoft-only, mypy mostly runs in CI, ty is in beta), and pyright offers almost no fixes (D-519, maintainer).

## Editing

- Intentions (`queries/intentions.scm`; pyright offers none): an `elif` is an else-if; `a if c else b` is matched by position; `and`/`or`, two-operand comparisons (chains untouched); `not`, and opposites including `in`/`not in` and `is`/`is not`; `True`/`False`; calls, assignments, `await`, walrus and `yield` are effects (D-510).
- Surround: if, if/else, while, for, try/except, try/finally, with; Unwrap: if, else, while, for, try, with (D-516).
- PyCharm's own intentions: Convert to f-string (from `+` chains, `.format`, and `%` formatting including flags, width and precision; `%5s` becomes `{x:>5}`; not where an expression holds the quote or a backslash, or the counts don't match); dict literal ↔ constructor; function ↔ lambda; quote conversions; `import module` ↔ `from module import`; Insert documentation string stub (reST `:param:`/`:return:`); Remove redundant parentheses; Convert static method to function and Move to class 'C' as static method; Create function/class for an unbound call (D-516, D-518, D-533).
- Add import (`imports.rs`, PyCharm's "Import this name", through `IntentionContribution::find_at`): for the name at the caret unless it's defined or imported; candidates are the project's top-level `def`s, `class`es and assignments (root: the nearest `pyproject.toml`/`setup.py`/`setup.cfg`/`.git`; at most 3,000 files; venvs, `node_modules` and builds skipped; a `src/` layout's `src.` dropped) and about 80 common standard library names; placed after the last top-level import, else after the module docstring, or joined to an existing one-line `from M import` (D-510).
- Hierarchy: `Protocol` subclasses are `@interface`, other classes `@type`, bases are supertypes (`metaclass=` isn't); `@override` is certain, `@abstractmethod` abstract, other methods overridable and candidates; nested functions aren't members. Up by the bases' definitions, down by references (pyright has no implementation request); structural `Protocol`s aren't marked (D-499).

## Running and tests

- Runnables (`runnables.rs`): a module-level `if __name__ == "__main__":`; in test files (`test*.py`, `*_test.py`) module-level `test*` functions and test classes (`Test*` without `__init__`, or `…TestCase` subclasses, nested too) with `test*` methods (D-521).
- The interpreter is the configuration's, else the project's `.venv`/`venv`/`env` (at the folder or above), else `python3` (`python` on Windows) (D-521).
- The Python type runs a script or module (`-m`) with parameters, interpreter options and `PYTHONUNBUFFERED=1`; from the ▶, the file in its own folder (D-521).
- The Python Tests type runs pytest or unittest (Automatic: pytest when configured or installed, else unittest) in the project folder. OxIDE's reporters (`reporters/`, written once to temp, named by version) stream `##oxide-test {json}`: a pytest plugin (`-p oxide_pytest`, its folder prepended to `PYTHONPATH`, writing to the stdout it took before capture) and a unittest runner that accepts pytest-style names and also discovers non-package `tests`/`test` folders. Names are `file::Class::test` relative to the working folder, so the tree, the gutter (`test_id`) and reruns agree (D-521).

## The Python tooling

- Active for `pyproject.toml`, `setup.py`, `setup.cfg`, `requirements.txt`, `Pipfile`, `uv.lock` or `poetry.lock` (D-524).
- The interpreter setting (Settings ▸ Languages & Frameworks ▸ Python, a path; Automatic: the project's venv, else Poetry's environment through `poetry env info --path` on a worker) feeds run configurations, tests, debugging (`oxide_lang_python::run::set_project_interpreter`) and pyright; a change asks for Restart Language Servers (`take_actions`) (D-524).
- The Python Packages window is read from files on a worker, with no Python run (`env.rs`): the environment from `pyvenv.cfg`; dependencies by where they're declared (the project, PEP 735 groups, extras, Poetry tables, each `requirements*.txt`) with installed versions matched by PEP 503 names; every installed `.dist-info`. It's re-read on start, on changes to the project, lock or `pyvenv.cfg`, after a sync, and on Refresh (D-524).
- Sync Python Environment runs `uv sync`, `poetry install`, else pip (`-r requirements.txt`, else `-e .`); Create Virtual Environment runs `uv venv` or `python3 -m venv .venv`; both in the Build window's Sync tab with Stop. uv and Poetry are found on `PATH`, `~/.local/bin`, `~/.cargo/bin` (D-524).
- Excluded: `.venv`, `venv`, `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `.tox`, `.nox`. User docs page `profile-python`. Not done: Pipenv environments, Conda, adding packages from the window, a browse button for the interpreter (D-524).

## Superseded and historical decisions

None: every Python decision above is current.
