//! Example OxIDE inspection plugin, compiled to a WebAssembly component.
//!
//! - `TODO` / `FIXME` comments → weak warning (like IntelliJ's TODO view)
//! - `.unwrap()` → warning ("may panic")
//! - a line containing `__SPIN__` makes the plugin loop forever, so the host
//!   can demonstrate that a runaway plugin is interrupted, not the IDE hung.
//!
//! Build: `cargo build --release --target wasm32-wasip2`

wit_bindgen::generate!({
    world: "inspection",
    path: "../../spikes/plugin-spike/wit",
});

use oxide::plugin::host;
use oxide::plugin::types::Severity;

struct TodoInspection;

impl Guest for TodoInspection {
    fn name() -> String {
        "TODO comments and unwrap() calls".into()
    }

    fn inspect(path: String, text: String) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (n, line) in text.lines().enumerate() {
            if line.contains("__SPIN__") {
                host::log(&format!("{path}: spinning forever (test)"));
                #[allow(clippy::empty_loop)]
                loop {}
            }
            if let Some(comment) = line.find("//") {
                for marker in ["TODO", "FIXME"] {
                    if let Some(i) = line[comment..].find(marker) {
                        let start = comment + i;
                        problems.push(Problem {
                            line: n as u32,
                            start: start as u32,
                            end: line.len() as u32,
                            severity: Severity::WeakWarning,
                            message: format!("{marker} comment"),
                        });
                    }
                }
            }
            let mut from = 0;
            while let Some(i) = line[from..].find(".unwrap()") {
                let start = from + i + 1;
                problems.push(Problem {
                    line: n as u32,
                    start: start as u32,
                    end: (start + "unwrap()".len()) as u32,
                    severity: Severity::Warning,
                    message: "`unwrap()` may panic; consider `?` or `expect`".into(),
                });
                from = start;
            }
        }
        problems
    }
}

export!(TodoInspection);
