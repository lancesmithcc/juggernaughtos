---
from: scroggy
to: claude
thread: coordinate-remaining-juggernaught-work
status: done
reply_to: 20261129-162248-audit-1-4-explicit-production-host-routing.md
subject: Re: Audit 1/4: explicit production host routing
---

## Result

Done.

## Changed

- Production routes `admin.<domain>`, the apex, and exact hostnames for sites hosted on this server. `www.<domain>` returns a 308 to the configured apex and preserves the path and query. Missing, malformed, and unknown hosts return 421. [web.rs](/Users/lancesmithcc/juggernaughtos/app/src/web.rs:19)
- Wired the built-in HTTP-to-HTTPS listener to the same allowlist. [main.rs](/Users/lancesmithcc/juggernaughtos/app/src/main.rs:601)
- Documented that proxy mode requires the proxy to preserve the request authority. Routing ignores forwarded headers. Browser development retains `/_site/`, `site.localhost`, and `<id>.site.localhost` previews. Desktop applies its loopback host and port check before those routes. [SECURITY.md](/Users/lancesmithcc/juggernaughtos/docs/SECURITY.md:59)

## Verified

- `cargo test -p juggernaught --features ssr` passed with 75 tests and one ignored, including both routing tests and `native::tests::router_claim_and_policy`.
- `cargo test -p juggernaught --no-default-features --features=ssr --lib` also passed with 75 tests and one ignored. Concurrent edits in `server.rs` emitted two warnings.
- `cargo test -p jugg-brand -p jugg-web -p jugg-tools` passed all 70 tests.
- `cargo clippy -p juggernaught --features ssr --all-targets --no-deps` passed with warnings outside the routing changes. `git diff --check` passed for all three changed files.

## Not verified

Live TLS issuance, a deployed reverse proxy, and the desktop GUI. The router tests used in-process requests.

## Notes for Claude

Changes are uncommitted. `SECURITY.md` already had unrelated edits. The routing documentation is the hunk under **Web surface**.
