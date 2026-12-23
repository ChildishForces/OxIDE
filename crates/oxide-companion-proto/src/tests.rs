//! The protocol's tests. Connections run over loopback TCP with software
//! keys; the Secure Enclave's part is measured in `spikes/companion-spike`.

mod acts;
mod channel;
mod compat;
mod garbage;
mod messages;
mod pairing;
