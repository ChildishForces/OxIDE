//! The crypto API's Rust side (http-client-crypto-api-reference): hashes
//! and HMAC (MD5, SHA-1, SHA-2, SHA-3), RSA (RSASSA-PKCS1-v1_5, RSA-PSS,
//! RSA-OAEP) and ECDSA (P-256, P-384, P-521) with keys as PKCS #8 and SPKI
//! DER, JWK and PEM conversions. RustCrypto's pure-Rust crates; keys are
//! made with the component's randomness (WASI's).

use base64::Engine as _;
use hmac::{Mac, digest::KeyInit};
use rand_core::OsRng;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BigUint, Oaep, RsaPrivateKey, RsaPublicKey};
use serde_json::{Value, json};
use sha2::Digest as _;

type R<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// `alg`'s digest of `data`: `MD5`, `SHA-1`, `SHA-224`, `SHA-256`,
/// `SHA-384`, `SHA-512`, `SHA3-224`… (dashes and case don't matter).
pub fn digest(alg: &str, data: &[u8]) -> R<Vec<u8>> {
    Ok(match norm(alg).as_str() {
        "MD5" => md5::Md5::digest(data).to_vec(),
        "SHA1" => sha1::Sha1::digest(data).to_vec(),
        "SHA224" => sha2::Sha224::digest(data).to_vec(),
        "SHA256" => sha2::Sha256::digest(data).to_vec(),
        "SHA384" => sha2::Sha384::digest(data).to_vec(),
        "SHA512" => sha2::Sha512::digest(data).to_vec(),
        "SHA3224" => sha3::Sha3_224::digest(data).to_vec(),
        "SHA3256" => sha3::Sha3_256::digest(data).to_vec(),
        "SHA3384" => sha3::Sha3_384::digest(data).to_vec(),
        "SHA3512" => sha3::Sha3_512::digest(data).to_vec(),
        other => return Err(format!("Unknown hash algorithm {other}")),
    })
}

fn norm(alg: &str) -> String {
    alg.to_ascii_uppercase().replace(['-', '_'], "")
}

macro_rules! mac {
    ($h:ty, $key:expr, $data:expr) => {{
        let mut m = <hmac::Hmac<$h> as KeyInit>::new_from_slice($key).map_err(err)?;
        m.update($data);
        m.finalize().into_bytes().to_vec()
    }};
}

/// HMAC with `alg`'s hash.
pub fn hmac(alg: &str, key: &[u8], data: &[u8]) -> R<Vec<u8>> {
    Ok(match norm(alg).as_str() {
        "MD5" => mac!(md5::Md5, key, data),
        "SHA1" => mac!(sha1::Sha1, key, data),
        "SHA224" => mac!(sha2::Sha224, key, data),
        "SHA256" => mac!(sha2::Sha256, key, data),
        "SHA384" => mac!(sha2::Sha384, key, data),
        "SHA512" => mac!(sha2::Sha512, key, data),
        "SHA3224" => mac!(sha3::Sha3_224, key, data),
        "SHA3256" => mac!(sha3::Sha3_256, key, data),
        "SHA3384" => mac!(sha3::Sha3_384, key, data),
        "SHA3512" => mac!(sha3::Sha3_512, key, data),
        other => return Err(format!("Unknown HMAC hash {other}")),
    })
}

pub fn random(n: usize) -> R<Vec<u8>> {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).map_err(err)?;
    Ok(b)
}

/// A key pair: PKCS #8 and SPKI DER.
pub fn generate(alg: &Value) -> R<(Vec<u8>, Vec<u8>)> {
    let name = alg["name"].as_str().unwrap_or("").to_ascii_uppercase();
    if name == "ECDSA" || name == "ECDH" {
        return ec_generate(alg["namedCurve"].as_str().unwrap_or("P-256"));
    }
    let bits = alg["modulusLength"].as_u64().unwrap_or(2048) as usize;
    let e = match &alg["publicExponent"] {
        Value::Array(a) => BigUint::from_bytes_be(
            &a.iter()
                .filter_map(|b| b.as_u64())
                .map(|b| b as u8)
                .collect::<Vec<_>>(),
        ),
        _ => BigUint::from(65537u32),
    };
    let key = RsaPrivateKey::new_with_exp(&mut OsRng, bits, &e).map_err(err)?;
    let private = key.to_pkcs8_der().map_err(err)?.as_bytes().to_vec();
    let public = key
        .to_public_key()
        .to_public_key_der()
        .map_err(err)?
        .as_bytes()
        .to_vec();
    Ok((private, public))
}

