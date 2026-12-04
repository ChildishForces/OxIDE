//! The HTTP Client's live templates (S26): IntelliJ's abbreviations for
//! request files (`gtr`, `gtrp`, `ptr`, `ptrp`, `mptr`, `fptr`), in
//! OxIDE's words, offered anywhere in a request file.

use std::sync::Arc;

use oxide_workbench::live_templates::{
    ContextType, EVERYWHERE, LiveTemplate, LiveTemplatesContribution, parse_xml,
};

pub fn templates() -> Vec<LiveTemplate> {
    parse_xml(include_str!("http.xml")).expect("bundled live templates parse")
}

pub fn contribution() -> LiveTemplatesContribution {
    LiveTemplatesContribution {
        extensions: crate::EXTENSIONS.to_vec(),
        contexts: vec![ContextType {
            id: "HTTP_REQUEST",
            title: "HTTP Request",
            parent: EVERYWHERE,
        }],
        context_at: Some(Arc::new(|_text: &str, _at: usize| vec!["HTTP_REQUEST"])),
        templates: templates(),
        functions: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn templates_load() {
        let t = super::templates();
        let names: Vec<&str> = t.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["gtr", "gtrp", "ptr", "ptrp", "mptr", "fptr"]);
    }
}
