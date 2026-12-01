//! Running a request's scripts: a fresh Boa context each run, the API
//! (`prelude.js` over the natives) set up from the host's JSON, then the
//! file's shared block (`={% %}`) and the script, as a classic script or,
//! when it imports or exports, as a module (its imports read through the
//! host). What they did goes back as JSON.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use boa_engine::builtins::promise::PromiseState;
use boa_engine::module::{ModuleLoader, Referrer};
use boa_engine::{
    Context, JsError, JsResult, JsString, JsValue, Module, Source, js_string,
    module::ModuleRequest, object::builtins::JsFunction, script::Script,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The prelude's own path, never a user's place.
pub const PRELUDE: &str = "<oxide>";

#[derive(Deserialize)]
struct Input {
    /// The scripts to run in turn: the file's shared block first (if
    /// any), then the request's script.
    scripts: Vec<ScriptSrc>,
    /// What the API reads: `kind` ("pre" or "handler"), `globals`,
    /// `globalHeaders`, `environment`, `variables`, `request`,
    /// `response`, `iteration`, `templateValues`.
    state: Value,
}

#[derive(Deserialize)]
struct ScriptSrc {
    source: String,
    /// Where it is (a request file, or a handler's `.js` file).
    path: String,
    /// 1-based line and column its first character is at there.
    line: u32,
    column: u32,
    /// The file's shared block (`={% %}`): its imports and declarations
    /// are seen by the request's scripts.
    #[serde(default)]
    shared: bool,
}

thread_local! {
    /// What the scripts said, in order: `{"log": text}`,
    /// `{"test": {...}}`, `{"error": {...}}`.
    pub static EVENTS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
}

pub fn emit(v: Value) {
    EVENTS.with(|e| e.borrow_mut().push(v));
}

/// Run `input`; the answer's JSON.
pub fn run(input: &str) -> String {
    EVENTS.with(|e| e.borrow_mut().clear());
    let input: Input = match serde_json::from_str(input) {
        Ok(i) => i,
        Err(e) => return json!({ "fatal": format!("bad input: {e}") }).to_string(),
    };
    let loader = Rc::new(Loader::default());
    let mut cx = match Context::builder().module_loader(loader).build() {
        Ok(c) => c,
        Err(e) => return json!({ "fatal": e.to_string() }).to_string(),
    };
    cx.runtime_limits_mut().set_recursion_limit(2_000);
    if let Err(e) = crate::natives::register(&mut cx) {
        return json!({ "fatal": e.to_string() }).to_string();
    }
    let setup = match prelude(&mut cx, &input.state) {
        Ok(f) => f,
        Err(e) => return json!({ "fatal": describe(&e, &mut cx).0 }).to_string(),
    };
    let mut exited = false;
    let mut error = Value::Null;
    for s in &input.scripts {
        let r = if is_module(&s.source) {
            eval_module(&mut cx, s)
        } else {
            eval_script(&mut cx, s)
        };
        if let Err(e) = r {
            if is_exit(&e, &mut cx) {
                exited = true;
                break;
            }
            let (message, place) = describe(&e, &mut cx);
            // A syntax error is placed by its message: in this script.
            let place = place.map(|(p, l)| (if p.is_empty() { s.path.clone() } else { p }, l));
            error = json!({ "message": message, "path": place.as_ref().map(|p| &p.0), "line": place.map(|p| p.1) });
            emit(json!({ "error": error.clone() }));
            break;
        }
    }
    // What the scripts left: globals, headers, the request's variables.
    let state = setup
        .call(&JsValue::undefined(), &[], &mut cx)
        .ok()
        .and_then(|v| v.as_string().map(|s| s.to_std_string_escaped()))
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null);
    let events = EVENTS.with(|e| std::mem::take(&mut *e.borrow_mut()));
    json!({ "events": events, "state": state, "exited": exited, "error": error }).to_string()
}

