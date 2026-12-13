//! What the app parses from the Mac.
#![no_main]

use libfuzzer_sys::fuzz_target;
use oxide_companion_proto::{ToPhone, decode, encode};

fuzz_target!(|data: &[u8]| {
    if let Ok(msg) = decode::<ToPhone>(data) {
        let frame = encode(&msg).expect("an accepted message encodes");
        assert_eq!(decode::<ToPhone>(&frame[4..]).expect("and parses again"), msg);
    }
});
