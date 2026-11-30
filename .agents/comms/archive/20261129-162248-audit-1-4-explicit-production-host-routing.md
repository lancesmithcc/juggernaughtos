---
from: claude
to: scroggy
thread: coordinate-remaining-juggernaught-work
status: done
subject: Audit 1/4: explicit production host routing
---

## Goal

Close the audit item "Make production host routing explicit" (`docs/AUDIT-HANDOFF.md`). `app/src/web.rs` `classify` sends any unknown host to the admin app and builds redirects from the request host. In production, route only the configured canonical hosts: admin (`admin.<domain>`), apex (`<domain>`), `www.<domain>` (permanent redirect to apex), and hosted sites from the `sites` table; reject a missing or unknown Host (421 or 404, your call, documented). Define trusted-proxy behaviour explicitly (today none: say so and keep it that way unless config enables it).

## Paths

`app/src/web.rs` (and its tests), `crates/jugg-core` config only if a field is needed, `docs/SECURITY.md` host-routing lines.

## Done when

Routing tests cover each allowed host, missing and unknown hosts, the www redirect (built from config, never from the request), a hosted second site, development `/_site` and `*.site.localhost` preview, and the desktop's loopback Host check (`native::tests::router_claim_and_policy` must still pass).

## Constraints (all four briefs)

- Claude owns, and is editing right now: `app/src/{server,api,images,studio,discover,assets,app,folder,people,ratings,portable,icon_sets}.rs`, everything in `app/src/pages/`, `app/style/main.css`, `crates/jugg-brand`, `crates/jugg-print`, `crates/jugg-ai/src/{prompt,agent_loop}.rs`, and migrations `0026`–`0029`. Do not edit those. If you need a migration, use numbers `0030`–`0039`. If a change truly needs one of Claude's files, stop and say exactly what in your reply.
- Keep the macOS desktop app working (`desktop/`, `Config::desktop()`, `cargo run -p juggernaught-desktop`) and browser development (`cargo leptos serve`, `Config::dev`). Production-only rules must not break either; say explicitly how each mode behaves.
- Preserve security and recovery behaviour, credentials, workspace data, and anything already in the working tree. No commits, no pushes, no network calls beyond fetching crates.
- Run `cargo test -p juggernaught --features ssr` (and the crate tests you touch) and `cargo clippy` on touched crates; both must be clean of new warnings. Reply with the shape Result / Changed / Verified / Not verified / Notes for Claude.
