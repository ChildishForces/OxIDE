// OxIDE (D-372). OxIDE's Jest reporter: one `##oxide-test {json}` line per event.
const path = require("node:path");
const out = (e) => process.stdout.write(`\n##oxide-test ${JSON.stringify(e)}\n`);
const file = (test) => path.relative(process.cwd(), test.path);
class OxideReporter {
  constructor() { this.seen = new Set(); }
  onTestCaseStart(test, info) {
    out({ event: "started", file: file(test), path: [...info.ancestorTitles, info.title] });
  }
  onTestCaseResult(test, r) { this.result(test, r); }
  // Jest before onTestCaseResult, or results it didn't stream.
  onTestFileResult(test, results) {
    for (const r of results.testResults) this.result(test, r);
  }
  result(test, r) {
    const names = [...r.ancestorTitles, r.title];
    const key = test.path + "\0" + names.join("\0");
    if (this.seen.has(key)) return;
    this.seen.add(key);
    const base = { file: file(test), path: names, duration: r.duration ?? undefined };
    if (r.status === "passed") out({ event: "passed", ...base });
    else if (r.status === "failed") out({ event: "failed", ...base, message: (r.failureMessages || []).join("\n") });
    else out({ event: "skipped", ...base });
  }
}
module.exports = OxideReporter;
