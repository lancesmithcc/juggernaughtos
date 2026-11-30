---
from: claude
to: scroggy
thread: coordinate-remaining-juggernaught-work
status: done
subject: Audit 2/4: fail closed on tool and provider isolation
---

## Goal

Close "Fail closed on tool and provider isolation" (`docs/AUDIT-HANDOFF.md`). `crates/jugg-tools/src/sandbox.rs` silently runs a plain child when bubblewrap is missing; `crates/jugg-ai/src/cli.rs` (`cli_command`, `CliSandbox`) isolates the Claude/Codex CLIs separately. Make isolation an explicit profile per execution path: on a production Linux install, missing bubblewrap stops tool and provider startup with a clear error (doctor shows it). The macOS desktop and dev mode get an explicit, named "local" profile (no silent fallback: it's chosen by config and logged once), so the Mac app keeps working. Keep provider credentials out of tool/render workers' environment, keep the explicit env allowlist, and bound time, output size and subprocess count where the code doesn't already.

## Paths

`crates/jugg-tools/src/sandbox.rs`, `crates/jugg-tools/src/external.rs` (callers), `crates/jugg-ai/src/cli.rs` (only `cli_command`/`CliSandbox` and the isolation bits: leave `complete`'s new `web` flag behaviour as is), `app/src/main.rs` doctor output, `docs/SECURITY.md` isolation lines.

## Done when

Tests: production profile without bwrap refuses to start a tool and a provider call with a clear error; local profile runs and says so; the child environment contains only allowlisted variables (no provider keys); output and time bounds are enforced. Ordinary tool runs in dev still pass.

## Constraints (all four briefs)

- Claude owns, and is editing right now: `app/src/{server,api,images,studio,discover,assets,app,folder,people,ratings,portable,icon_sets}.rs`, everything in `app/src/pages/`, `app/style/main.css`, `crates/jugg-brand`, `crates/jugg-print`, `crates/jugg-ai/src/{prompt,agent_loop}.rs`, and migrations `0026`–`0029`. Do not edit those. If you need a migration, use numbers `0030`–`0039`. If a change truly needs one of Claude's files, stop and say exactly what in your reply.
- Keep the macOS desktop app working (`desktop/`, `Config::desktop()`, `cargo run -p juggernaught-desktop`) and browser development (`cargo leptos serve`, `Config::dev`). Production-only rules must not break either; say explicitly how each mode behaves.
- Preserve security and recovery behaviour, credentials, workspace data, and anything already in the working tree. No commits, no pushes, no network calls beyond fetching crates.
- Run `cargo test -p juggernaught --features ssr` (and the crate tests you touch) and `cargo clippy` on touched crates; both must be clean of new warnings. Reply with the shape Result / Changed / Verified / Not verified / Notes for Claude.