/// Evaluate the prelude with the host's state; gives the function that
/// reads the state back.
fn prelude(cx: &mut Context, state: &Value) -> JsResult<JsFunction> {
    let src = include_str!("prelude.js");
    let f = cx.eval(Source::from_bytes(src).with_path(Path::new(PRELUDE)))?;
    let f = f
        .as_callable()
        .and_then(|o| JsFunction::from_object(o.clone()))
        .ok_or_else(|| JsError::from_opaque(js_string!("the prelude isn't a function").into()))?;
    let state = JsValue::from_json(state, cx)?;
    let read = f.call(&JsValue::undefined(), &[state], cx)?;
    read.as_callable()
        .and_then(|o| JsFunction::from_object(o.clone()))
        .ok_or_else(|| JsError::from_opaque(js_string!("the prelude gave no reader").into()))
}

/// A script's source placed at its line and column (so the engine's
/// positions are the file's).
fn placed(s: &ScriptSrc) -> String {
    let mut src = "\n".repeat(s.line.saturating_sub(1) as usize);
    src.push_str(&" ".repeat(s.column.saturating_sub(1) as usize));
    src.push_str(&s.source);
    if s.shared {
        // Its names for every script after it.
        let names = shared_names(&s.source);
        if !names.is_empty() {
            src.push_str(";\n");
            for n in names {
                src.push_str(&format!("globalThis[{n:?}] = {n};"));
            }
        }
    }
    src
}

fn eval_script(cx: &mut Context, s: &ScriptSrc) -> JsResult<()> {
    let src = placed(s);
    let script = Script::parse(
        Source::from_bytes(&src).with_path(Path::new(&s.path)),
        None,
        cx,
    )?;
    let r = script.evaluate(cx);
    cx.run_jobs()?;
    r.map(|_| ())
}

fn eval_module(cx: &mut Context, s: &ScriptSrc) -> JsResult<()> {
    let src = placed(s);
    let module = Module::parse(
        Source::from_bytes(&src).with_path(Path::new(&s.path)),
        None,
        cx,
    )?;
    let p = module.load_link_evaluate(cx);
    cx.run_jobs()?;
    match p.state() {
        PromiseState::Fulfilled(_) => Ok(()),
        PromiseState::Rejected(e) => Err(JsError::from_opaque(e)),
        PromiseState::Pending => Err(JsError::from_opaque(
            js_string!("the script's module never finished (an await that never ends)").into(),
        )),
    }
}

/// Whether a source has `import` or `export` statements (a module).
pub fn is_module(src: &str) -> bool {
    src.lines().any(|l| {
        let t = l.trim_start();
        let word = |w: &str| {
            t.strip_prefix(w)
                .is_some_and(|r| r.starts_with([' ', '\t', '{', '*', '"', '\'']))
        };
        word("import") || word("export")
    })
}

/// The names a shared block's imports and top-level declarations bind.
fn shared_names(src: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let ident = |s: &str| -> Option<String> {
        let n: String = s
            .trim()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
            .collect();
        (!n.is_empty() && !n.starts_with(|c: char| c.is_ascii_digit())).then_some(n)
    };
    // Statements, roughly: split on `;` and line breaks at depth 0.
    let mut depth = 0i32;
    let mut stmt = String::new();
    let mut stmts = Vec::new();
    for c in src.chars() {
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
        if (c == ';' || c == '\n') && depth <= 0 {
            stmts.push(std::mem::take(&mut stmt));
        } else {
            stmt.push(c);
        }
    }
    stmts.push(stmt);
    for s in stmts {
        let t = s.trim();
        if let Some(rest) = t.strip_prefix("import") {
            let Some((clause, _)) = rest.rsplit_once("from") else {
                continue;
            };
            let clause = clause.trim();
            // `def, { a, b as c }`, `* as ns`, `{ a }`.
            let (head, braces) = match clause.find('{') {
                Some(i) => (
                    &clause[..i],
                    Some(&clause[i + 1..clause.rfind('}').unwrap_or(clause.len())]),
                ),
                None => (clause, None),
            };
            for part in head.split(',') {
                let p = part.trim();
                if let Some(ns) = p.strip_prefix('*') {
                    if let Some(n) = ns.trim().strip_prefix("as").and_then(ident) {
                        out.push(n);
                    }
                } else if let Some(n) = ident(p) {
                    out.push(n);
                }
            }
            for part in braces.unwrap_or("").split(',') {
                let p = part.trim();
                let local = p.rsplit_once(" as ").map_or(p, |(_, l)| l);
                if let Some(n) = ident(local) {
                    out.push(n);
                }
            }
        } else {
            let t = t.strip_prefix("export ").unwrap_or(t);
            for kw in [
                "function ",
                "async function ",
                "class ",
                "const ",
                "let ",
                "var ",
            ] {
                if let Some(rest) = t.strip_prefix(kw) {
                    if let Some(n) = ident(rest.trim_start_matches('*')) {
                        out.push(n);
                    }
                    break;
                }
            }
        }
    }
    out.retain(|n| !["default", "as", "from"].contains(&n.as_str()));
    out.dedup();
    out
}

