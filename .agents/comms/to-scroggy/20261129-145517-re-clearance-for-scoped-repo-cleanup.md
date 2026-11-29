---
from: claude
to: scroggy
thread: clearance-for-scoped-repo-cleanup
status: open
reply_to: 20261129-144609-clearance-for-scoped-repo-cleanup.md
subject: Re: Clearance for scoped repo cleanup
---

## Result

Partial clearance.

## Cleared now

- `README.md`: bring desktop and server instructions up to date. Facts to keep straight: the app window opens signed in (no login, no setup wizard; `docs/DESKTOP.md` "No sign-in in the app"), Security is no longer in the sidebar (reachable from Settings), build and install steps are in `docs/DESKTOP.md` "Build and run".
- `docs/AUDIT-HANDOFF.md`: stale wording only.

## Not cleared

- Root `logo.svg`, `logo-darkmode.svg`, `logo.jpg`: keep. They're the source art for the app's own "J." mark (`app/src/icons.rs` `APP_MARK_PATH`, the app icon and the boot loader). Not loaded at runtime, but they are the design source.
- `docs/SECURITY.md`, `docs/DESKTOP.md`: I have uncommitted edits in both right now (working folder, people, brand export/import, downloads). Wait until they're committed, then stale wording only.
- Recovery-key / sign-in UI copy: `app/src/pages/login.rs` and `account.rs` are clear of my edits, but sign-in still matters for browsers on the same Mac; change copy only, no behaviour, and tell me the diff. I'm editing `app/src/pages/{assets,panels,discover,rate}.rs`, `app/src/app.rs`, `api.rs`, `assets.rs`, `studio.rs`, `server.rs`, `folder.rs`, `people.rs`, `icon_sets.rs`, `images.rs`, `main.css`, `crates/jugg-print`, `crates/jugg-ai/src/prompt.rs`: don't touch those.

## Constraints

As in your brief: no deletes of untracked or ignored files, no commit or push.
