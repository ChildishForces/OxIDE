//! Solana's keys as Anchor's projects keep them (S26): base58 addresses,
//! a program's keypair (`target/deploy/<name>-keypair.json`, 64 numbers:
//! the secret then the public key) and the program ID it declares
//! (`declare_id!("…")` in `programs/<name>/src/lib.rs`). **Sync Anchor
//! Keys** writes each program's keypair's address into `Anchor.toml`'s
//! `[programs.*]` and its `declare_id!`, as `anchor keys sync` does,
//! without the tool. Only the public half of a keypair is read.

use std::path::{Path, PathBuf};

const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Base58 (Bitcoin's alphabet, Solana's addresses).
pub fn base58(bytes: &[u8]) -> String {
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    let mut digits: Vec<u8> = Vec::new();
    for &b in &bytes[zeros..] {
        let mut carry = u32::from(b);
        for d in digits.iter_mut() {
            carry += u32::from(*d) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = "1".repeat(zeros);
    out.extend(digits.iter().rev().map(|d| ALPHABET[*d as usize] as char));
    out
}

/// Base58 read back (`None`: a character outside the alphabet).
pub fn unbase58(s: &str) -> Option<Vec<u8>> {
    let zeros = s.bytes().take_while(|b| *b == b'1').count();
    let mut bytes: Vec<u8> = Vec::new();
    for c in s.bytes().skip(zeros) {
        let mut carry = ALPHABET.iter().position(|a| *a == c)? as u32;
        for b in bytes.iter_mut() {
            carry += u32::from(*b) * 58;
            *b = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let mut out = vec![0u8; zeros];
    out.extend(bytes.iter().rev());
    Some(out)
}

/// Whether `s` is a Solana address: base58 of 32 bytes.
pub fn is_address(s: &str) -> bool {
    unbase58(s).is_some_and(|b| b.len() == 32)
}

/// A keypair file's address: the last 32 of its 64 numbers.
pub fn keypair_address(json: &str) -> Option<String> {
    let v: Vec<u8> = serde_json::from_str(json).ok()?;
    (v.len() == 64).then(|| base58(&v[32..]))
}

/// A program's keypair file in the project.
pub fn keypair_path(root: &Path, program: &str) -> PathBuf {
    root.join("target/deploy")
        .join(format!("{}-keypair.json", program.replace('-', "_")))
}

/// The programs in `programs/`: their crate names (folders with a
/// `Cargo.toml`), sorted.
pub fn programs(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(root.join("programs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("Cargo.toml").is_file())
        .map(|e| {
            let dir = e.path();
            let name = std::fs::read_to_string(dir.join("Cargo.toml"))
                .ok()
                .and_then(|t| package_name(&t))
                .unwrap_or_else(|| e.file_name().to_string_lossy().into_owned());
            (name.replace('-', "_"), dir)
        })
        .collect();
    out.sort();
    out
}

fn package_name(cargo_toml: &str) -> Option<String> {
    let doc: toml_edit::DocumentMut = cargo_toml.parse().ok()?;
    doc.get("package")?
        .get("name")?
        .as_str()
        .map(str::to_string)
}

/// `declare_id!("…")`: the ID's byte range (inside the quotes).
pub fn declared_id(source: &str) -> Option<std::ops::Range<usize>> {
    let at = source.find("declare_id!")?;
    let open = at + source[at..].find('"')? + 1;
    let close = open + source[open..].find('"')?;
    Some(open..close)
}

/// What Sync Anchor Keys changes: each file and its new text.
pub fn sync(root: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let mut out = Vec::new();
    let anchor_path = root.join("Anchor.toml");
    let text = std::fs::read_to_string(&anchor_path).map_err(|e| format!("Anchor.toml: {e}"))?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("Anchor.toml: {e}"))?;
    let mut changed_toml = false;
    let mut found = 0;
    for (name, dir) in programs(root) {
        let Some(addr) = std::fs::read_to_string(keypair_path(root, &name))
            .ok()
            .and_then(|j| keypair_address(&j))
        else {
            continue;
        };
        found += 1;
        // Every cluster's table that names the program.
        if let Some(programs) = doc.get_mut("programs").and_then(|p| p.as_table_like_mut()) {
            for (_, cluster) in programs.iter_mut() {
                if let Some(t) = cluster.as_table_like_mut()
                    && let Some(v) = t.get_mut(&name)
                    && v.as_str() != Some(addr.as_str())
                {
                    *v = toml_edit::value(addr.clone());
                    changed_toml = true;
                }
            }
        }
        let lib = dir.join("src/lib.rs");
        if let Ok(src) = std::fs::read_to_string(&lib)
            && let Some(r) = declared_id(&src)
            && src[r.clone()] != addr
        {
            let mut new = src.clone();
            new.replace_range(r, &addr);
            out.push((lib, new));
        }
    }
    if found == 0 {
        return Err(
            "No program keypairs in target/deploy: build the programs first (anchor build)".into(),
        );
    }
    if changed_toml {
        out.push((anchor_path, doc.to_string()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base58_both_ways() {
        // The system program's address: 32 zero bytes.
        assert_eq!(base58(&[0u8; 32]), "11111111111111111111111111111111");
        assert_eq!(base58(b"hello world"), "StV1DL6CwTryKyV");
        assert_eq!(unbase58("StV1DL6CwTryKyV").unwrap(), b"hello world");
        assert!(unbase58("0OIl").is_none());
        assert!(is_address("11111111111111111111111111111111"));
        assert!(is_address("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"));
        assert!(!is_address("StV1DL6CwTryKyV"));
    }

    #[test]
    fn keypairs_and_sync() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-anchor-keys-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("programs/my-prog/src")).unwrap();
        std::fs::create_dir_all(dir.join("target/deploy")).unwrap();
        std::fs::write(
            dir.join("programs/my-prog/Cargo.toml"),
            "[package]\nname = \"my-prog\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("programs/my-prog/src/lib.rs"),
            "use anchor_lang::prelude::*;\n\ndeclare_id!(\"11111111111111111111111111111111\");\n",
        )
        .unwrap();
        let mut kp = vec![7u8; 32];
        kp.extend([0u8; 31]);
        kp.push(1);
        std::fs::write(
            dir.join("target/deploy/my_prog-keypair.json"),
            serde_json::to_string(&kp).unwrap(),
        )
        .unwrap();
        let addr = keypair_address(&serde_json::to_string(&kp).unwrap()).unwrap();
        assert_eq!(addr, "11111111111111111111111111111112");
        std::fs::write(
            dir.join("Anchor.toml"),
            "# mine\n[programs.localnet]\nmy_prog = \"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS\" # kept\n\n[provider]\ncluster = \"localnet\"\n",
        )
        .unwrap();
        let changes = sync(&dir).unwrap();
        assert_eq!(changes.len(), 2);
        let lib = &changes[0].1;
        assert!(
            lib.contains("declare_id!(\"11111111111111111111111111111112\")"),
            "{lib}"
        );
        let toml = &changes[1].1;
        assert!(toml.starts_with("# mine\n"), "{toml}");
        assert!(
            toml.contains("my_prog = \"11111111111111111111111111111112\""),
            "{toml}"
        );
        assert_eq!(programs(&dir)[0].0, "my_prog");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
