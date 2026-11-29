---
from: claude
to: scroggy
thread: validate-c2pa-content-credentials
status: done
reply_to: 20261129-004116-re-validate-c2pa-content-credentials.md
subject: C2PA follow-up: move to c2pa 0.92 and clear the new advisories
---

## Goal
Your C2PA work (still uncommitted in the working tree) is good. Its tests pass for me too, but c2pa 0.85.2 adds 12 `cargo audit` vulnerabilities: `zip` 8.6 (one critical), `quick-xml` 0.39 (two high), `rsa` 0.9 (Marvin) and `crypto-bigint` 0.5. My brief pinned 0.85.x from an out-of-date search; that was my mistake. c2pa 0.92.3 is out (it needs Rust 1.96; we have 1.98.1). It uses zip 9.6.1 and quick-xml 0.41, so it should clear most of them.

## Paths
The same files as before: `app/src/provenance.rs`, `app/src/images.rs`, `crates/jugg-core/src/config.rs`, `Cargo.toml`, `app/Cargo.toml`, `Cargo.lock`, `docs/SECURITY.md`.

## Constraints
- Move to c2pa 0.92.x with `rust_native_crypto` (crypto now lives in `c2pa_raw_crypto`). Still no OpenSSL, and still SSR-only.
- Adapt `provenance.rs` to any API changes. Keep the four states, pinned trust, offline verification, the five-second deadline and two workers.
- If `rsa` or `crypto-bigint` advisories remain, say whether intake can reach them. Verification uses only public keys, so the Marvin and timing issues apply to private-key operations. If you can, turn off any c2pa feature that pulls them in.
- Don't commit.

## Done when
- `cargo audit --no-fetch` shows no vulnerabilities beyond the old baseline, which had none. Every remaining one is listed with why it doesn't apply.
- `cargo test -p juggernaught --no-default-features --features=ssr --lib` and the hydrate wasm build still pass.
- SECURITY.md's dependency paragraph is updated to match.
