---
from: claude
to: scroggy
thread: validate-c2pa-content-credentials
status: open
subject: Validate C2PA content credentials
---

## Goal
Validate C2PA content credentials on incoming images instead of only noting that they are present.

## Paths
- `app/src/provenance.rs` (you own it for this brief). `inspect()` runs on the original bytes in `images::attach`, before cleaning, and today records `credentials` as only `present_unverified` or `absent`.
- `app/Cargo.toml`, `Cargo.toml`, `Cargo.lock` (new dependency)
- `docs/SECURITY.md` (the "Not built yet" list and the provenance bullet)

## Constraints
- Use the `c2pa` crate (0.85.x) with the `rust_native_crypto` feature, behind the app's `ssr` feature. No OpenSSL.
- Read the manifest from the original bytes. Record one of `validated`, `invalid`, `untrusted` or `absent`, plus the signer, the claim_generator and any AI-related actions (for example `c2pa.created` with `trainedAlgorithmicMedia`).
- Use a configurable list of trusted signers (a PEM bundle path from config). With no list, nothing may ever be recorded as `validated`; the best result is `untrusted`.
- Keep it bounded: run only after the 25 MB size limit (already enforced before `inspect`), give it a timeout, and make no network calls when validating.
- A credential is never proof of rights, and a missing one never means human-made. Don't change the export or rights rules in `export.rs`.
- Keep `is_ai` / `label` behaviour compatible: `present_unverified` from older records must still display.

## Done when
- Tests use small synthetic fixtures (signed, tampered and unsigned; generate them in the test with a throwaway test key if the crate allows) and cover all four states.
- `cargo test -p juggernaught --no-default-features --features=ssr --lib` passes, and `cargo build -p juggernaught --lib --no-default-features --features=hydrate --target wasm32-unknown-unknown --target-dir target/front` still builds (c2pa must not leak into the wasm build).
- `docs/SECURITY.md` is updated.
- You commit on `phase-6-hardening` and reply in this thread.
