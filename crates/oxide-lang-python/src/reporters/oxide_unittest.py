# OxIDE (D-521). Runs unittest's tests with one `##oxide-test {json}` line
# per event, tests named `file::Class::test` with the file relative to the
# working directory, as OxIDE's pytest plugin names them.
#
#   python oxide_unittest.py                       every test (discovery)
#   python oxide_unittest.py tests/                every test in a folder
#   python oxide_unittest.py tests/test_a.py::A::t  by file and path, as
#                                                  pytest names them
#   python oxide_unittest.py pkg.mod.Class.test     by unittest's own name
import json
import os
import sys
import time
import unittest

_out = sys.stdout


# Quiet when debugging (OxIDE sets it to 0): the events go nowhere.
_quiet = os.environ.get("OXIDE_TEST_EVENTS") == "0"


def _emit(event):
    if _quiet:
        return
    _out.write("\n##oxide-test " + json.dumps(event) + "\n")
    _out.flush()


def _name(test):
    cls = type(test)
    # A module that failed to import, as unittest reports it.
    if cls.__module__.startswith("unittest."):
        return test.id()
    method = getattr(test, "_testMethodName", None) or test.id().rsplit(".", 1)[-1]
    module = sys.modules.get(cls.__module__)
    file = getattr(module, "__file__", None)
    if file:
        file = os.path.relpath(file, os.getcwd()).replace(os.sep, "/")
    else:
        file = cls.__module__
    return "::".join([file, cls.__qualname__.replace(".", "::"), method])


class _Result(unittest.TextTestResult):
    def startTest(self, test):
        super().startTest(test)
        self._started = time.monotonic()
        _emit({"event": "started", "name": _name(test)})

    def _done(self, test, state, message=""):
        secs = time.monotonic() - getattr(self, "_started", time.monotonic())
        _emit({"event": state, "name": _name(test), "duration": secs, "message": message})

    def addSuccess(self, test):
        super().addSuccess(test)
        self._done(test, "passed")

    def addFailure(self, test, err):
        super().addFailure(test, err)
        self._done(test, "failed", self._exc_info_to_string(err, test))

    def addError(self, test, err):
        super().addError(test, err)
        self._done(test, "failed", self._exc_info_to_string(err, test))

    def addSkip(self, test, reason):
        super().addSkip(test, reason)
        self._done(test, "skipped", reason)

    def addExpectedFailure(self, test, err):
        super().addExpectedFailure(test, err)
        self._done(test, "passed")

    def addUnexpectedSuccess(self, test):
        super().addUnexpectedSuccess(test)
        self._done(test, "failed", "Unexpected success")


def _dotted(name):
    file, _, rest = name.partition("::")
    if not file.endswith(".py"):
        return name
    module = os.path.relpath(file[:-3], os.getcwd()).replace(os.sep, ".").replace("/", ".")
    return ".".join([module] + [p for p in rest.split("::") if p])


def main():
    top = os.getcwd()
    sys.path.insert(0, top)
    loader = unittest.TestLoader()
    # Every test: from the folder, and from a `tests` folder that isn't a
    # package (as `-s tests`; unittest finds only packages' tests).
    plain = [
        d for d in ("tests", "test")
        if os.path.isdir(d) and not os.path.isfile(os.path.join(d, "__init__.py"))
    ]
    names = sys.argv[1:] or [top] + plain
    suite = unittest.TestSuite()
    for name in names:
        if os.path.isdir(name):
            # A folder that isn't a package is its own top level.
            package = os.path.isfile(os.path.join(name, "__init__.py"))
            start = top if package or os.path.samefile(name, top) else os.path.abspath(name)
            if start not in sys.path:
                sys.path.insert(0, start)
            suite.addTests(loader.discover(name, top_level_dir=start))
        else:
            suite.addTests(loader.loadTestsFromName(_dotted(name)))
    _emit({"event": "suite", "count": suite.countTestCases()})
    runner = unittest.TextTestRunner(resultclass=_Result, verbosity=1)
    result = runner.run(suite)
    sys.exit(0 if result.wasSuccessful() else 1)


if __name__ == "__main__":
    main()
