//! The HTTP Client's model (no UI): reading request files, environments
//! and variables, sending requests through `oxide_net`, formatting and
//! keeping responses, and cURL both ways. Plain Rust, so it's testable on
//! its own; the workbench glue is in the crate's `lib.rs` and `run.rs`.

pub mod cookies;
pub mod curl;
pub mod digest;
pub mod env;
pub mod exec;
pub mod format;
pub mod history;
pub mod oauth;
pub mod parse;
pub mod ssl;
pub mod vars;
