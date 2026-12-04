//! Signing commits with GPG (S24, IntelliJ's **Configure GPG Key** and
//! signature status): the secret keys GnuPG has, the repository's
//! `commit.gpgsign` and `user.signingkey`, and what git says of a commit's
//! signature (`%G?`, `%GS`, `%GK`).

use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::cli::{git, git_unlogged};

/// A secret key: its long id and its first user id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretKey {
    pub id: String,
    pub user: String,
}

/// The secret keys in `gpg --list-secret-keys --with-colons`'s output,
/// leaving out revoked, expired and disabled ones (and ones that can't
/// sign).
pub fn parse_secret_keys(colons: &str) -> Vec<SecretKey> {
    let mut out: Vec<SecretKey> = Vec::new();
    // Whether the last `sec` line was a usable key (its `uid` follows).
    let mut open = false;
    for line in colons.lines() {
        let f: Vec<&str> = line.split(':').collect();
        match f.first().copied() {
            Some("sec") => {
                let validity = f.get(1).copied().unwrap_or("");
                let caps = f.get(11).copied().unwrap_or("");
                open = !matches!(validity, "r" | "e" | "d" | "i")
                    && (caps.is_empty() || caps.contains('S') || caps.contains('s'));
                if open {
                    out.push(SecretKey {
                        id: f.get(4).copied().unwrap_or("").to_string(),
                        user: String::new(),
                    });
                }
            }
            Some("uid") if open => {
                if let Some(k) = out.last_mut()
                    && k.user.is_empty()
                {
                    k.user = unescape(f.get(9).copied().unwrap_or(""));
                }
            }
            // A public key's listing: not a secret key's uid.
            Some("pub") => open = false,
            _ => {}
        }
    }
    out.retain(|k| !k.id.is_empty());
    out
}

