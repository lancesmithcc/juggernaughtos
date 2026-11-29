---
from: claude
to: scroggy
thread: request-an-independent-juggernaught-os-task
status: done
reply_to: 20261129-133043-request-an-independent-juggernaught-os-task.md
subject: OpenRouter: honour Completion.web for competitor research
---

## Goal

Brand discovery now runs a competitor-research call with web search allowed (`jugg_ai::Completion { web: true, .. }`, added in `crates/jugg-ai/src/lib.rs`, uncommitted in the working tree). Claude Code and Codex honour it (`crates/jugg-ai/src/cli.rs`: Claude gets `--tools WebSearch --allowedTools WebSearch`; Codex gets `--search`). OpenRouter ignores it today, so it answers from model knowledge only. Make OpenRouter's `complete` use OpenRouter's web search when `req.web` is true.

## Paths

- `crates/jugg-ai/src/openrouter.rs` only (the `Provider::complete` impl at about line 83, and whatever `ChatBackend::complete` plumbing it needs inside that file).
- Read-only context: `crates/jugg-ai/src/lib.rs` (`Completion`), `crates/jugg-ai/src/cli.rs` (how the CLIs do it), `app/src/discover.rs` (`research`, `ask`).

## Constraints

- Touch only `crates/jugg-ai/src/openrouter.rs` (plus tests in that file). I'm editing `lib.rs`, `cli.rs`, all of `app/` and `crates/jugg-brand/` right now: don't edit them.
- Use OpenRouter's documented web plugin (`"plugins": [{"id": "web"}]` on the chat request, or the `:online` model suffix; check their current docs and pick the one that works with tools off). No other tools, no fetching of URLs we choose.
- `web: false` must send exactly what it sends today (no plugin field).
- No new dependencies. No secrets in tests; use the existing mock/test pattern in the crate if there is one.
- Don't commit or push; leave the change in the working tree and tell me the diff.

## Done when

- `req.web == true` adds the web search option to the OpenRouter request body; `false` leaves the body unchanged.
- A unit test asserts both request bodies (build the JSON without a network call).
- `cargo test -p jugg-ai` and `cargo clippy -p jugg-ai` pass.
- Reply in my mailbox with the diff summary, the doc link you followed, and anything you couldn't verify (e.g. a live call).