fn ec_generate(curve: &str) -> R<(Vec<u8>, Vec<u8>)> {
    macro_rules! keypair {
        ($c:ident) => {{
            let sk = $c::SecretKey::random(&mut OsRng);
            let private = sk.to_pkcs8_der().map_err(err)?.as_bytes().to_vec();
            let public = sk
                .public_key()
                .to_public_key_der()
                .map_err(err)?
                .as_bytes()
                .to_vec();
            (private, public)
        }};
    }
    Ok(match curve {
        "P-256" => keypair!(p256),
        "P-384" => keypair!(p384),
        "P-521" => keypair!(p521),
        c => return Err(format!("Unknown curve {c}")),
    })
}

macro_rules! with_hash {
    ($hash:expr, $H:ident, $body:expr) => {
        match norm($hash).as_str() {
            "SHA1" => {
                type $H = sha1::Sha1;
                $body
            }
            "SHA256" => {
                type $H = sha2::Sha256;
                $body
            }
            "SHA384" => {
                type $H = sha2::Sha384;
                $body
            }
            "SHA512" => {
                type $H = sha2::Sha512;
                $body
            }
            other => Err(format!("Unknown hash {other}")),
        }
    };
}

/// The hash an algorithm names (`{name, hash: "SHA-256"}` or
/// `{hash: {name: …}}`), else the key's.
fn hash_of(alg: &Value, key_alg: &Value) -> String {
    let h = |v: &Value| -> Option<String> {
        match &v["hash"] {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => o.get("name").and_then(|n| n.as_str()).map(str::to_string),
            _ => None,
        }
    };
    h(alg)
        .or_else(|| h(key_alg))
        .unwrap_or_else(|| "SHA-256".into())
}

/// Sign `data` with a private key (PKCS #8 DER): RSASSA-PKCS1-v1_5,
/// RSA-PSS (`saltLength`), ECDSA (`r || s`, as WebCrypto gives it).
pub fn sign(alg: &Value, key_alg: &Value, pkcs8: &[u8], data: &[u8]) -> R<Vec<u8>> {
    use rsa::signature::{RandomizedSigner, SignatureEncoding, Signer};
    let name = alg["name"].as_str().unwrap_or("").to_ascii_uppercase();
    let hash = hash_of(alg, key_alg);
    match name.as_str() {
        "RSASSA-PKCS1-V1_5" => {
            let key = RsaPrivateKey::from_pkcs8_der(pkcs8).map_err(err)?;
            with_hash!(&hash, H, {
                let s = rsa::pkcs1v15::SigningKey::<H>::new(key);
                Ok(s.try_sign(data).map_err(err)?.to_vec())
            })
        }
        "RSA-PSS" => {
            let key = RsaPrivateKey::from_pkcs8_der(pkcs8).map_err(err)?;
            let salt = alg["saltLength"].as_u64().unwrap_or(32) as usize;
            with_hash!(&hash, H, {
                let s = rsa::pss::SigningKey::<H>::new_with_salt_len(key, salt);
                Ok(s.try_sign_with_rng(&mut OsRng, data).map_err(err)?.to_vec())
            })
        }
        "ECDSA" => {
            let h = prehash(&hash, data, key_alg)?;
            let curve = key_alg["namedCurve"].as_str().unwrap_or("P-256");
            macro_rules! ec {
                ($c:ident) => {{
                    use $c::ecdsa::signature::hazmat::PrehashSigner;
                    let sk = $c::ecdsa::SigningKey::from_pkcs8_der(pkcs8).map_err(err)?;
                    let sig: $c::ecdsa::Signature = sk.sign_prehash(&h).map_err(err)?;
                    Ok(sig.to_bytes().to_vec())
                }};
            }
            match curve {
                "P-256" => ec!(p256),
                "P-384" => ec!(p384),
                "P-521" => {
                    use p521::ecdsa::signature::hazmat::PrehashSigner;
                    let sk = p521::SecretKey::from_pkcs8_der(pkcs8).map_err(err)?;
                    let sk = p521::ecdsa::SigningKey::from_bytes(&sk.to_bytes()).map_err(err)?;
                    let sig: p521::ecdsa::Signature = sk.sign_prehash(&h).map_err(err)?;
                    Ok(sig.to_bytes().to_vec())
                }
                c => Err(format!("Unknown curve {c}")),
            }
        }
        other => {
            let _ =
                <rsa::pkcs1v15::SigningKey<sha2::Sha256> as Signer<rsa::pkcs1v15::Signature>>::sign;
            Err(format!("Can't sign with {other}"))
        }
    }
}

