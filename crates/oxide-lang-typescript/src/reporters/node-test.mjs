// OxIDE (D-372). OxIDE's node:test reporter: one `##oxide-test {json}` line per event.
import path from "node:path";
const line = (e) => `\n##oxide-test ${JSON.stringify(e)}\n`;
export default async function* oxide(source) {
  // Each file's open tests and suites by nesting, for their names.
  const stacks = new Map();
  for await (const { type, data } of source) {
    if (!data || data.nesting === undefined) continue;
    const file = data.file ? path.relative(process.cwd(), data.file) : "";
    const stack = stacks.get(file) ?? [];
    stacks.set(file, stack);
    if (type === "test:start") {
      stack.length = data.nesting;
      stack.push(data.name);
      continue;
    }
    if (type !== "test:pass" && type !== "test:fail") continue;
    stack.length = data.nesting;
    const names = stack.concat(data.name);
    // Suites and tests with subtests aren't tests here.
    if (data.details?.type === "suite") continue;
    const base = { file, path: names, duration: data.details?.duration_ms };
    if (data.skip !== undefined || data.todo !== undefined) yield line({ event: "skipped", ...base });
    else if (type === "test:pass") yield line({ event: "passed", ...base });
    else {
      const e = data.details?.error;
      const cause = e?.cause ?? e;
      yield line({ event: "failed", ...base, message: String(cause?.stack ?? cause?.message ?? e ?? "") });
    }
  }
}
