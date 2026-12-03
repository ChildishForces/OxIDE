//! Whisper's tokens from its `tokenizer.json`: GPT-2's byte-level BPE,
//! read only to decode (the model's tokens to text) and to find the
//! special tokens' ids. Encoding isn't needed: a transcription starts from
//! special tokens alone.

use std::collections::HashMap;

pub struct Tokens {
    /// Each id's bytes (`None`: a special token).
    bytes: Vec<Option<Vec<u8>>>,
    specials: HashMap<String, u32>,
}

/// GPT-2's map from the characters a byte-level vocabulary is written
/// in back to the bytes they stand for.
fn char_to_byte() -> HashMap<char, u8> {
    let mut bs: Vec<u32> = (b'!' as u32..=b'~' as u32)
        .chain(0xA1..=0xAC)
        .chain(0xAE..=0xFF)
        .collect();
    let mut cs = bs.clone();
    let mut n = 0;
    for b in 0..256u32 {
        if !bs.contains(&b) {
            bs.push(b);
            cs.push(256 + n);
            n += 1;
        }
    }
    bs.iter()
        .zip(cs)
        .filter_map(|(b, c)| Some((char::from_u32(c)?, *b as u8)))
        .collect()
}

impl Tokens {
    pub fn from_json(text: &str) -> Result<Tokens, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("tokenizer.json: {e}"))?;
        let vocab = v["model"]["vocab"]
            .as_object()
            .ok_or("tokenizer.json: no vocabulary")?;
        let map = char_to_byte();
        let mut bytes: Vec<Option<Vec<u8>>> = Vec::new();
        for (tok, id) in vocab {
            let Some(id) = id.as_u64() else { continue };
            let id = id as usize;
            if bytes.len() <= id {
                bytes.resize(id + 1, None);
            }
            bytes[id] = tok.chars().map(|c| map.get(&c).copied()).collect();
        }
        let mut specials = HashMap::new();
        for a in v["added_tokens"].as_array().into_iter().flatten() {
            if let (Some(c), Some(id)) = (a["content"].as_str(), a["id"].as_u64()) {
                specials.insert(c.to_string(), id as u32);
                let id = id as usize;
                if bytes.len() <= id {
                    bytes.resize(id + 1, None);
                }
                bytes[id] = None;
            }
        }
        Ok(Tokens { bytes, specials })
    }

    /// A special token's id (`<|endoftext|>`, `<|en|>`).
    pub fn special(&self, s: &str) -> Option<u32> {
        self.specials.get(s).copied()
    }

    /// The text of `ids`, special tokens left out.
    pub fn decode(&self, ids: &[u32]) -> String {
        let mut out: Vec<u8> = Vec::new();
        for id in ids {
            if let Some(Some(b)) = self.bytes.get(*id as usize) {
                out.extend_from_slice(b);
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_and_specials() {
        // A vocabulary in GPT-2's characters: `Ġ` is a space, `Ã©` is é's
        // two bytes.
        let json = r#"{"model": {"type": "BPE", "vocab": {"Hello": 0, "Ġworld": 1, "ĠcafÃ©": 2, "!": 3}},
            "added_tokens": [{"id": 4, "content": "<|endoftext|>"}, {"id": 5, "content": "<|en|>"}]}"#;
        let t = Tokens::from_json(json).unwrap();
        assert_eq!(t.decode(&[0, 1, 3]), "Hello world!");
        assert_eq!(t.decode(&[0, 2, 4, 5]), "Hello café");
        assert_eq!(t.special("<|en|>"), Some(5));
        assert_eq!(t.special("<|fr|>"), None);
        assert!(Tokens::from_json("{}").is_err());
    }
}
