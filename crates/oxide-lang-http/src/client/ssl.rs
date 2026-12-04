//! An environment's TLS settings (S26, IntelliJ's `SSLConfiguration` in
//! `http-client.env.json`): a client certificate and its key (PEM files,
//! relative to the request file's folder or the project's), and
//! `verifyHostCertificate: false` to accept any server certificate (a
//! test server's own).
//!
//! ```json
//! "dev": {
//!   "SSLConfiguration": {
//!     "clientCertificate": "certs/client.pem",
//!     "clientCertificateKey": "certs/client.key",
//!     "verifyHostCertificate": true
//!   }
//! }
//! ```

use std::path::{Path, PathBuf};

use serde_json::Value;

pub const KEY: &str = "SSLConfiguration";

/// What the environment says: the certificate and key's bytes, and
/// whether the server goes unchecked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ssl {
    pub client_cert: Option<(Vec<u8>, Vec<u8>)>,
    pub insecure: bool,
}

/// A path given as a string or `{"path": …, "format": "PEM"}`.
fn path_of(v: Option<&Value>) -> Result<Option<String>, String> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_string())),
        Some(Value::Object(o)) => {
            let format = o.get("format").and_then(Value::as_str).unwrap_or("PEM");
            if !format.eq_ignore_ascii_case("PEM") {
                return Err(format!(
                    "client certificates in {format} aren't read: convert it to PEM (openssl pkcs12 -in cert.p12 -out cert.pem -nodes)"
                ));
            }
            Ok(o.get("path").and_then(Value::as_str).map(str::to_string))
        }
        Some(_) => Err("clientCertificate must be a path".into()),
    }
}

fn find(name: &str, dirs: &[&Path]) -> Result<PathBuf, String> {
    let p = Path::new(name);
    if p.is_absolute() {
        return Ok(p.to_path_buf());
    }
    dirs.iter()
        .map(|d| d.join(p))
        .find(|f| f.is_file())
        .ok_or_else(|| format!("the client certificate file {name} isn't there"))
}

/// The environment's `SSLConfiguration` (its variables, objects as JSON
/// text), files found from `dirs` in order.
pub fn from_env(env_vars: &[(String, String)], dirs: &[&Path]) -> Result<Ssl, String> {
    let Some((_, text)) = env_vars.iter().find(|(k, _)| k == KEY) else {
        return Ok(Ssl::default());
    };
    let v: Value = serde_json::from_str(text).map_err(|_| format!("{KEY} must be an object"))?;
    let insecure = v.get("verifyHostCertificate").and_then(Value::as_bool) == Some(false);
    let cert = path_of(v.get("clientCertificate"))?;
    let key = path_of(v.get("clientCertificateKey"))?;
    let client_cert = match cert {
        None => None,
        Some(c) => {
            if v.get("hasCertificatePassphrase").and_then(Value::as_bool) == Some(true) {
                return Err("keys with a passphrase aren't read: give the key unencrypted (openssl pkey -in key.pem -out plain.pem)".into());
            }
            let cert_path = find(&c, dirs)?;
            let cert_bytes =
                std::fs::read(&cert_path).map_err(|e| format!("{}: {e}", cert_path.display()))?;
            // No key file: the key is in the certificate's.
            let key_bytes = match key {
                Some(k) => {
                    let kp = find(&k, dirs)?;
                    std::fs::read(&kp).map_err(|e| format!("{}: {e}", kp.display()))?
                }
                None => cert_bytes.clone(),
            };
            Some((cert_bytes, key_bytes))
        }
    };
    Ok(Ssl {
        client_cert,
        insecure,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_from_the_environment() {
        let dir = std::env::temp_dir().join(format!("oxide-ssl-{}", super::super::cookies::now()));
        std::fs::create_dir_all(dir.join("certs")).unwrap();
        std::fs::write(dir.join("certs/c.pem"), "CERT").unwrap();
        std::fs::write(dir.join("certs/k.pem"), "KEY").unwrap();
        let env = |j: &str| vec![(KEY.to_string(), j.to_string())];
        assert_eq!(from_env(&[], &[&dir]).unwrap(), Ssl::default());
        let s = from_env(
            &env(r#"{"clientCertificate": "certs/c.pem", "clientCertificateKey": {"path": "certs/k.pem"}, "verifyHostCertificate": false}"#),
            &[Path::new("/nowhere"), &dir],
        )
        .unwrap();
        assert_eq!(s.client_cert, Some((b"CERT".to_vec(), b"KEY".to_vec())));
        assert!(s.insecure);
        assert!(from_env(&env(r#"{"clientCertificate": "missing.pem"}"#), &[&dir]).is_err());
        assert!(
            from_env(
                &env(r#"{"clientCertificate": {"path": "c.p12", "format": "P12"}}"#),
                &[&dir]
            )
            .unwrap_err()
            .contains("PEM")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
