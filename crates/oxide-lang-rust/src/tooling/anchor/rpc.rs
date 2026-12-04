//! Solana's JSON-RPC (S26, the Solana tool window): a cluster's address,
//! and the calls the window makes through OxIDE's HTTP client: a
//! balance, an account, a transaction, an airdrop on test clusters.
//! Calls block: a worker thread's.

use serde_json::{Value, json};

/// A cluster: its name and RPC address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    pub name: String,
    pub url: String,
}

/// Solana's own clusters.
pub fn known() -> Vec<Cluster> {
    [
        ("localnet", "http://127.0.0.1:8899"),
        ("devnet", "https://api.devnet.solana.com"),
        ("testnet", "https://api.testnet.solana.com"),
        ("mainnet", "https://api.mainnet-beta.solana.com"),
    ]
    .into_iter()
    .map(|(n, u)| Cluster {
        name: n.into(),
        url: u.into(),
    })
    .collect()
}

/// Custom networks from the setting's lines: `name = https://…`.
pub fn custom(lines: &str) -> Vec<Cluster> {
    lines
        .lines()
        .filter_map(|l| {
            let (n, u) = l.split_once('=')?;
            let (n, u) = (n.trim(), u.trim());
            (!n.is_empty() && (u.starts_with("http://") || u.starts_with("https://"))).then(|| {
                Cluster {
                    name: n.into(),
                    url: u.into(),
                }
            })
        })
        .collect()
}

/// The cluster `name` (Anchor.toml's words, or a URL).
pub fn cluster(name: &str, all: &[Cluster]) -> Option<Cluster> {
    let n = name.trim();
    if n.starts_with("http://") || n.starts_with("https://") {
        return Some(Cluster {
            name: n.into(),
            url: n.into(),
        });
    }
    let n = if n == "mainnet-beta" { "mainnet" } else { n };
    all.iter().find(|c| c.name == n).cloned()
}

/// Whether airdrops can be asked of it (not mainnet).
pub fn can_airdrop(c: &Cluster) -> bool {
    !c.url.contains("mainnet")
}

/// The Solana Explorer's page for an address or a transaction.
pub fn explorer_url(c: &Cluster, what: &str, tx: bool) -> String {
    let kind = if tx { "tx" } else { "address" };
    let q = match c.name.as_str() {
        "mainnet" => String::new(),
        "devnet" | "testnet" => format!("?cluster={}", c.name),
        _ => format!(
            "?cluster=custom&customUrl={}",
            c.url.replace(':', "%3A").replace('/', "%2F")
        ),
    };
    format!("https://explorer.solana.com/{kind}/{what}{q}")
}

/// One call's result.
pub fn call(url: &str, method: &str, params: Value) -> Result<Value, String> {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let res = oxide_net::Request::new("POST", url.to_string())
        .header("Content-Type", "application/json")
        .timeout(Some(std::time::Duration::from_secs(30)))
        .body(body.to_string().into_bytes())
        .send()
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&res.body)
        .map_err(|_| format!("{url} answered {} {}", res.status, res.reason))?;
    if let Some(e) = v.get("error") {
        return Err(e["message"].as_str().unwrap_or("error").to_string());
    }
    Ok(v["result"].clone())
}

pub const LAMPORTS: f64 = 1_000_000_000.0;

/// An address's balance in SOL.
pub fn balance(url: &str, address: &str) -> Result<f64, String> {
    let r = call(url, "getBalance", json!([address]))?;
    Ok(r["value"].as_u64().unwrap_or(0) as f64 / LAMPORTS)
}

/// An account: `None` when there's none.
pub fn account(url: &str, address: &str) -> Result<Option<Value>, String> {
    let r = call(
        url,
        "getAccountInfo",
        json!([address, { "encoding": "base64" }]),
    )?;
    Ok((!r["value"].is_null()).then(|| r["value"].clone()))
}

/// Whether a program is deployed there (an executable account).
pub fn deployed(url: &str, program: &str) -> Result<bool, String> {
    Ok(account(url, program)?.is_some_and(|a| a["executable"].as_bool() == Some(true)))
}