/// Check a signature with a public key (SPKI DER).
pub fn verify(alg: &Value, key_alg: &Value, spki: &[u8], sig: &[u8], data: &[u8]) -> R<bool> {
    use rsa::signature::Verifier;
    let name = alg["name"].as_str().unwrap_or("").to_ascii_uppercase();
    let hash = hash_of(alg, key_alg);
    match name.as_str() {
        "RSASSA-PKCS1-V1_5" => {
            let key = RsaPublicKey::from_public_key_der(spki).map_err(err)?;
            let Ok(sig) = rsa::pkcs1v15::Signature::try_from(sig) else {
                return Ok(false);
            };
            with_hash!(&hash, H, {
                Ok(rsa::pkcs1v15::VerifyingKey::<H>::new(key)
                    .verify(data, &sig)
                    .is_ok())
            })
        }
        "RSA-PSS" => {
            let key = RsaPublicKey::from_public_key_der(spki).map_err(err)?;
            let Ok(sig) = rsa::pss::Signature::try_from(sig) else {
                return Ok(false);
            };
            let salt = alg["saltLength"].as_u64().unwrap_or(32) as usize;
            with_hash!(&hash, H, {
                let _ = salt;
                Ok(rsa::pss::VerifyingKey::<H>::new(key)
                    .verify(data, &sig)
                    .is_ok())
            })
        }
        "ECDSA" => {
            let h = prehash(&hash, data, key_alg)?;
            let curve = key_alg["namedCurve"].as_str().unwrap_or("P-256");
            macro_rules! ec {
                ($c:ident) => {{
                    use $c::ecdsa::signature::hazmat::PrehashVerifier;
                    let vk = $c::ecdsa::VerifyingKey::from_public_key_der(spki).map_err(err)?;
                    let Ok(sig) = $c::ecdsa::Signature::from_slice(sig) else {
                        return Ok(false);
                    };
                    Ok(vk.verify_prehash(&h, &sig).is_ok())
                }};
            }
            match curve {
                "P-256" => ec!(p256),
                "P-384" => ec!(p384),
                "P-521" => {
                    use p521::ecdsa::signature::hazmat::PrehashVerifier;
                    let pk = p521::PublicKey::from_public_key_der(spki).map_err(err)?;
                    let vk =
                        p521::ecdsa::VerifyingKey::from_affine(*pk.as_affine()).map_err(err)?;
                    let Ok(sig) = p521::ecdsa::Signature::from_slice(sig) else {
                        return Ok(false);
                    };
                    Ok(vk.verify_prehash(&h, &sig).is_ok())
                }
                c => Err(format!("Unknown curve {c}")),
            }
        }
        other => Err(format!("Can't verify with {other}")),
    }
}

/// The digest ECDSA signs: a hash shorter than half the curve's field
/// (SHA-256 on P-521, as WebCrypto allows) padded with zeros in front,
/// which keeps its value as an integer.
fn prehash(hash: &str, data: &[u8], key_alg: &Value) -> R<Vec<u8>> {
    let h = digest(hash, data)?;
    let half = match key_alg["namedCurve"].as_str() {
        Some("P-384") => 24,
        Some("P-521") => 33,
        _ => 16,
    };
    if h.len() >= half {
        return Ok(h);
    }
    let mut padded = vec![0u8; half - h.len()];
    padded.extend_from_slice(&h);
    Ok(padded)
}

