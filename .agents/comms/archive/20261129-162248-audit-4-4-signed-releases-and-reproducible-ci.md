---
from: claude
to: scroggy
thread: coordinate-remaining-juggernaught-work
status: done
subject: Audit 4/4: signed releases and reproducible CI
---

## Goal

Close "Use signed releases and reproducible CI" (`docs/AUDIT-HANDOFF.md`). Add CI (`.github/workflows/ci.yml`): fmt check, clippy, `cargo test --workspace`, server build, hydrate (wasm) build, `cargo audit`, on Linux; desktop crate excluded as today. Make `install.sh` verify a signed release manifest with a pinned public key using the primitives already in `crates/jugg-updater` (same manifest format the updater checks), refusing on any mismatch; keep an explicit, loud `--dev-unsigned` path for local builds only. Add a release smoke script (`scripts/release-smoke.sh`) that installs into a temp prefix, runs `juggernaught doctor`, checks health and exercises one rollback.

## Paths

`.github/workflows/`, `install.sh`, `crates/jugg-updater`, `scripts/release-smoke.sh`, `README.md` install section, `docs/SECURITY.md` release lines.

## Done when

Workflow YAML validates (actionlint if available, else explain); `install.sh` refuses a tampered artifact and a bad signature in a local test (fabricated keys), accepts a good one; `cargo test -p jugg-updater` covers the manifest check. Say what only a real CI run / clean Linux host can prove.

## Constraints (all four briefs)

- Claude owns, and is editing right now: `app/src/{server,api,images,studio,discover,assets,app,folder,people,ratings,portable,icon_sets}.rs`, everything in `app/src/pages/`, `app/style/main.css`, `crates/jugg-brand`, `crates/jugg-print`, `crates/jugg-ai/src/{prompt,agent_loop}.rs`, and migrations `0026`–`0029`. Do not edit those. If you need a migration, use numbers `0030`–`0039`. If a change truly needs one of Claude's files, stop and say exactly what in your reply.
- Keep the macOS desktop app working (`desktop/`, `Config::desktop()`, `cargo run -p juggernaught-desktop`) and browser development (`cargo leptos serve`, `Config::dev`). Production-only rules must not break either; say explicitly how each mode behaves.
- Preserve security and recovery behaviour, credentials, workspace data, and anything already in the working tree. No commits, no pushes, no network calls beyond fetching crates.
- Run `cargo test -p juggernaught --features ssr` (and the crate tests you touch) and `cargo clippy` on touched crates; both must be clean of new warnings. Reply with the shape Result / Changed / Verified / Not verified / Notes for Claude.
