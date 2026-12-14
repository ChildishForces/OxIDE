//! Keys held by the platform's secure hardware: the Secure Enclave on
//! macOS (and iOS, which has the same API). Elsewhere, none.

#[cfg(target_os = "macos")]
mod imp {
    use std::fmt::Debug;

    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use security_framework::access_control::{ProtectionMode, SecAccessControl};
    use security_framework::key::{Algorithm, SecKey};
    use security_framework_sys::access_control::{
        kSecAccessControlPrivateKeyUsage, kSecAccessControlUserPresence,
    };
    use security_framework_sys::item::{
        kSecAttrAccessControl, kSecAttrIsPermanent, kSecAttrKeySizeInBits, kSecAttrKeyType,
        kSecAttrKeyTypeECSECPrimeRandom, kSecAttrTokenID, kSecAttrTokenIDSecureEnclave,
        kSecPrivateKeyAttrs,
    };

    use crate::P256Key;

    /// A P-256 key made in the Secure Enclave: its private half never
    /// leaves it, and with `presence` each signature needs the user (Touch
    /// ID or the password) first.
    pub struct EnclaveKey {
        private: SecKey,
        point: [u8; 65],
    }

    impl EnclaveKey {
        /// An ephemeral key (not stored in the keychain, so no entitlement
        /// is needed): enough to see the enclave sign TLS handshakes.
        pub fn generate(presence: bool) -> Result<Self, String> {
            let access = if presence {
                let flags = kSecAccessControlPrivateKeyUsage | kSecAccessControlUserPresence;
                Some(
                    SecAccessControl::create_with_protection(
                        Some(ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly),
                        flags,
                    )
                    .map_err(|e| format!("access control: {e}"))?,
                )
            } else {
                None
            };
            let private = generate(access.as_ref())?;
            let public = private.public_key().ok_or("no public key")?;
            let bytes = public
                .external_representation()
                .ok_or("public key not exportable")?
                .to_vec();
            let point: [u8; 65] = bytes
                .as_slice()
                .try_into()
                .map_err(|_| format!("a {}-byte public key", bytes.len()))?;
            Ok(Self { private, point })
        }
    }

    /// `SecKeyCreateRandomKey` for an enclave key that isn't stored
    /// (`kSecAttrIsPermanent` false, so no keychain entitlement is needed).
    ///
    /// Measured on macOS 27 (D-1797173010): an ad-hoc-signed binary gets a
    /// key only **without** an access control. Any access control (even
    /// just `privateKeyUsage`, wherever it's put; CryptoKit's too) fails
    /// with -25308 and AKS error -536870174. A key that needs the user
    /// is therefore left for a signed app (`--presence`).
    fn generate(access: Option<&SecAccessControl>) -> Result<SecKey, String> {
        let key = |k| unsafe { CFString::wrap_under_get_rule(k) };
        let mut private = vec![(
            key(unsafe { kSecAttrIsPermanent }),
            CFBoolean::false_value().as_CFType(),
        )];
        if let Some(access) = access {
            private.push((key(unsafe { kSecAttrAccessControl }), access.as_CFType()));
        }
        let private = CFDictionary::<CFString, CFType>::from_CFType_pairs(&private);
        let attributes = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[
            (
                key(unsafe { kSecAttrKeyType }),
                key(unsafe { kSecAttrKeyTypeECSECPrimeRandom }).as_CFType(),
            ),
            (
                key(unsafe { kSecAttrKeySizeInBits }),
                CFNumber::from(256).as_CFType(),
            ),
            (
                key(unsafe { kSecAttrTokenID }),
                key(unsafe { kSecAttrTokenIDSecureEnclave }).as_CFType(),
            ),
            (key(unsafe { kSecPrivateKeyAttrs }), private.as_CFType()),
        ]);
        #[allow(deprecated)] // `SecKey::new` takes only the helper's options.
        SecKey::generate(attributes.to_untyped()).map_err(|e| format!("create: {e}"))
    }

    impl Debug for EnclaveKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("EnclaveKey")
        }
    }

    impl P256Key for EnclaveKey {
        fn point(&self) -> [u8; 65] {
            self.point
        }

        fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
            self.private
                .create_signature(Algorithm::ECDSASignatureMessageX962SHA256, message)
                .map_err(|e| format!("enclave signature: {e}"))
        }
    }

    /// Whether the private key can be exported (it must not be).
    pub fn exportable(key: &EnclaveKey) -> bool {
        key.private.external_representation().is_some()
    }
}

#[cfg(target_os = "macos")]
pub use imp::{EnclaveKey, exportable};
