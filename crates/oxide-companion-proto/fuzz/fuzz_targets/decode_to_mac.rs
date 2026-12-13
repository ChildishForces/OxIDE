//! What the Mac parses from a phone (paired or not): never panics, and
//! what it accepts re-encodes to a message that parses the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use oxide_companion_proto::{ToMac, act, decode, encode, tls};

fuzz_target!(|data: &[u8]| {
    if let Ok(msg) = decode::<ToMac>(data) {
        let frame = encode(&msg).expect("an accepted message encodes");
        assert_eq!(decode::<ToMac>(&frame[4..]).expect("and parses again"), msg);
        if let ToMac::Act { act } = &msg {
            let key = tls::spki(&[4; 65]);
            let _ = act::verify(&key, &[0; 32], &[0; 32], act);
        }
    }
});
