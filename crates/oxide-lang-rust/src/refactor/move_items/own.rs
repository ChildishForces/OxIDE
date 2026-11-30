//! OxIDE's own Move tests, beyond intellij-rust's: what live use found.

use super::harness::check_with;

/// A dependency's derive macro (`serde::Deserialize`) comes along as an
/// import; the old module keeps what it still uses (found live on
/// `axum-service`).
#[test]
fn derive_macros_of_dependencies_are_imported() {
    check_with(
        &["serde"],
        r#"
    //- main.rs
        mod models;
        mod inputs;
    //- models.rs
        use serde::{Deserialize, Serialize};

        #[derive(Debug, Deserialize)]
        pub struct Create/*caret*/ {
            #[serde(default)]
            pub t: u8,
        }

        #[derive(Serialize)]
        pub struct Keep {}
    //- inputs.rs
        /*target*/
    "#,
        r#"
    //- models.rs
        use serde::Serialize;

        #[derive(Serialize)]
        pub struct Keep {}
    //- inputs.rs
        use serde::Deserialize;

        #[derive(Debug, Deserialize)]
        pub struct Create {
            #[serde(default)]
            pub t: u8,
        }
    "#,
    );
}
