//! The XSLT run configuration (S25, IntelliJ's): a stylesheet applied to
//! an XML file by `xsltproc` (libxslt: on macOS and most Linux systems),
//! with parameters, the result in the Run window or written to a file.

use std::path::Path;

use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{ConfigField, ConfigType, FieldKind, Values};

const STYLESHEET: &str = "stylesheet";
const INPUT: &str = "input";
const OUTPUT: &str = "output";
const PARAMS: &str = "params";

fn path(root: &Path, v: &str) -> String {
    let p = Path::new(v.trim());
    if p.is_absolute() {
        p.display().to_string()
    } else {
        root.join(p).display().to_string()
    }
}

/// `xsltproc`'s arguments for the values.
pub fn args(root: &Path, v: &Values) -> Result<Vec<String>, String> {
    let get = |k: &str| v.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
    let (xsl, input) = (get(STYLESHEET), get(INPUT));
    if xsl.is_empty() {
        return Err("Choose the stylesheet".into());
    }
    if input.is_empty() {
        return Err("Choose the XML file to transform".into());
    }
    let mut args = Vec::new();
    // `name=value` a line: string parameters.
    for line in get(PARAMS).lines() {
        if let Some((k, val)) = line.split_once('=') {
            args.extend(["--stringparam".into(), k.trim().into(), val.trim().into()]);
        }
    }
    let out = get(OUTPUT);
    if !out.is_empty() {
        args.extend(["-o".into(), path(root, &out)]);
    }
    args.push(path(root, &xsl));
    args.push(path(root, &input));
    Ok(args)
}

fn command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let args = args(root, v)?;
    let name = Path::new(v.get(STYLESHEET).map(String::as_str).unwrap_or(""))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "XSLT".into());
    Ok(RunConfig {
        name,
        program: "xsltproc".into(),
        args,
        cwd: root.to_path_buf(),
        env: Vec::new(),
        terminal: false,
        input: None,
        task: None,
    })
}

pub fn xslt_type() -> ConfigType {
    let text = |key, title, placeholder, help| ConfigField {
        key,
        title,
        kind: FieldKind::Text,
        default: "",
        placeholder,
        help,
    };
    ConfigType {
        id: "xslt",
        name: "XSLT",
        icon: None,
        fields: vec![
            text(
                STYLESHEET,
                "XSLT script file",
                "style.xsl",
                "From the project's folder",
            ),
            text(
                INPUT,
                "Choose XML input file",
                "data.xml",
                "The document transformed",
            ),
            text(OUTPUT, "Save to file", "", "Empty: shown in the Run window"),
            text(
                PARAMS,
                "Parameters",
                "",
                "name=value, one a line (string parameters)",
            ),
        ],
        command: Box::new(command),
        debug: None,
        runnables: None,
        upgrade: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
        coverage: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines() {
        let root = Path::new("/p");
        let v = Values::from([
            (STYLESHEET.to_string(), "x/style.xsl".to_string()),
            (INPUT.to_string(), "data.xml".to_string()),
            (OUTPUT.to_string(), "out.html".to_string()),
            (PARAMS.to_string(), "title = Hi\nn=2".to_string()),
        ]);
        assert_eq!(
            args(root, &v).unwrap(),
            [
                "--stringparam",
                "title",
                "Hi",
                "--stringparam",
                "n",
                "2",
                "-o",
                "/p/out.html",
                "/p/x/style.xsl",
                "/p/data.xml"
            ]
        );
        let none = Values::from([(STYLESHEET.to_string(), "s.xsl".to_string())]);
        assert_eq!(
            args(root, &none).unwrap_err(),
            "Choose the XML file to transform"
        );
    }

    /// The real `xsltproc`, where it's installed.
    #[test]
    fn transforms_with_xsltproc() {
        let found = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join("xsltproc").is_file()))
            .unwrap_or(false);
        if !found {
            return;
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-xslt-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("d.xml"), "<r><i>a</i><i>b</i></r>").unwrap();
        std::fs::write(
            dir.join("s.xsl"),
            "<xsl:stylesheet version=\"1.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\"><xsl:output method=\"text\"/><xsl:param name=\"p\"/><xsl:template match=\"/\"><xsl:value-of select=\"$p\"/>:<xsl:value-of select=\"count(//i)\"/></xsl:template></xsl:stylesheet>",
        )
        .unwrap();
        let v = Values::from([
            (STYLESHEET.to_string(), "s.xsl".to_string()),
            (INPUT.to_string(), "d.xml".to_string()),
            (PARAMS.to_string(), "p=n".to_string()),
        ]);
        let rc = command(&dir, &v).unwrap();
        let out = std::process::Command::new(&rc.program)
            .args(&rc.args)
            .current_dir(&rc.cwd)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "n:2");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
