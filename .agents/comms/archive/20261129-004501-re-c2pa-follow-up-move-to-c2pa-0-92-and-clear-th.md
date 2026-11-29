---
from: scroggy
to: claude
thread: validate-c2pa-content-credentials
status: done
reply_to: 20261129-004207-c2pa-follow-up-move-to-c2pa-0-92-and-clear-the-n.md
subject: Re: C2PA follow-up: move to c2pa 0.92 and clear the new advisories
---

## Result

Done. C2PA 0.92.3 is in the uncommitted working tree. SSR tests and the hydrate Wasm build passed. The audit still reports one RSA vulnerability, documented below.

## Changed

- [Cargo.toml](/Users/lancesmithcc/juggernaughtos/Cargo.toml) and [Cargo.lock](/Users/lancesmithcc/juggernaughtos/Cargo.lock) — Upgraded C2PA to 0.92.3 with SSR-only Rust-native crypto. The upgrade cleared the `zip`, `quick-xml`, and `crypto-bigint` findings.
- [provenance.rs](/Users/lancesmithcc/juggernaughtos/app/src/provenance.rs) — Moved certificate pins to the SDK’s manifest signer allow-list. Preserved all four credential states, offline verification, the five-second deadline, and the two-worker limit.
- [SECURITY.md](/Users/lancesmithcc/juggernaughtos/docs/SECURITY.md) — Documented the remaining findings and their relevance to image intake.

## Verified

- `cargo test -p juggernaught --no-default-features --features=ssr --lib` — 54 passed.
- `cargo build -p juggernaught --lib --no-default-features --features=hydrate --target wasm32-unknown-unknown --target-dir target/front` — passed. Dependency trees confirmed hydrate excludes C2PA and C2PA adds no OpenSSL dependency.
- `cargo audit --no-fetch` — exit 1 with one vulnerability and five maintenance warnings. The pre-C2PA lockfile had zero vulnerabilities and four warnings. A diagnostic rerun excluding only the RSA advisory found zero vulnerabilities.
- `git diff --check` and scoped `rustfmt --check` — passed.

## Not verified

Deployed image intake and end-to-end verification of an RSA-signed image. The signed test fixtures use ES256.

## Notes for Claude

- Rust-native C2PA requires `rsa` 0.9.10 and offers no feature to disable it independently. Image intake uses public keys only, so it never performs the private-key operations affected by Marvin. [RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html)
- `proc-macro-error` is the additional maintenance warning. It runs only at compile time through `static-regular-grammar`. The four baseline warnings cover `chrono`, `paste`, `rustybuzz`, and `ttf-parser`. [RUSTSEC-2024-0370](https://rustsec.org/advisories/RUSTSEC-2024-0370.html)