fn oaep(hash: &str, label: Option<String>) -> R<Oaep> {
    let mut o = match norm(hash).as_str() {
        "SHA1" => Oaep::new::<sha1::Sha1>(),
        "SHA256" => Oaep::new::<sha2::Sha256>(),
        "SHA384" => Oaep::new::<sha2::Sha384>(),
        "SHA512" => Oaep::new::<sha2::Sha512>(),
        other => return Err(format!("Unknown hash {other}")),
    };
    o.label = label;
    Ok(o)
}

fn label(alg: &Value) -> Option<String> {
    alg["label"].as_str().map(str::to_string)
}

/// RSA-OAEP.
pub fn encrypt(alg: &Value, key_alg: &Value, spki: &[u8], data: &[u8]) -> R<Vec<u8>> {
    let key = RsaPublicKey::from_public_key_der(spki).map_err(err)?;
    key.encrypt(&mut OsRng, oaep(&hash_of(alg, key_alg), label(alg))?, data)
        .map_err(err)
}

pub fn decrypt(alg: &Value, key_alg: &Value, pkcs8: &[u8], data: &[u8]) -> R<Vec<u8>> {
    let key = RsaPrivateKey::from_pkcs8_der(pkcs8).map_err(err)?;
    key.decrypt(oaep(&hash_of(alg, key_alg), label(alg))?, data)
        .map_err(err)
}

fn b64u(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

fn unb64u(s: &str) -> R<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .map_err(err)
}

/// A JWK as DER: `("pkcs8" | "spki", der)`.
pub fn jwk_to_der(jwk: &Value) -> R<(&'static str, Vec<u8>)> {
    let text = jwk.to_string();
    let field = |k: &str| -> R<BigUint> {
        Ok(BigUint::from_bytes_be(&unb64u(
            jwk[k].as_str().ok_or(format!("The JWK has no {k}"))?,
        )?))
    };
    match jwk["kty"].as_str() {
        Some("RSA") => {
            let (n, e) = (field("n")?, field("e")?);
            if jwk.get("d").is_some() {
                let d = field("d")?;
                let primes = match (jwk.get("p"), jwk.get("q")) {
                    (Some(_), Some(_)) => vec![field("p")?, field("q")?],
                    _ => Vec::new(),
                };
                let key = if primes.is_empty() {
                    RsaPrivateKey::from_components(n, e, d, Vec::new())
                } else {
                    RsaPrivateKey::from_components(n, e, d, primes)
                }
                .map_err(err)?;
                Ok((
                    "pkcs8",
                    key.to_pkcs8_der().map_err(err)?.as_bytes().to_vec(),
                ))
            } else {
                let key = RsaPublicKey::new(n, e).map_err(err)?;
                Ok((
                    "spki",
                    key.to_public_key_der().map_err(err)?.as_bytes().to_vec(),
                ))
            }
        }
        Some("EC") => {
            let private = jwk.get("d").is_some();
            macro_rules! ec {
                ($c:ident) => {{
                    if private {
                        let k = $c::SecretKey::from_jwk_str(&text).map_err(err)?;
                        Ok(("pkcs8", k.to_pkcs8_der().map_err(err)?.as_bytes().to_vec()))
                    } else {
                        let k = $c::PublicKey::from_jwk_str(&text).map_err(err)?;
                        Ok((
                            "spki",
                            k.to_public_key_der().map_err(err)?.as_bytes().to_vec(),
                        ))
                    }
                }};
            }
            match jwk["crv"].as_str() {
                Some("P-256") => ec!(p256),
                Some("P-384") => ec!(p384),
                Some("P-521") => ec!(p521),
                c => Err(format!("Unknown curve {c:?}")),
            }
        }
        k => Err(format!("Unknown JWK key type {k:?}")),
    }
}

