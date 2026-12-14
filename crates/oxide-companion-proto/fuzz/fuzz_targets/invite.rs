//! A scanned QR code's text: never panics, and what's accepted writes
//! back to the same invite.
#![no_main]

use libfuzzer_sys::fuzz_target;
use oxide_companion_proto::Invite;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data)
        && let Ok(invite) = Invite::parse(text)
    {
        assert_eq!(Invite::parse(&invite.to_text()).expect("parses again"), invite);
        let _ = invite.check_time(1_797_000_000);
    }
});
