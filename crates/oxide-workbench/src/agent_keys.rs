//! Agents' API keys (S21), kept in the system's keychain (`keyring`, as
//! GitHub's tokens are), read once a run; tests keep them in memory.

use std::collections::HashMap;
use std::sync::Mutex;

const SERVICE: &str = "OxIDE Agents";

static CACHE: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

/// Keep agent `id`'s key.
pub fn save(id: &str, key: &str) -> Result<(), String> {
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_default()
            .insert(id.into(), Some(key.into()));
    }
    if cfg!(test) {
        return Ok(());
    }
    keyring::Entry::new(SERVICE, id)
        .and_then(|e| e.set_password(key))
        .map_err(|e| e.to_string())
}

/// Agent `id`'s key, if one is kept.
pub fn load(id: &str) -> Option<String> {
    if let Some(v) = CACHE.lock().ok()?.as_ref()?.get(id) {
        return v.clone();
    }
    let v = if cfg!(test) {
        None
    } else {
        keyring::Entry::new(SERVICE, id)
            .and_then(|e| e.get_password())
            .ok()
    };
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_default().insert(id.into(), v.clone());
    }
    v
}