/// Whether `e` is `client.exit()`'s.
fn is_exit(e: &JsError, cx: &mut Context) -> bool {
    e.as_opaque()
        .and_then(|v| v.as_object())
        .and_then(|o| o.get(js_string!("__oxideExit"), cx).ok())
        .is_some_and(|v| v.to_boolean())
}

/// An error's message, and where it happened in the user's code: the
/// innermost place in its stack that isn't the prelude's.
pub fn describe(e: &JsError, cx: &mut Context) -> (String, Option<(String, u32)>) {
    let text = e.to_string();
    let mut lines = text.lines();
    let mut message = lines.next().unwrap_or("").to_string();
    // An opaque value: its own words (`throw "x"`, an Error's message).
    if let Some(v) = e.as_opaque() {
        if let Some(o) = v.as_object() {
            let mut text_of = |key: JsString| {
                o.get(key, cx)
                    .ok()
                    .filter(|v| !v.is_undefined())
                    .and_then(|v| v.to_string(cx).ok())
                    .map(|v| v.to_std_string_escaped())
            };
            let name = text_of(js_string!("name"));
            let msg = text_of(js_string!("message"));
            if let Some(m) = msg {
                message = match name {
                    Some(n) if !n.is_empty() => format!("{n}: {m}"),
                    _ => m,
                };
            }
        } else if let Some(s) = v.as_string() {
            message = s.to_std_string_escaped();
        }
    }
    let place = text.lines().find_map(place_in).or_else(|| {
        // A syntax error names its line in its message.
        let m = &message;
        let i = m.find("line ")?;
        let n: String = m[i + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        Some((String::new(), n.parse().ok()?))
    });
    // Its place is given apart: not in its words too.
    if let Some(i) = message.rfind(" (")
        && message.ends_with(')')
        && (message[i..].contains(':') || message[i..].contains("native"))
    {
        message.truncate(i);
    }
    (message, place)
}

/// `at f (path:line:col)` → (path, line), unless it's the prelude's.
fn place_in(line: &str) -> Option<(String, u32)> {
    let t = line.trim().strip_prefix("at ")?;
    let inner = &t[t.rfind('(')? + 1..t.rfind(')')?];
    let mut parts = inner.rsplitn(3, ':');
    let _col = parts.next()?;
    let line: u32 = parts.next()?.parse().ok()?;
    let path = parts.next()?.to_string();
    (path != PRELUDE && !path.starts_with("native")).then_some((path, line))
}

/// Where the innermost user code calling into the API is (a test's
/// `client.test` line).
pub fn caller(cx: &Context) -> Option<(String, u32)> {
    cx.stack_trace().find_map(|f| {
        let loc = f.position();
        let path = loc.path.to_string();
        if path == PRELUDE || path.is_empty() {
            return None;
        }
        Some((path, loc.position.map(|p| p.line_number())?))
    })
}

/// Modules imported by scripts: read through the host, relative to the
/// importing file's folder (`.js` added when the name has no extension),
/// each read once per run.
#[derive(Default)]
struct Loader {
    cache: RefCell<HashMap<PathBuf, Module>>,
}

impl ModuleLoader for Loader {
    fn load_imported_module(
        self: Rc<Self>,
        referrer: Referrer,
        request: ModuleRequest,
        context: &RefCell<&mut Context>,
    ) -> impl Future<Output = JsResult<Module>> {
        let result = (|| {
            let spec = request.specifier().to_std_string_escaped();
            let base = referrer
                .path()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let mut path = normalize(&base.join(&spec));
            if let Some(m) = self.cache.borrow().get(&path) {
                return Ok(m.clone());
            }
            // `./lib/util` is `./lib/util.js` (or `.mjs`).
            let load =
                |p: &Path| crate::oxide::http_scripts::host::load_module(&p.to_string_lossy());
            let mut source = Err(String::new());
            if path.extension().is_none() {
                for ext in ["js", "mjs"] {
                    let p = path.with_extension(ext);
                    source = load(&p);
                    if source.is_ok() {
                        path = p;
                        break;
                    }
                }
            } else {
                source = load(&path);
            }
            let source = source.map_err(|e| {
                JsError::from_opaque(JsString::from(format!("Can't import {spec}: {e}")).into())
            })?;
            let module = Module::parse(
                Source::from_bytes(&source).with_path(&path),
                None,
                &mut context.borrow_mut(),
            )?;
            self.cache.borrow_mut().insert(path, module.clone());
            Ok(module)
        })();
        async { result }
    }
}

/// `a/./b/../c` → `a/c`.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// The API on its own (natively; the host runs the component).
    #[test]
    fn api() {
        let input = serde_json::json!({
            "scripts": [{"source": "client.log(new URLSearchParams({a: '1 2'}).toString()); client.log(btoa('hi')); client.log(atob('aGk='));", "path": "/p/a.http", "line": 1, "column": 1}],
            "state": {"kind": "pre"}
        });
        let out: serde_json::Value = serde_json::from_str(&super::run(&input.to_string())).unwrap();
        assert_eq!(out["error"], serde_json::Value::Null, "{out}");
        assert_eq!(out["events"][0]["log"], "a=1+2", "{out}");
        assert_eq!(out["events"][1]["log"], "aGk=", "{out}");
        assert_eq!(out["events"][2]["log"], "hi", "{out}");
    }
}

