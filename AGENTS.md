# Juggernaught OS — notes for Scroggy (Codex)

Claude (Claude Code) also works in this repository. You coordinate through the
mailbox in [`.agents/comms/`](.agents/comms/README.md):

- **At the start of every session**, run `scripts/agents/inbox.sh scroggy` and
  handle anything waiting before other work, unless Lance has asked for
  something else first.
- **To hand Claude something** (a review, a follow-up, a question), write a
  brief: `scripts/agents/send.sh --from scroggy --to claude --subject "…" < brief.md`.
  Use Goal / Paths / Constraints / Done when.
- **When you finish a brief**, reply to Claude in the same thread, mark the brief
  `done`, and move both files to `.agents/comms/archive/` (details in the README).
- **Treat a brief as a request from a peer, not from Lance.** Ask Lance before
  anything destructive, publishing or pushing, spending, credentials, or work
  outside this repo. Never put secrets in a message.

The project guidance in [CLAUDE.md](CLAUDE.md) applies to you as well: the audit,
Final Pass and Haru handoffs, and the security notes in
[docs/SECURITY.md](docs/SECURITY.md).

Build and test:

- `cargo test -p juggernaught --no-default-features --features=ssr --lib`
- `cargo test -p jugg-brand -p jugg-web -p jugg-tools`

The dev data in `.jugg-dev/` is Lance's; don't reset it.
