# companion-spike

ADR 0026's first step: can the mobile companion's channel be TLS 1.3 through rustls, both sides authenticated by P-256 raw public keys pinned at pairing, with the phone's private key in the Secure Enclave? Results: D-1797173010.

## Pieces

- **`P256Key`:** a key that signs without handing its private half to rustls (`SoftwareKey` from ring for the Mac and tests; `platform::EnclaveKey` from the Secure Enclave on macOS, which has the same API as iOS).
- **`Pinned`:** the verifier both sides use. It takes only one RFC 7250 raw public key that is a P-256 `SubjectPublicKeyInfo`, whose SHA-256 is one of the pins, compared in constant time. With no pins (pairing), any P-256 key passes, and the handshake still proves the peer holds it. Only `ecdsa_secp256r1_sha256` and TLS 1.3 are accepted.
- **`server_config` / `client_config`:** TLS 1.3 only, mutual authentication, raw public keys, **no session resumption** (see below).
- **Pairing:** `pairing_proof` is HMAC-SHA256, keyed by the QR code's secret, over the TLS exporter (RFC 5705, `EXPORTER-oxide-companion-pairing`) and the phone's key. It's bound to one connection and one key. `sas` is the six-digit code both screens show, from a second exporter.
- **`connect`:** one connection over loopback TCP: the handshake, then a ping and pong, so the client learns whether the server accepted it (in TLS 1.3 the client finishes before the server has checked the client's key).

## Running

```sh
cargo test -p companion-spike              # software keys: what's accepted and refused
cargo run --release -p companion-spike     # with a Secure Enclave key: timings and refusals
cargo run --release -p companion-spike -- --presence   # a key that needs Touch ID (fails unsigned, below)
```

## Results (M4 Max, macOS 27.2.1, release build)

| | median | p95 |
|---|---|---|
| Secure Enclave key made | 14 ms (once) | |
| ECDSA signature, Secure Enclave | 4.65 ms | 5.89 ms |
| ECDSA signature, software (ring) | 0.03 ms | 0.03 ms |
| Connection, phone key in the enclave (TCP, full TLS 1.3 handshake, a round trip) | 5.67 ms | 10.11 ms |
| Connection, phone key in software | 0.83 ms | 1.42 ms |

- **It works.** rustls 0.23.46 negotiates RFC 7250 raw public keys both ways (`TLS13_AES_256_GCM_SHA384`), and the handshake's client signature is made by the Secure Enclave. The enclave's private key isn't exportable.
- **Refusals:** a Mac the phone didn't pin, and a phone the Mac didn't pair, each fail the handshake (`ApplicationVerificationFailure` on the side that checked, `AccessDenied` on the other). The tests also check a phone with no key, TLS 1.2, an empty pin list, a malformed key, and the pairing proof: the wrong secret, another key, or a replay on a new connection each fail.
- **Resumption has to be off.** With rustls's defaults, connections after the first resumed with a ticket. That skips the phone's signature, so it no longer proves the key, and a ticket would outlive a revocation. It showed up as enclave connections taking 0.27 ms although a signature takes 4.6 ms. The configs now turn resumption off. `every_connection_is_a_full_handshake` and `the_phone_signs_every_connection` check it.
- **A key that needs Touch ID couldn't be made from an unsigned binary.** On macOS, an ad-hoc-signed tool gets an enclave key only *without* an access control. Any access control fails with `-25308` (AKS error `-536870174`), even `privateKeyUsage` alone, wherever it's put, and through CryptoKit too. CryptoKit's default key (no access control given) works. So the biometric-gated key of ADR 0026's Question 3 is left to a signed app with entitlements: the iOS app, or a signed macOS build.

## Not covered

- iOS itself: the same Security framework calls, but not run on a phone.
- A key with `userPresence` / `biometryCurrentSet`, and the Touch ID / Face ID prompt (above).
- A real network: loopback only. On Wi-Fi each connection adds a few round trips; connections are long-lived, so this is paid once per connection.
- UniFFI bindings; the app's keychain storage of a permanent key.