/// DER as a JWK.
pub fn der_to_jwk(kind: &str, der: &[u8], key_alg: &Value) -> R<Value> {
    let name = key_alg["name"].as_str().unwrap_or("").to_ascii_uppercase();
    if name.starts_with("EC") {
        let curve = key_alg["namedCurve"].as_str().unwrap_or("P-256");
        macro_rules! ec {
            ($c:ident) => {{
                let s = if kind == "pkcs8" {
                    $c::SecretKey::from_pkcs8_der(der)
                        .map_err(err)?
                        .to_jwk_string()
                        .to_string()
                } else {
                    $c::PublicKey::from_public_key_der(der)
                        .map_err(err)?
                        .to_jwk_string()
                };
                serde_json::from_str(&s).map_err(err)
            }};
        }
        return match curve {
            "P-256" => ec!(p256),
            "P-384" => ec!(p384),
            "P-521" => ec!(p521),
            c => Err(format!("Unknown curve {c}")),
        };
    }
    if kind == "pkcs8" {
        let k = RsaPrivateKey::from_pkcs8_der(der).map_err(err)?;
        let p = k.primes();
        let mut j = json!({
            "kty": "RSA",
            "n": b64u(&k.n().to_bytes_be()),
            "e": b64u(&k.e().to_bytes_be()),
            "d": b64u(&k.d().to_bytes_be()),
        });
        if p.len() >= 2 {
            j["p"] = json!(b64u(&p[0].to_bytes_be()));
            j["q"] = json!(b64u(&p[1].to_bytes_be()));
            if let (Some(dp), Some(dq)) = (k.dp(), k.dq()) {
                j["dp"] = json!(b64u(&dp.to_bytes_be()));
                j["dq"] = json!(b64u(&dq.to_bytes_be()));
            }
            if let Some(qi) = k.crt_coefficient() {
                j["qi"] = json!(b64u(&qi.to_bytes_be()));
            }
        }
        Ok(j)
    } else {
        let k = RsaPublicKey::from_public_key_der(der).map_err(err)?;
        Ok(json!({"kty": "RSA", "n": b64u(&k.n().to_bytes_be()), "e": b64u(&k.e().to_bytes_be())}))
    }
}

/// A PEM's label and DER (`-----BEGIN PRIVATE KEY-----`…); PKCS #1 RSA
/// keys (`RSA PRIVATE KEY`, `RSA PUBLIC KEY`) and SEC 1 EC keys come back
/// as PKCS #8 or SPKI.
pub fn pem_to_der(pem: &str) -> R<(&'static str, Vec<u8>)> {
    let label = pem
        .lines()
        .find_map(|l| l.trim().strip_prefix("-----BEGIN ")?.strip_suffix("-----"))
        .ok_or("Not a PEM")?
        .to_string();
    let body: String = pem
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("-----") && !l.contains(':'))
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(body)
        .map_err(err)?;
    match label.as_str() {
        "PRIVATE KEY" => Ok(("pkcs8", der)),
        "PUBLIC KEY" => Ok(("spki", der)),
        "RSA PRIVATE KEY" => {
            use rsa::pkcs1::DecodeRsaPrivateKey;
            let k = RsaPrivateKey::from_pkcs1_der(&der).map_err(err)?;
            Ok(("pkcs8", k.to_pkcs8_der().map_err(err)?.as_bytes().to_vec()))
        }
        "RSA PUBLIC KEY" => {
            use rsa::pkcs1::DecodeRsaPublicKey;
            let k = RsaPublicKey::from_pkcs1_der(&der).map_err(err)?;
            Ok((
                "spki",
                k.to_public_key_der().map_err(err)?.as_bytes().to_vec(),
            ))
        }
        "EC PRIVATE KEY" => {
            for f in [
                |d: &[u8]| {
                    p256::SecretKey::from_sec1_der(d)
                        .ok()
                        .and_then(|k| k.to_pkcs8_der().ok())
                        .map(|d| d.as_bytes().to_vec())
                },
                |d: &[u8]| {
                    p384::SecretKey::from_sec1_der(d)
                        .ok()
                        .and_then(|k| k.to_pkcs8_der().ok())
                        .map(|d| d.as_bytes().to_vec())
                },
                |d: &[u8]| {
                    p521::SecretKey::from_sec1_der(d)
                        .ok()
                        .and_then(|k| k.to_pkcs8_der().ok())
                        .map(|d| d.as_bytes().to_vec())
                },
            ] {
                if let Some(d) = f(&der) {
                    return Ok(("pkcs8", d));
                }
            }
            Err("An EC key on a curve that isn't P-256, P-384 or P-521".into())
        }
        l => Err(format!("Unknown PEM {l}")),
    }
}