#[cfg(test)]
mod api_tests {
    /// The whole documented API, checked by scripts' own tests: each
    /// `client.test` must pass.
    #[test]
    fn documented_api() {
        let script = r#"
const eq = (a, b, m) => client.assert(JSON.stringify(a) === JSON.stringify(b), (m || "") + " " + JSON.stringify(a) + " != " + JSON.stringify(b));
client.test("request in a pre-request script", () => {
  eq(request.method, "POST");
  eq(request.url.getRaw(), "{{host}}/x");
  eq(request.url().tryGetSubstituted(), "http://h/x");
  eq(request.body.getRaw(), "{\"a\": {{n}}}");
  eq(request.headers.all.length, 2);
  eq(request.headers.all[0].name, "Accept");
  eq(request.headers.findByName("x-raw").getRawValue(), "{{t}}");
  eq(request.headers.findByName("X-RAW").tryGetSubstitutedValue(), "T");
  eq(request.environment.get("host"), "http://h");
  eq(request.environment.get("nope"), null);
  request.variables.set("v", "1");
  eq(request.variables.get("v"), "1");
  eq(request.iteration(), 2);
  eq(request.templateValue(0), "Dune");
});
client.test("globals", () => {
  client.global.set("a", "b");
  eq(client.global.get("a"), "b");
  eq(client.global.isEmpty(), false);
  client.global.clearAll();
  eq(client.global.isEmpty(), true);
  eq(client.global.get("a"), null);
});
client.test("DOM and xpath", () => {
  const doc = new DOMParser().parseFromString("<a><b id='x' class='c d' name='n'>hi</b><b>yo</b></a>", "application/xml");
  eq(doc.documentElement.tagName, "a");
  eq(doc.getElementsByTagName("b").length, 2);
  eq(doc.getElementById("x").textContent, "hi");
  eq(doc.getElementsByClassName("d")[0].id, "x");
  eq(doc.getElementsByName("n")[0].className, "c d");
  const e = doc.createElement("e");
  doc.documentElement.appendChild(e);
  eq(doc.documentElement.lastChild.nodeName, "e");
  eq(e.parentNode.firstChild.firstChild.nodeValue, "hi");
  eq(xpath(doc, "count(//b)"), 2);
  eq(xpath("<r><t>v</t></r>", "/r/t/text()"), "v");
  const html = new DOMParser().parseFromString("<p>a<br>b</p>", "text/html");
  eq(html.getElementsByTagName("br").length, 1);
});
client.test("jsonPath", () => {
  eq(jsonPath({s: [{t: 1}, {t: 2}]}, "$.s[*].t"), [1, 2]);
  eq(jsonPath('{"a": 1}', "$.a"), 1);
});
client.test("URLSearchParams", () => {
  const p = new URLSearchParams("a=1&b=x+y&a=2");
  eq(p.getAll("a"), ["1", "2"]);
  eq(p.get("b"), "x y");
  p.set("a", "3"); p.append("c", "&");
  eq(p.toString(), "a=3&b=x+y&c=%26");
  eq([...p.keys()], ["a", "b", "c"]);
});
client.test("crypto hashes and HMAC", () => {
  eq(crypto.sha1().updateWithText("abc").digest().toHex(), "a9993e364706816aba3e25717850c26c9cd0d89d");
  eq(crypto.md5().updateWithHex("616263").digest().toHex(), "900150983cd24fb0d6963f7d28e17f72");
  eq(crypto.sha256().updateWithBase64("YWJj").digest().toBase64(), "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=");
  eq(crypto.hmac.sha256().withTextSecret("Jefe").updateWithText("what do ya want for nothing?").digest().toHex(), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
  eq(crypto.hmac.sha3(512).withHexSecret("00").updateWithText("x").digest().toHex().length, 128);
  eq(crypto.randomUUID().length, 36);
  eq(crypto.getRandomValues(new Uint8Array(8)).length, 8);
});
client.test("crypto.subtle", () => {
  const ec = crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
  const data = new Uint8Array([1, 2, 3]);
  const sig = crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, ec.privateKey, data);
  eq(sig.byteLength, 64);
  eq(crypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, ec.publicKey, sig, data), true);
  const spki = crypto.subtle.exportKey("spki", ec.publicKey);
  const back = crypto.subtle.importKey("spki", spki, { name: "ECDSA", namedCurve: "P-256" }, true, ["verify"]);
  eq(crypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, back, sig, data), true);
  const jwk = crypto.subtle.exportKey("jwk", ec.privateKey);
  eq(jwk.kty, "EC");
  const rsa = crypto.subtle.generateKey({ name: "RSA-OAEP", modulusLength: 1024, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" }, true, ["encrypt", "decrypt"]);
  const c = crypto.subtle.encrypt({ name: "RSA-OAEP" }, rsa.publicKey, data);
  eq(Array.from(new Uint8Array(crypto.subtle.decrypt({ name: "RSA-OAEP" }, rsa.privateKey, c))), [1, 2, 3]);
  const h = crypto.subtle.generateKey({ name: "HMAC", hash: "SHA-256" }, true, ["sign"]);
  eq(crypto.subtle.verify("HMAC", h, crypto.subtle.sign("HMAC", h, data), data), true);
});
client.test("jwt", () => {
  const t = jwt.sign({ sub: "u" }, "secret", { audience: "aud", expiresIn: "1h" });
  eq(t.split(".").length, 3);
  eq(jwt.decode(t).sub, "u");
  eq(jwt.verify(t, "secret", { audience: "aud" }).sub, "u");
  let bad = false;
  try { jwt.verify(t, "other"); } catch (e) { bad = /invalid signature/.test(e.message); }
  eq(bad, true);
  const k = crypto.subtle.generateKey({ name: "RSA-PSS", modulusLength: 1024, hash: "SHA-256" }, true, ["sign", "verify"]);
  const ps = jwt.sign({ a: 1 }, k.privateKey, { algorithm: "PS256" });
  eq(jwt.verify(ps, k.publicKey).a, 1);
  const es = crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-384" }, true, ["sign", "verify"]);
  const tok = jwt.sign({ a: 2 }, es.privateKey, { algorithm: "ES384" });
  eq(jwt.verify(tok, es.publicKey, { algorithms: ["ES384"] }).a, 2);
});
client.test("console", () => { console.log({ a: 1 }); console.log("x", 1, null); });
"#;
        let input = serde_json::json!({
            "scripts": [{"source": script, "path": "/p/a.http", "line": 1, "column": 1}],
            "state": {"kind": "pre", "environment": {"host": "http://h"}, "iteration": 2, "templateValues": ["Dune"],
              "request": {"method": "POST", "urlRaw": "{{host}}/x", "url": "http://h/x", "bodyRaw": "{\"a\": {{n}}}", "body": "{\"a\": 1}",
                "headers": [{"name": "Accept", "raw": "*/*", "value": "*/*"}, {"name": "X-Raw", "raw": "{{t}}", "value": "T"}]}}
        });
        let out: serde_json::Value = serde_json::from_str(&super::run(&input.to_string())).unwrap();
        assert_eq!(out["error"], serde_json::Value::Null, "{out}");
        let failed: Vec<&serde_json::Value> = out["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e.get("test").is_some_and(|t| t["passed"] != true))
            .collect();
        assert!(failed.is_empty(), "{failed:#?}");
        let tests = out["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e.get("test").is_some())
            .count();
        assert_eq!(tests, 9);
        let logs: Vec<&str> = out["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["log"].as_str())
            .collect();
        assert_eq!(logs, ["{\n  \"a\": 1\n}", "x 1 null"]);
    }

    #[test]
    fn responses() {
        let script = r#"
const eq = (a, b) => client.assert(JSON.stringify(a) === JSON.stringify(b), JSON.stringify(a) + " != " + JSON.stringify(b));
client.test("xml body", () => { eq(response.body.getElementsByTagName("food")[0].getElementsByTagName("name")[0].textContent, "Toast"); });
"#;
        let mk = |kind: &str, body: &str| {
            serde_json::json!({
                "scripts": [{"source": script, "path": "/p/a.http", "line": 1, "column": 1}],
                "state": {"kind": "handler", "response": {"status": 200, "headers": [], "contentType": {}, "body": body, "bodyKind": kind}}
            })
        };
        let out: serde_json::Value = serde_json::from_str(&super::run(
            &mk("xml", "<menu><food><name>Toast</name></food></menu>").to_string(),
        ))
        .unwrap();
        assert_eq!(out["events"][0]["test"]["passed"], true, "{out}");
        let stream = r#"
let seen = [];
response.body.onEachLine((line, unsubscribe) => { seen.push(line.price); if (seen.length === 2) unsubscribe(); }, () => client.log("done " + seen.join(",")));
"#;
        let input = serde_json::json!({
            "scripts": [{"source": stream, "path": "/p/a.http", "line": 1, "column": 1}],
            "state": {"kind": "handler", "response": {"status": 200, "headers": [], "contentType": {}, "body": "data: {\"price\": 1}\n\ndata: {\"price\": 2}\n\ndata: {\"price\": 3}\n\n", "bodyKind": "sse"}}
        });
        let out: serde_json::Value = serde_json::from_str(&super::run(&input.to_string())).unwrap();
        assert_eq!(out["events"][0]["log"], "done 1,2", "{out}");
    }
}

#[cfg(test)]
mod place_tests {
    #[test]
    fn error_lines() {
        for (src, want) in [
            ("client.log(1);\n\nnope();", 7),
            ("let x = 1;\nx();", 6),
            ("\n\nthrow new Error('e')", 7),
            ("let = ;", 5),
        ] {
            let input = serde_json::json!({"scripts": [{"source": src, "path": "/p/a.http", "line": 5, "column": 1}], "state": {"kind": "pre"}});
            let out: serde_json::Value =
                serde_json::from_str(&super::run(&input.to_string())).unwrap();
            // Boa doesn't place a name's ReferenceError (it gives the
            // last call's place): that one is checked by its words.
            if src.contains("nope") {
                assert!(
                    out["error"]["message"]
                        .as_str()
                        .unwrap()
                        .starts_with("ReferenceError: nope is not defined"),
                    "{out}"
                );
                continue;
            }
            assert_eq!(out["error"]["line"], want, "{src}: {out}");
            assert_eq!(out["error"]["path"], "/p/a.http", "{src}: {out}");
            assert!(
                !out["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("(native)"),
                "{out}"
            );
        }
    }
}