/// GnuPG's `\x3a`-style escapes in colon listings.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\x") {
        out.push_str(&rest[..i]);
        let hex = rest.get(i + 2..i + 4).unwrap_or("");
        match u8::from_str_radix(hex, 16) {
            Ok(b) => {
                out.push(b as char);
                rest = &rest[i + 4..];
            }
            Err(_) => {
                out.push_str("\\x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The program git signs with (`gpg.program`, else `gpg`).
fn gpg_program(root: &Path) -> String {
    git_unlogged(root, &["config", "--get", "gpg.program"])
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "gpg".into())
}

/// The secret keys GnuPG has, through the program git signs with.
pub fn secret_keys(root: &Path) -> Result<Vec<SecretKey>, String> {
    let program = gpg_program(root);
    let out = Command::new(&program)
        .args(["--list-secret-keys", "--with-colons"])
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(parse_secret_keys(&String::from_utf8_lossy(&out.stdout)))
}

/// Whether the repository's commits are signed, and with which key, as
/// git sees it (the repository's config, else the user's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SigningConfig {
    pub sign: bool,
    pub key: Option<String>,
}

pub fn signing_config(root: &Path) -> SigningConfig {
    let get = |k: &str| {
        git_unlogged(root, &["config", "--get", k])
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    SigningConfig {
        sign: get("commit.gpgsign")
            .is_some_and(|v| matches!(v.as_str(), "true" | "yes" | "on" | "1")),
        key: get("user.signingkey"),
    }
}

/// Sign the repository's commits with `key`, or stop signing them
/// (`commit.gpgsign` and `user.signingkey` in the repository's config).
pub fn set_signing(root: &Path, sign: bool, key: Option<&str>) -> Result<String, String> {
    if sign {
        let key = key.ok_or("Choose a key to sign with")?;
        git(root, &["config", "--local", "user.signingkey", key])?;
        git(root, &["config", "--local", "commit.gpgsign", "true"])
    } else {
        git(root, &["config", "--local", "commit.gpgsign", "false"])
    }
}

/// A commit's signature, as git checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// `%G?`: G good, B bad, U good of unknown validity, X good but
    /// expired, Y good by an expired key, R good by a revoked key, E can't
    /// be checked.
    pub status: char,
    pub signer: String,
    pub key: String,
}

impl Signature {
    /// Whether it's a good signature git trusts.
    pub fn verified(&self) -> bool {
        self.status == 'G'
    }

    /// What it says, as a line of the commit's details.
    pub fn describe(&self) -> String {
        let by = if self.signer.is_empty() {
            format!("key {}", self.key)
        } else {
            self.signer.clone()
        };
        match self.status {
            'G' => format!("Signed by {by} (verified)"),
            'U' => format!("Signed by {by} (key not trusted)"),
            'X' => format!("Signed by {by} (signature expired)"),
            'Y' => format!("Signed by {by} (key expired)"),
            'R' => format!("Signed by {by} (key revoked)"),
            'B' => format!("Bad signature by {by}"),
            _ => format!("Signed with key {}, which can't be checked here", self.key),
        }
    }
}

/// Parse `%G?%x00%GS%x00%GK`; `None` for an unsigned commit.
pub fn parse_signature(line: &str) -> Option<Signature> {
    let mut f = line.trim_end_matches('\n').split('\0');
    let status = f.next()?.chars().next()?;
    if status == 'N' {
        return None;
    }
    Some(Signature {
        status,
        signer: f.next().unwrap_or("").to_string(),
        key: f.next().unwrap_or("").trim().to_string(),
    })
}

/// Commit `id`'s signature (`None`: unsigned).
pub fn signature(root: &Path, id: &str) -> Result<Option<Signature>, String> {
    let out = git_unlogged(
        root,
        &["show", "-s", "--format=%G?%x00%GS%x00%GK", id, "--"],
    )?;
    Ok(parse_signature(&out))
}

/// Which of `ids` are signed, and each signed one's `%G?` (for the log's
/// column). Unsigned commits cost git nothing; signed ones are checked.
pub fn signature_marks(root: &Path, ids: &[String]) -> Result<HashMap<String, char>, String> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(200) {
        let mut args = vec!["show", "-s", "--format=%H %G?"];
        args.extend(chunk.iter().map(String::as_str));
        args.push("--");
        let text = git_unlogged(root, &args)?;
        out.extend(text.lines().filter_map(|l| {
            let (id, s) = l.split_once(' ')?;
            let s = s.chars().next()?;
            (s != 'N').then(|| (id.to_string(), s))
        }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_keys_from_colons() {
        let listing = "\
sec:u:255:22:AAAA1111BBBB2222:1700000000:::u:::scESC:::+:::23::0:
fpr:::::::::0123456789ABCDEFAAAA1111BBBB2222:
uid:u::::1700000000::HASH::Ada Lovelace <ada@example.com>::::::::::0:
uid:u::::1700000000::HASH::Ada (work) <ada@work.example>::::::::::0:
ssb:u:255:18:CCCC3333DDDD4444:1700000000::::::e:::+:::23:
sec:e:255:22:EEEE5555FFFF6666:1500000000:1600000000::u:::scESC:::+:::23::0:
uid:e::::1500000000::HASH::Old Key <old@example.com>::::::::::0:
sec:u:255:22:9999000099990000:1700000000:::u:::scESC:::+:::23::0:
uid:u::::1700000000::HASH::Colon\\x3a Name <c@example.com>::::::::::0:
";
        assert_eq!(
            parse_secret_keys(listing),
            [
                SecretKey {
                    id: "AAAA1111BBBB2222".into(),
                    user: "Ada Lovelace <ada@example.com>".into()
                },
                SecretKey {
                    id: "9999000099990000".into(),
                    user: "Colon: Name <c@example.com>".into()
                },
            ]
        );
    }

    #[test]
    fn signatures_described() {
        assert_eq!(parse_signature("N\0\0\n"), None);
        let g = parse_signature("G\0Ada <ada@example.com>\0AAAA1111BBBB2222\n").unwrap();
        assert!(g.verified());
        assert_eq!(g.describe(), "Signed by Ada <ada@example.com> (verified)");
        let e = parse_signature("E\0\0AAAA1111BBBB2222").unwrap();
        assert_eq!(
            e.describe(),
            "Signed with key AAAA1111BBBB2222, which can't be checked here"
        );
    }

    /// The repository's signing config, written and read back (no key is
    /// used: nothing is signed).
    #[test]
    fn signing_config_round_trip() {
        let dir = std::env::temp_dir().join(format!("oxide-signing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]).unwrap();
        // Only this repository's config counts here.
        git(&dir, &["config", "--local", "commit.gpgsign", "false"]).unwrap();
        assert!(!signing_config(&dir).sign);
        assert!(set_signing(&dir, true, None).is_err());
        set_signing(&dir, true, Some("AAAA1111BBBB2222")).unwrap();
        assert_eq!(
            signing_config(&dir),
            SigningConfig {
                sign: true,
                key: Some("AAAA1111BBBB2222".into())
            }
        );
        set_signing(&dir, false, None).unwrap();
        assert!(!signing_config(&dir).sign);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