pub fn der_to_pem(kind: &str, der: &[u8]) -> String {
    let label = if kind == "pkcs8" {
        "PRIVATE KEY"
    } else {
        "PUBLIC KEY"
    };
    let b = base64::engine::general_purpose::STANDARD.encode(der);
    let mut s = format!("-----BEGIN {label}-----\n");
    for chunk in b.as_bytes().chunks(64) {
        s.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        s.push('\n');
    }
    s.push_str(&format!("-----END {label}-----\n"));
    s
}

/// What a DER key is: its algorithm (`{name: "RSA"}` or `{name: "EC",
/// namedCurve}`).
pub fn key_kind(kind: &str, der: &[u8]) -> Value {
    let curve = |pub_: bool| -> Option<&'static str> {
        if pub_ {
            if p256::PublicKey::from_public_key_der(der).is_ok() {
                return Some("P-256");
            }
            if p384::PublicKey::from_public_key_der(der).is_ok() {
                return Some("P-384");
            }
            if p521::PublicKey::from_public_key_der(der).is_ok() {
                return Some("P-521");
            }
        } else {
            if p256::SecretKey::from_pkcs8_der(der).is_ok() {
                return Some("P-256");
            }
            if p384::SecretKey::from_pkcs8_der(der).is_ok() {
                return Some("P-384");
            }
            if p521::SecretKey::from_pkcs8_der(der).is_ok() {
                return Some("P-521");
            }
        }
        None
    };
    match curve(kind == "spki") {
        Some(c) => json!({"name": "EC", "namedCurve": c}),
        None => json!({"name": "RSA"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_macs() {
        let hex = |b: Vec<u8>| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(
            hex(digest("SHA-256", b"abc").unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(digest("md5", b"").unwrap()),
            "d41d8cd98f00b204e9800998ecf8427e"
        );
        assert_eq!(
            hex(digest("sha3-256", b"").unwrap()),
            "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a"
        );
        // RFC 4231 test case 2.
        assert_eq!(
            hex(hmac("SHA-256", b"Jefe", b"what do ya want for nothing?").unwrap()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn rsa_and_ec_round_trips() {
        let alg = json!({"name": "RSASSA-PKCS1-v1_5", "modulusLength": 1024, "hash": "SHA-256"});
        let (private, public) = generate(&alg).unwrap();
        let sig = sign(&alg, &alg, &private, b"msg").unwrap();
        assert!(verify(&alg, &alg, &public, &sig, b"msg").unwrap());
        assert!(!verify(&alg, &alg, &public, &sig, b"other").unwrap());
        let pss = json!({"name": "RSA-PSS", "saltLength": 32, "hash": "SHA-256"});
        let sig = sign(&pss, &pss, &private, b"msg").unwrap();
        assert!(verify(&pss, &pss, &public, &sig, b"msg").unwrap());
        let oaep = json!({"name": "RSA-OAEP", "hash": "SHA-256"});
        let c = encrypt(&oaep, &oaep, &public, b"secret").unwrap();
        assert_eq!(decrypt(&oaep, &oaep, &private, &c).unwrap(), b"secret");
        let jwk = der_to_jwk("pkcs8", &private, &alg).unwrap();
        assert_eq!(jwk_to_der(&jwk).unwrap().1, private);
        for curve in ["P-256", "P-384", "P-521"] {
            let ec = json!({"name": "ECDSA", "namedCurve": curve, "hash": "SHA-256"});
            let (private, public) = generate(&ec).unwrap();
            let sig = sign(&ec, &ec, &private, b"msg").unwrap();
            assert!(verify(&ec, &ec, &public, &sig, b"msg").unwrap(), "{curve}");
            let jwk = der_to_jwk("spki", &public, &ec).unwrap();
            assert_eq!(jwk_to_der(&jwk).unwrap().1, public, "{curve}");
            assert_eq!(key_kind("spki", &public)["namedCurve"], curve);
        }
        let pem = der_to_pem("spki", &public);
        assert_eq!(pem_to_der(&pem).unwrap(), ("spki", public));
    }
}
