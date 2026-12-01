//! What the prelude asks of Rust, on a hidden `__oxide` object: events
//! out, where code is, JSONPath, markup, XPath, Base64 and cryptography.
//! Arguments and answers are strings (JSON or hex) to keep the boundary
//! plain.

use base64::Engine as _;
use boa_engine::object::ObjectInitializer;
use boa_engine::property::Attribute;
use boa_engine::{Context, JsError, JsResult, JsString, JsValue, NativeFunction, js_string};
use serde_json::{Value, json};

fn arg(args: &[JsValue], i: usize, cx: &mut Context) -> JsResult<String> {
    Ok(args
        .get(i)
        .cloned()
        .unwrap_or_default()
        .to_string(cx)?
        .to_std_string_escaped())
}

fn json_arg(args: &[JsValue], i: usize, cx: &mut Context) -> JsResult<Value> {
    serde_json::from_str(&arg(args, i, cx)?).map_err(|e| throw(&e.to_string()))
}

fn throw(msg: &str) -> JsError {
    JsError::from_opaque(JsString::from(msg).into())
}

fn s(v: impl Into<String>) -> JsValue {
    JsString::from(v.into()).into()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> JsResult<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return Err(throw("odd hex"));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| throw("bad hex")))
        .collect()
}

fn hex_arg(args: &[JsValue], i: usize, cx: &mut Context) -> JsResult<Vec<u8>> {
    unhex(&arg(args, i, cx)?)
}

fn emit(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    crate::engine::emit(json_arg(args, 0, cx)?);
    Ok(JsValue::undefined())
}

/// `[path, line]` of the innermost user code, or `null`.
fn caller(_: &JsValue, _: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let v = match crate::engine::caller(cx) {
        Some((p, l)) => json!([p, l]),
        None => Value::Null,
    };
    Ok(s(v.to_string()))
}

/// An error value's message and place: `{"message", "path", "line"}`.
fn describe(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let e = JsError::from_opaque(args.first().cloned().unwrap_or_default());
    let (message, place) = crate::engine::describe(&e, cx);
    Ok(s(json!({
        "message": message,
        "path": place.as_ref().map(|p| p.0.clone()),
        "line": place.map(|p| p.1),
    })
    .to_string()))
}

fn json_path(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let doc = json_arg(args, 0, cx)?;
    let path = arg(args, 1, cx)?;
    match crate::jsonpath::eval(&doc, &path) {
        Ok(Some(v)) => Ok(s(v.to_string())),
        Ok(None) => Ok(JsValue::undefined()),
        Err(e) => Err(throw(&e)),
    }
}

fn parse_markup(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let text = arg(args, 0, cx)?;
    let html = args.get(1).is_some_and(JsValue::to_boolean);
    Ok(s(crate::markup::parse(&text, html).to_string()))
}

fn xpath(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let xml = arg(args, 0, cx)?;
    let expr = arg(args, 1, cx)?;
    crate::markup::xpath(&xml, &expr)
        .map(|v| s(v.to_string()))
        .map_err(|e| throw(&e))
}

fn b64_encode(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let b = hex_arg(args, 0, cx)?;
    let url = args.get(1).is_some_and(JsValue::to_boolean);
    Ok(s(if url {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
    } else {
        base64::engine::general_purpose::STANDARD.encode(b)
    }))
}

/// Standard or URL-safe, padded or not; spaces ignored.
fn b64_decode(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let t: String = arg(args, 0, cx)?
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    let t = t.trim_end_matches('=');
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(t)
        .map(|b| s(hex(&b)))
        .map_err(|e| throw(&format!("The string isn't Base64: {e}")))
}

fn digest(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let alg = arg(args, 0, cx)?;
    let data = hex_arg(args, 1, cx)?;
    crate::crypto::digest(&alg, &data)
        .map(|b| s(hex(&b)))
        .map_err(|e| throw(&e))
}

fn hmac(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let alg = arg(args, 0, cx)?;
    let key = hex_arg(args, 1, cx)?;
    let data = hex_arg(args, 2, cx)?;
    crate::crypto::hmac(&alg, &key, &data)
        .map(|b| s(hex(&b)))
        .map_err(|e| throw(&e))
}

fn random(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let n = args.first().cloned().unwrap_or_default().to_u32(cx)? as usize;
    if n > 1 << 16 {
        return Err(throw("At most 65536 random bytes at a time"));
    }
    crate::crypto::random(n)
        .map(|b| s(hex(&b)))
        .map_err(|e| throw(&e))
}

/// `(alg)` → `{"private": hex, "public": hex}`.
fn generate(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let alg = json_arg(args, 0, cx)?;
    let (private, public) = crate::crypto::generate(&alg).map_err(|e| throw(&e))?;
    Ok(s(
        json!({"private": hex(&private), "public": hex(&public)}).to_string()
    ))
}

