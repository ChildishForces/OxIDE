# OxIDE (D-521). OxIDE's pytest plugin (`-p oxide_pytest`): one
# `##oxide-test {json}` line per event, tests named `file::Class::test` with
# the file relative to the working directory.
import json
import os

# The real standard output, taken before pytest captures it.
_out = os.fdopen(os.dup(1), "w", buffering=1)
_root = None


# Quiet when debugging (OxIDE sets it to 0): the events go nowhere.
_quiet = os.environ.get("OXIDE_TEST_EVENTS") == "0"


def _emit(event):
    if _quiet:
        return
    _out.write("\n##oxide-test " + json.dumps(event) + "\n")
    _out.flush()


def _name(nodeid):
    file, _, rest = nodeid.partition("::")
    if _root is not None:
        file = os.path.relpath(os.path.join(_root, file), os.getcwd())
    file = file.replace(os.sep, "/")
    return file + ("::" + rest if rest else "")


def pytest_configure(config):
    global _root
    _root = str(getattr(config, "rootpath", None) or config.rootdir)


def pytest_collection_finish(session):
    _emit({"event": "suite", "count": len(session.items)})


def pytest_runtest_logstart(nodeid, location):
    _emit({"event": "started", "name": _name(nodeid)})


def pytest_runtest_logreport(report):
    # A test's result is its call's, or a setup's that failed or skipped it,
    # or a teardown's that failed.
    result = (
        report.when == "call"
        or (report.when == "setup" and not report.passed)
        or (report.when == "teardown" and report.failed)
    )
    if not result:
        return
    if report.skipped:
        state = "skipped"
    elif report.passed:
        state = "passed"
    else:
        state = "failed"
    message = report.longreprtext if report.failed else ""
    if report.capstdout:
        message = report.capstdout + ("\n" + message if message else "")
    _emit(
        {
            "event": state,
            "name": _name(report.nodeid),
            "duration": report.duration,
            "message": message,
        }
    )
