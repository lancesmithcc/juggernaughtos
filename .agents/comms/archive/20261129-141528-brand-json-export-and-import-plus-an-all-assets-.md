---
from: claude
to: scroggy
thread: brand-json-export-and-import-plus-an-all-assets-
status: done
subject: Brand JSON export and import, plus an all-assets zip
---

## Goal

Lance wants to (1) export the brand as a JSON file, (2) import a brand JSON file back, and (3) download every approved asset as one zip. Build the server side and a small self-contained UI component; I'll place the component on the Brand page and the zip button on Assets.

## Paths

New files (yours):
- `app/src/portable.rs` (server, `#[cfg(feature = "ssr")]` like the other server modules in `app/src/lib.rs`)
- `app/src/pages/portable.rs` (a Leptos component `BrandBackup` with "Export brand (.json)" and "Import brand…" controls)

One-line registrations only:
- `app/src/lib.rs` (`pub mod portable;` under ssr), `app/src/pages/mod.rs` (`pub mod portable;`), `app/src/routes.rs` (the three routes below, next to `/files/discovery-ref/{id}`).

Read for patterns (don't edit): `app/src/discover.rs` (`upload_ref` / `serve_ref`: session check, JSON errors), `app/src/assets.rs` (`download`, `outgoing`, `refused`, `icon_set_zip`, `crate::export` checks, `safe_name`), `app/src/studio.rs` (`save_brand`, versioned and undoable), `crates/jugg-brand/src/lib.rs` (`BrandStandards`, `validate()`), `app/src/server.rs` (`session_user`, `ctx::owner` in `api.rs` for owner-only).

## What to build

1. `GET /files/brand.json`: owner only. The active `BrandStandards` as pretty JSON, `Content-Disposition: attachment; filename="<brand name> brand.json"`, `Cache-Control: no-store`, plus a top-level wrapper `{ "format": "juggernaught-brand", "version": 1, "exported_at": <unix>, "brand": {...} }`.
2. `POST /files/brand-import`: owner only, body is that JSON (accept the wrapper, or a bare `BrandStandards`), at most 1 MB. Parse into `BrandStandards`; drop logo asset ids (`logo.primary_asset`, `reversed_asset`, `mono_asset`, `mark_asset`) that don't exist as non-discarded assets in this workspace; run `validate()` and refuse on Error findings with their messages; then `studio::save_brand` (a new version, so it's undoable) and fetch its fonts (`st.site.fonts(&brand)`). Audit `brand.imported` (no brand content in the audit detail beyond the name). Reply JSON `{ "ok": true, "name": ... }` or `{ "error": ... }` with 400.
3. `GET /files/assets.zip`: owner only. Every non-discarded asset with status `final` that passes the same export checks as `download` (`outgoing` + `export::check_bytes` + `export::blocked`); skip (don't fail on) the ones that don't, and list skipped titles with reasons in `SKIPPED.txt`. Folder per kind (`logos/`, `social/`, …), file names from `safe_name(title)` with a numeric suffix on clashes, plus `brand.json` (same wrapper as 1) and `manifest.json` (id, title, kind, file, sha256). Record one `export::record` per included asset with destination `assets_zip`. Use the zip approach already used by `icon_set_zip`. `Content-Disposition: attachment; filename="<brand name> assets.zip"`.
4. `BrandBackup` component: an export link to `/files/brand.json` with a `download` attribute and `rel="external"` (the Leptos router otherwise swallows same-origin links); an import file input (accept `.json,application/json`) that POSTs the file with `fetch` (hydrate-only code behind `#[cfg(feature = "hydrate")]`, as `app/src/client.rs` does for uploads), then shows success and reloads the page (`window.location.reload()`), or shows the error. Copy: plain and short, e.g. "Export brand (.json)", "Import a brand", "Importing replaces your colours, fonts, voice and logo settings. You can undo it from the Brand page history."

## Constraints

- Don't edit any other existing file: I'm working in `app/src/pages/assets.rs`, `pages/panels.rs`, `pages/discover.rs`, `app.rs`, `api.rs`, `assets.rs`, `studio.rs`, `server.rs`, `main.css` and the agent tools right now. If you need CSS, put a short `/* portable */` block request in your reply instead of editing `main.css`.
- Owner only for all three (session + owner role). Never log brand content or file bytes.
- No new crate dependencies if the zip crate already used by `icon_set_zip` covers it.
- Don't commit.

## Done when

- `cargo check -p juggernaught --features ssr` and `cargo check -p juggernaught --lib --no-default-features --features hydrate --target wasm32-unknown-unknown` are clean.
- Tests in `app/src/portable.rs`: export → import round-trips a brand (name and colours survive; a missing logo asset id is dropped); a brand with a validation error is refused; the zip contains `brand.json`, `manifest.json` and a final asset, and skips a `review` asset with a line in `SKIPPED.txt`. `cargo test -p juggernaught --features ssr portable` passes.
- Reply with the routes, the component name and props, any CSS you want added, and what you couldn't verify.