/// `(alg, keyAlg, pkcs8Hex, dataHex)` → signature hex.
fn sign(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let (alg, key_alg) = (json_arg(args, 0, cx)?, json_arg(args, 1, cx)?);
    let (key, data) = (hex_arg(args, 2, cx)?, hex_arg(args, 3, cx)?);
    crate::crypto::sign(&alg, &key_alg, &key, &data)
        .map(|b| s(hex(&b)))
        .map_err(|e| throw(&e))
}

/// `(alg, keyAlg, spkiHex, sigHex, dataHex)` → bool.
fn verify(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let (alg, key_alg) = (json_arg(args, 0, cx)?, json_arg(args, 1, cx)?);
    let (key, sig, data) = (
        hex_arg(args, 2, cx)?,
        hex_arg(args, 3, cx)?,
        hex_arg(args, 4, cx)?,
    );
    crate::crypto::verify(&alg, &key_alg, &key, &sig, &data)
        .map(JsValue::from)
        .map_err(|e| throw(&e))
}

fn encrypt(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let (alg, key_alg) = (json_arg(args, 0, cx)?, json_arg(args, 1, cx)?);
    let (key, data) = (hex_arg(args, 2, cx)?, hex_arg(args, 3, cx)?);
    crate::crypto::encrypt(&alg, &key_alg, &key, &data)
        .map(|b| s(hex(&b)))
        .map_err(|e| throw(&e))
}

fn decrypt(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let (alg, key_alg) = (json_arg(args, 0, cx)?, json_arg(args, 1, cx)?);
    let (key, data) = (hex_arg(args, 2, cx)?, hex_arg(args, 3, cx)?);
    crate::crypto::decrypt(&alg, &key_alg, &key, &data)
        .map(|b| s(hex(&b)))
        .map_err(|e| throw(&e))
}

/// `(jwkJson)` → `{"kind", "der"}`.
fn jwk_to_der(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let jwk = json_arg(args, 0, cx)?;
    let (kind, der) = crate::crypto::jwk_to_der(&jwk).map_err(|e| throw(&e))?;
    Ok(s(json!({"kind": kind, "der": hex(&der)}).to_string()))
}

/// `(kind, derHex, keyAlg)` → JWK JSON.
fn der_to_jwk(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let kind = arg(args, 0, cx)?;
    let der = hex_arg(args, 1, cx)?;
    let key_alg = json_arg(args, 2, cx)?;
    crate::crypto::der_to_jwk(&kind, &der, &key_alg)
        .map(|v| s(v.to_string()))
        .map_err(|e| throw(&e))
}

/// `(pem)` → `{"kind", "der", "alg"}`.
fn pem_to_der(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let pem = arg(args, 0, cx)?;
    let (kind, der) = crate::crypto::pem_to_der(&pem).map_err(|e| throw(&e))?;
    let alg = crate::crypto::key_kind(kind, &der);
    Ok(s(
        json!({"kind": kind, "der": hex(&der), "alg": alg}).to_string()
    ))
}

fn der_to_pem(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let kind = arg(args, 0, cx)?;
    let der = hex_arg(args, 1, cx)?;
    Ok(s(crate::crypto::der_to_pem(&kind, &der)))
}

/// `(kind, derHex)` → the key's algorithm (`{"name": "RSA"}` or EC's).
fn key_kind(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    let kind = arg(args, 0, cx)?;
    let der = hex_arg(args, 1, cx)?;
    Ok(s(crate::crypto::key_kind(&kind, &der).to_string()))
}

pub fn register(cx: &mut Context) -> JsResult<()> {
    type F = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;
    let fns: &[(&str, F, usize)] = &[
        ("emit", emit, 1),
        ("caller", caller, 0),
        ("describe", describe, 1),
        ("jsonPath", json_path, 2),
        ("parseMarkup", parse_markup, 2),
        ("xpath", xpath, 2),
        ("b64encode", b64_encode, 2),
        ("b64decode", b64_decode, 1),
        ("digest", digest, 2),
        ("hmac", hmac, 3),
        ("random", random, 1),
        ("generate", generate, 1),
        ("sign", sign, 4),
        ("verify", verify, 5),
        ("encrypt", encrypt, 4),
        ("decrypt", decrypt, 4),
        ("jwkToDer", jwk_to_der, 1),
        ("derToJwk", der_to_jwk, 3),
        ("pemToDer", pem_to_der, 1),
        ("derToPem", der_to_pem, 2),
        ("keyKind", key_kind, 2),
    ];
    let mut o = ObjectInitializer::new(cx);
    for (name, f, len) in fns {
        o.function(NativeFunction::from_fn_ptr(*f), JsString::from(*name), *len);
    }
    let o = o.build();
    cx.register_global_property(js_string!("__oxide"), o, Attribute::all())?;
    Ok(())
}
