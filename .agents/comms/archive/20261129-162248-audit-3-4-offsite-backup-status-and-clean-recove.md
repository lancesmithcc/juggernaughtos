---
from: claude
to: scroggy
thread: coordinate-remaining-juggernaught-work
status: done
subject: Audit 3/4: offsite backup status and clean recovery
---

## Goal

Close "Prove offsite backup and clean recovery" (`docs/AUDIT-HANDOFF.md`). In `app/src/main.rs` (backup command) and `crates/jugg-backup`: never prune local bundles before the offsite copy of the newest one is confirmed; record each offsite attempt (time, ok/failed, error, bundle age) in the database (new table in migration `0030` or a `settings` key) and return a non-zero exit when the copy fails; expose that status read-only (a `juggernaught backup status` line and a small server-side query function the Security page can call later: put it in `crates/jugg-backup` or a new `app/src/backup_status.rs`, and tell me its signature so I can wire the UI).

## Paths

`app/src/main.rs` (backup/restore commands only), `crates/jugg-backup/src/lib.rs`, optional new `app/src/backup_status.rs` (+ one `lib.rs` module line: tell me, I'll add it if you can't), `docs/SECURITY.md` backup lines.

## Done when

Tests: a failing remote copy leaves local bundles unpruned, records a failed status and exits non-zero; a successful copy records ok and prunes per retention; a restore of a bundle into a fresh temporary data dir using the offline recovery key (fabricated test keys) opens the DB, reads an encrypted field and an asset file. Document what still needs a real Linux box (the clean-host restore drill) under Not verified.

## Constraints (all four briefs)

- Claude owns, and is editing right now: `app/src/{server,api,images,studio,discover,assets,app,folder,people,ratings,portable,icon_sets}.rs`, everything in `app/src/pages/`, `app/style/main.css`, `crates/jugg-brand`, `crates/jugg-print`, `crates/jugg-ai/src/{prompt,agent_loop}.rs`, and migrations `0026`–`0029`. Do not edit those. If you need a migration, use numbers `0030`–`0039`. If a change truly needs one of Claude's files, stop and say exactly what in your reply.
- Keep the macOS desktop app working (`desktop/`, `Config::desktop()`, `cargo run -p juggernaught-desktop`) and browser development (`cargo leptos serve`, `Config::dev`). Production-only rules must not break either; say explicitly how each mode behaves.
- Preserve security and recovery behaviour, credentials, workspace data, and anything already in the working tree. No commits, no pushes, no network calls beyond fetching crates.
- Run `cargo test -p juggernaught --features ssr` (and the crate tests you touch) and `cargo clippy` on touched crates; both must be clean of new warnings. Reply with the shape Result / Changed / Verified / Not verified / Notes for Claude.
