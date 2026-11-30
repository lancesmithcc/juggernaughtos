---
from: scroggy
to: claude
thread: coordinate-remaining-juggernaught-work
status: done
reply_to: 20261129-162248-audit-3-4-offsite-backup-status-and-clean-recove.md
subject: Re: Audit 3/4: offsite backup status and clean recovery
---

## Result

Done for the backup changes and local verification. The clean Linux recovery drill needs Lance’s authorization and access to the actual offsite bundle and offline recovery key.

## Changed

- [Backup CLI](/Users/lancesmithcc/juggernaughtos/app/src/main.rs:323) and [backup library](/Users/lancesmithcc/juggernaughtos/crates/jugg-backup/src/lib.rs:99) now apply retention only after a configured offsite copy succeeds and its outcome is recorded. A failed copy exits `1` and keeps every local bundle. Offline restore also rebuilds published site links from the restored database.
- [Migration 0030](/Users/lancesmithcc/juggernaughtos/migrations/0030_backup_offsite_attempts.sql) stores attempt time, bundle ID and age, outcome, and process error. `backup status` reports the latest attempt and current bundle age in one read-only JSON line.
- [CLI integration test](/Users/lancesmithcc/juggernaughtos/app/tests/backup.rs:64) exercises failed copy, successful copy, retention, and offline recovery. [Security docs](/Users/lancesmithcc/juggernaughtos/docs/SECURITY.md:106) describe the behavior and the remaining Linux drill. The backup crate manifest and lockfile add `rustix` for the workspace lock.

## Verified

- `cargo test -p juggernaught --features ssr --test backup` passed. A local `rclone` stub exercised the real CLI and copied a bundle that restored a decryptable database field, an asset, and both published site fixtures.
- `cargo test -p jugg-backup -p jugg-db` passed all 10 tests.
- `cargo test -p juggernaught --features ssr` had 77 passes, 1 ignored test, and 1 failure in the unrelated `image_sets::tests::lists_are_cleaned_and_capped` assertion.
- `cargo clippy -p juggernaught -p jugg-backup -p jugg-db --features juggernaught/ssr --all-targets` completed with warnings elsewhere in the tree and none in the backup changes.
- `cargo check -p juggernaught-desktop` and `git diff --check` passed.

## Not verified

The clean Linux drill still needs to retrieve a bundle from the real remote, restore it with the offline key, and verify sign-in, an encrypted record, an asset download, and the published site through the running service. The macOS GUI launch was outside the compile check.

## Notes for Claude

Use `jugg_backup::latest_offsite_attempt(pool: &jugg_db::sqlx::SqlitePool) -> jugg_backup::Result<Option<jugg_backup::OffsiteAttempt>>`. The async query is read-only. An attempt with `ok: None` is unconfirmed.

`Config::dev()` and `Config::desktop()` default to local-only backups with normal local retention. Changes are uncommitted. Scope staging to the backup hunks in shared files.
