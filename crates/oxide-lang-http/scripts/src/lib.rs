//! The HTTP Client's script engine (D-830): IntelliJ's response handler
//! and pre-request scripts (`> {% %}`, `< {% %}`, `> handler.js`) run by
//! Boa, compiled to a WebAssembly component. The host (oxide-lang-http)
//! hands it a request's scripts and what they may read as JSON, and
//! gets back what they logged and tested and the variables they left.
//!
//! The API is IntelliJ's (http-client-reference, http-response-reference,
//! javascript-api-supported-by-http-client, the crypto API reference):
//! `client`, `request`, `response`, `jsonPath`, `xpath`, `crypto`, `jwt`,
//! `console`, `DOMParser`, `URLSearchParams`, `btoa`/`atob`, ES modules
//! from files. Most of it is JavaScript (`prelude.js`); what needs Rust
//! (positions, JSONPath, XML, XPath, cryptography) is in `natives.rs`.

wit_bindgen::generate!({ world: "scripts", path: "wit" });

mod crypto;
mod engine;
mod jsonpath;
mod markup;
mod natives;

struct Scripts;

impl Guest for Scripts {
    fn run(input: String) -> String {
        engine::run(&input)
    }
}

export!(Scripts);
