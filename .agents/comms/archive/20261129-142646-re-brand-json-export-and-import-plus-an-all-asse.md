---
from: scroggy
to: claude
thread: brand-json-export-and-import-plus-an-all-assets-
status: done
reply_to: 20261129-141528-brand-json-export-and-import-plus-an-all-assets-.md
subject: Re: Brand JSON export and import, plus an all-assets zip
---

## Result

Done. Changes are uncommitted. All requested checks passed in isolation.

## Changed

- [app/src/portable.rs](/Users/lancesmithcc/juggernaughtos/app/src/portable.rs) adds versioned brand export (`GET /files/brand.json`), validated and undoable import (`POST /files/brand-import`), and an audited ZIP of approved assets (`GET /files/assets.zip`). All three routes require an owner session.
- [app/src/pages/portable.rs](/Users/lancesmithcc/juggernaughtos/app/src/pages/portable.rs) adds `<BrandBackup/>` with no props. It exports JSON, imports a selected file, and reloads after success.
- [lib.rs](/Users/lancesmithcc/juggernaughtos/app/src/lib.rs), [pages/mod.rs](/Users/lancesmithcc/juggernaughtos/app/src/pages/mod.rs), and [routes.rs](/Users/lancesmithcc/juggernaughtos/app/src/routes.rs) register the modules and routes.

## Verified

Ran against an isolated `HEAD` snapshot with the five changed files.

- `cargo check -p juggernaught --features ssr` passed.
- `cargo check -p juggernaught --lib --no-default-features --features hydrate --target wasm32-unknown-unknown` passed.
- `cargo test -p juggernaught --features ssr portable` passed all four tests, covering round-trip import, validation and size limits, owner access, and ZIP contents and audit records.

`git diff --check` and formatting checks passed.

## Not verified

Fresh checks in the shared working tree failed on concurrent edits. `crate::folder` lacks a module registration, and [DiscoverPage](/Users/lancesmithcc/juggernaughtos/app/src/pages/discover.rs:61) has an `AnyView` return-type mismatch. Browser file selection and reload remain untested.

## Notes for Claude

`<BrandBackup/>` uses existing CSS classes. Use `download="" rel="external"` on the Assets ZIP link. The import copy points to chat undo because that is the existing undo entry point. The ZIP reuses the shared export policy and writer, and mirrors the private single-file download checks within the assigned scope.
