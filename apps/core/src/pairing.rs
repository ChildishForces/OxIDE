//! Pairing (ADR 0026, "Pairing"): the phone connects to an address from
//! the invite, pins the Mac's key from it, proves it scanned the code
//! (`pairing::proof`, bound to this connection's exporter and both of the
//! phone's keys), shows the six-digit code for the user to compare with
//! the Mac's, and waits for Approve.

use std::sync::Arc;
use std::time::Duration;

use oxide_companion_proto::PROTOCOL;
use oxide_companion_proto::msg::{ByeReason as PByeReason, Scopes as PScopes, ToMac, ToPhone};
use oxide_companion_proto::pairing::{self, Invite};
use oxide_companion_proto::tls::P256Key;

use crate::net::{self, Cancel, SETUP_TIMEOUT};
use crate::{
    CompanionError, EnclaveKey, Key, PairedMac, hello_refused, other_version, read_invite,
};

/// How long the phone waits for the user to approve on the Mac: the
/// Mac's own limit is two minutes, so a little longer.
const APPROVAL_WAIT: Duration = Duration::from_secs(150);

/// Hears the code to compare while the Mac waits for Approve.
#[uniffi::export(callback_interface)]
pub trait PairingListener: Send + Sync {
    /// The code both screens show (`123 456`), and the Mac's name. The
    /// user compares it with the Mac's before approving there.
    fn code(&self, code: String, mac_name: String);
}

/// One pairing attempt, from an invite.
#[derive(uniffi::Object)]
pub struct Pairing {
    invite: Invite,
    cancel: Cancel,
}

#[uniffi::export]
impl Pairing {
    /// Reads the invite (scanned or pasted) and checks it hasn't expired.
    #[uniffi::constructor]
    pub fn new(invite: String) -> Result<Arc<Self>, CompanionError> {
        Ok(Arc::new(Self {
            invite: read_invite(&invite)?,
            cancel: Cancel::default(),
        }))
    }

    /// The Mac's fingerprint, pinned from the invite (32 bytes).
    pub fn mac_fingerprint(&self) -> Vec<u8> {
        self.invite.mac.to_vec()
    }

    /// Pairs: connects, proves the invite, calls `listener.code` with the
    /// code to compare, and waits for the Mac's Approve (up to two and a
    /// half minutes). Blocks: call it off the main thread. The keys are
    /// the ones the device will use from now on with this Mac.
    pub fn run(
        &self,
        name: String,
        channel: Box<dyn EnclaveKey>,
        act: Box<dyn EnclaveKey>,
        listener: Box<dyn PairingListener>,
    ) -> Result<PairedMac, CompanionError> {
        let channel = Key::new(channel)?;
        let act = Key::new(act)?;
        let mut link = net::connect(
            &self.invite.addrs,
            self.invite.mac,
            channel.clone() as Arc<dyn P256Key>,
            &self.cancel,
        )?;
        let result = self.exchange(&mut link, &name, &channel, &act, &*listener);
        link.close();
        if self.cancel.is_canceled() {
            return Err(CompanionError::Canceled);
        }
        let (mac_name, scopes) = result?;
        // The address that answered first, then the rest in their order.
        let mut addresses = vec![link.addr.to_string()];
        addresses.extend(
            self.invite
                .addrs
                .iter()
                .filter(|a| **a != link.addr)
                .map(|a| a.to_string()),
        );
        Ok(PairedMac {
            fingerprint: self.invite.mac.to_vec(),
            name: mac_name,
            addresses,
            scopes: scopes.into(),
        })
    }

    /// Ends the attempt (the user left the screen); `run` returns
    /// `Canceled`.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Pairing {
    fn exchange(
        &self,
        link: &mut net::Link,
        name: &str,
        channel: &Key,
        act: &Key,
        listener: &dyn PairingListener,
    ) -> Result<(String, PScopes), CompanionError> {
        link.send(&ToMac::Hello {
            min: PROTOCOL,
            max: PROTOCOL,
        })?;
        let mac_name = match link.recv(SETUP_TIMEOUT)? {
            ToPhone::Welcome {
                protocol,
                mac,
                scopes,
            } if protocol == PROTOCOL && scopes == PScopes::default() => mac,
            ToPhone::Welcome { protocol, .. } if protocol != PROTOCOL => {
                return Err(other_version(protocol));
            }
            ToPhone::Welcome { .. } => {
                return Err(CompanionError::Protocol {
                    message: "not a pairing welcome".into(),
                });
            }
            ToPhone::Bye { reason } => return Err(hello_refused(reason)),
            _ => {
                return Err(CompanionError::Protocol {
                    message: "an unexpected message".into(),
                });
            }
        };
        let channel_key = channel.spki();
        let act_key = act.spki();
        let proof = pairing::proof(
            &self.invite.secret,
            &link.peer.proof_exporter,
            &channel_key,
            &act_key,
        );
        link.send(&ToMac::Pair {
            name: name.to_string(),
            act_key,
            proof,
        })?;
        listener.code(pairing::format_code(link.peer.code), mac_name.clone());
        match link.recv(APPROVAL_WAIT)? {
            ToPhone::Paired { scopes } => Ok((mac_name, scopes)),
            ToPhone::Bye { reason } => Err(bye(reason)),
            _ => Err(CompanionError::Protocol {
                message: "an unexpected message".into(),
            }),
        }
    }
}

fn bye(reason: PByeReason) -> CompanionError {
    match reason {
        PByeReason::PairingRefused => CompanionError::Refused,
        other => CompanionError::Closed {
            reason: other.into(),
        },
    }
}
