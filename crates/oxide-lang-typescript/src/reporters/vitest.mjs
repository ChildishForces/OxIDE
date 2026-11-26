// OxIDE (D-372). OxIDE's Vitest reporter: one `##oxide-test {json}` line per event.
import path from "node:path";
const out = (e) => process.stdout.write(`\n##oxide-test ${JSON.stringify(e)}\n`);
const names = (tc) => {
  const parts = [];
  for (let p = tc.parent; p && p.type === "suite"; p = p.parent) parts.unshift(p.name);
  return parts.concat(tc.name);
};
const file = (tc) => path.relative(process.cwd(), tc.module.moduleId);
export default class OxideReporter {
  onTestCaseReady(tc) { out({ event: "started", file: file(tc), path: names(tc) }); }
  onTestCaseResult(tc) {
    const r = tc.result();
    const d = tc.diagnostic?.();
    const base = { file: file(tc), path: names(tc), duration: d?.duration };
    if (r.state === "passed") out({ event: "passed", ...base });
    else if (r.state === "failed") out({ event: "failed", ...base, message: (r.errors || []).map((e) => e.stack || e.message).join("\n") });
    else out({ event: "skipped", ...base });
  }
}