/// A transaction by its signature.
pub fn transaction(url: &str, signature: &str) -> Result<Option<Value>, String> {
    let r = call(
        url,
        "getTransaction",
        json!([signature, { "encoding": "json", "maxSupportedTransactionVersion": 0 }]),
    )?;
    Ok((!r.is_null()).then_some(r))
}

/// Ask for SOL (localnet, devnet, testnet): the airdrop's signature.
pub fn airdrop(url: &str, address: &str, sol: f64) -> Result<String, String> {
    let r = call(
        url,
        "requestAirdrop",
        json!([address, (sol * LAMPORTS) as u64]),
    )?;
    r.as_str()
        .map(str::to_string)
        .ok_or_else(|| "no signature came back".into())
}

/// Look up what was typed: a transaction (88-ish characters of base58,
/// 64 bytes) or an account (32 bytes).
pub fn look_up(url: &str, what: &str) -> Result<(bool, Value), String> {
    let w = what.trim();
    let bytes = super::keys::unbase58(w)
        .ok_or("Not base58: give an address or a transaction's signature")?;
    match bytes.len() {
        64 => Ok((
            true,
            transaction(url, w)?.ok_or("No such transaction on this cluster")?,
        )),
        32 => Ok((
            false,
            account(url, w)?.ok_or("No such account on this cluster")?,
        )),
        _ => Err("Not an address (32 bytes) or a signature (64 bytes)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A fake RPC node: answers by method.
    fn node() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = c.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let t = String::from_utf8_lossy(&buf);
                    if let Some(h) = t.find("\r\n\r\n") {
                        let len: usize = t[..h]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse().unwrap())
                            })
                            .unwrap_or(0);
                        if buf.len() >= h + 4 + len {
                            break;
                        }
                    }
                }
                let t = String::from_utf8_lossy(&buf).to_string();
                let body: Value =
                    serde_json::from_str(&t[t.find("\r\n\r\n").unwrap() + 4..]).unwrap();
                let result = match body["method"].as_str().unwrap() {
                    "getBalance" => json!({ "value": 2_500_000_000u64 }),
                    "getAccountInfo" => {
                        json!({ "value": { "executable": true, "lamports": 1, "owner": "BPFLoaderUpgradeab1e11111111111111111111111" } })
                    }
                    "requestAirdrop" => json!("5sig"),
                    "getTransaction" => Value::Null,
                    _ => json!(null),
                };
                let out = json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string();
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                    out.len()
                );
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn calls() {
        let url = node();
        assert_eq!(
            balance(&url, "11111111111111111111111111111111").unwrap(),
            2.5
        );
        assert!(deployed(&url, "11111111111111111111111111111111").unwrap());
        assert_eq!(
            airdrop(&url, "11111111111111111111111111111111", 1.0).unwrap(),
            "5sig"
        );
        let (tx, v) = look_up(&url, "11111111111111111111111111111111").unwrap();
        assert!(!tx && v["executable"] == true);
        let sig = super::super::keys::base58(&[9u8; 64]);
        assert_eq!(
            look_up(&url, &sig).unwrap_err(),
            "No such transaction on this cluster"
        );
    }

    #[test]
    fn clusters_and_links() {
        let mut all = known();
        all.extend(custom("staging = https://rpc.example.org\nbad line\n"));
        assert_eq!(
            cluster("mainnet-beta", &all).unwrap().url,
            "https://api.mainnet-beta.solana.com"
        );
        assert_eq!(
            cluster("staging", &all).unwrap().url,
            "https://rpc.example.org"
        );
        assert_eq!(cluster("http://x:1", &all).unwrap().url, "http://x:1");
        assert!(cluster("moon", &all).is_none());
        let dev = cluster("devnet", &all).unwrap();
        assert_eq!(
            explorer_url(&dev, "abc", true),
            "https://explorer.solana.com/tx/abc?cluster=devnet"
        );
        let local = cluster("localnet", &all).unwrap();
        assert_eq!(
            explorer_url(&local, "abc", false),
            "https://explorer.solana.com/address/abc?cluster=custom&customUrl=http%3A%2F%2F127.0.0.1%3A8899"
        );
        assert!(!can_airdrop(&cluster("mainnet", &all).unwrap()));
    }
}
