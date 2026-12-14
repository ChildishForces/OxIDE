//! Malformed input never panics: random bytes and valid messages with
//! bytes changed, through every parser. Deterministic, so it runs in
//! `cargo test`; the fuzz targets (`fuzz/`) go further.

use crate::act::verify;
use crate::frame::{FrameReader, decode, encode};
use crate::msg::{ToMac, ToPhone};
use crate::pairing::Invite;

use super::messages::samples;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn mutate(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
    let mut v = input.to_vec();
    for _ in 0..1 + rng.below(4) {
        match rng.below(4) {
            0 if !v.is_empty() => {
                let i = rng.below(v.len());
                v[i] = rng.next() as u8;
            }
            1 if !v.is_empty() => {
                let i = rng.below(v.len());
                v.remove(i);
            }
            2 => {
                let i = rng.below(v.len() + 1);
                const BYTES: &[u8] = b"{}[]\":,\\0123456789eE-+.tfnu\x00\xff";
                let b = BYTES[rng.below(BYTES.len())];
                v.insert(i, b);
            }
            _ => {
                let i = rng.below(v.len() + 1);
                v.truncate(i);
            }
        }
    }
    v
}

fn feed(input: &[u8]) {
    let _ = decode::<ToMac>(input);
    let _ = decode::<ToPhone>(input);
    if let Ok(text) = std::str::from_utf8(input) {
        let _ = Invite::parse(text);
    }
    let mut r = FrameReader::new();
    if r.push(input).is_ok() {
        while let Ok(Some(f)) = r.next_frame() {
            let _ = decode::<ToMac>(&f);
        }
    }
    if let Ok(ToMac::Act { act }) = decode::<ToMac>(input) {
        let _ = verify(&crate::tls::spki(&[4; 65]), &[0; 32], &[0; 32], &act);
    }
}

#[test]
fn malformed_input_never_panics() {
    let (to_mac, to_phone) = samples();
    let mut seeds: Vec<Vec<u8>> = Vec::new();
    seeds.extend(to_mac.iter().map(|m| encode(m).unwrap()[4..].to_vec()));
    seeds.extend(to_phone.iter().map(|m| encode(m).unwrap()[4..].to_vec()));
    seeds.extend(to_mac.iter().map(|m| encode(m).unwrap()));
    seeds.push(
        Invite::new([1; 32], vec!["10.0.0.1:2".parse().unwrap()], 0)
            .unwrap()
            .to_text()
            .into_bytes(),
    );
    let mut rng = Rng(0x0DDB_1A5E_5BAD_5EED);
    for _ in 0..20_000 {
        let seed = &seeds[rng.below(seeds.len())];
        feed(&mutate(&mut rng, seed));
        let len = rng.below(64);
        let random: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        feed(&random);
    }
}

#[test]
fn deep_nesting_is_refused_not_overflowed() {
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(decode::<ToMac>(deep.as_bytes()).is_err());
    let act = format!(r#"{{"type":"act","act":{}}}"#, "[".repeat(10_000));
    assert!(decode::<ToMac>(act.as_bytes()).is_err());
}
