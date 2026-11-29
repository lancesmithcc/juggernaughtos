# Juggernaught OS project guidance

**Lance’s note for Claude.** You can hand independent project tasks to Scroggy to save context. Good candidates include research, reviews, test planning, and small, isolated changes. Include the goal, relevant paths, constraints, and completion criteria in the brief. If you don’t have a direct route to Scroggy, ask me to relay the brief.

The route to Scroggy is the mailbox in [`.agents/comms/`](.agents/comms/README.md). Check `scripts/agents/inbox.sh claude` at the start of a session; a hook also shows waiting messages with each prompt. Write a brief with `scripts/agents/send.sh --from claude --to scroggy`, then start Scroggy on it with `scripts/agents/dispatch.sh <file>` (run it in the background; it notifies you when it finishes). Verify Scroggy's work before relying on it.

Read [the Haru desktop voice handoff](docs/HARU-VOICE-HANDOFF.md) before implementing Haru.

Before implementing or planning pre-pilot work, read [the audit handoff](docs/AUDIT-HANDOFF.md). Use its prioritized checklist and acceptance criteria to track the findings through verification. See [the architecture roadmap](docs/ARCHITECTURE.md) for broader project context.

Before implementing custom brand voice or image Final Pass, read [the Final Pass handoff](docs/FINAL-PASS-HANDOFF.md).
