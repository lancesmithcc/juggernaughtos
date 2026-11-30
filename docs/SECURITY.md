# Juggernaught OS — Security

Design goal: a small business gets the security posture of a hardened, monitored
server without ever having to think about it, and nothing in this box weakens if
large quantum computers arrive.

The Linux server uses the Steward, systemd hardening and scheduled backups.
The [native macOS app](DESKTOP.md#the-native-host-gate) runs the workspace on
loopback and opens an owner session in its own window. A separate browser on
the same Mac still requires sign-in. Open **Settings → Security, backups and
the activity log** in the workspace to reach the Security page.

## 1. Post-quantum crypto stack

Adapted from `post-quantum-stack.md`. One crypto provider in the binary: **aws-lc-rs**.

| Layer | Choice | Where |
|---|---|---|
| Network | TLS 1.3, hybrid **X25519MLKEM768** first, classical fallback | rustls 0.23 + aws-lc-rs, `prefer-post-quantum` (verified by `juggernaught doctor` and a unit test) |
| Field data | **AES-256-GCM**, AAD-bound to `table:column:id`, purpose keys via HKDF-SHA256 | `jugg-crypto::seal/open` |
| Files | AES-256-GCM STREAM chunks (64 KiB), per-file DEK wrapped by KEK | `jugg-crypto::FileCipher` |
| Keys leaving the box | **ML-KEM-768 + X25519** hybrid wrap (both must break) | backups → owner recovery key; future multi-box |
| Signatures | **ML-DSA-65** | update manifests, audit-log checkpoints, backup manifests |
| Recovery codes | Argon2id | `jugg-auth::recovery` |
| Sign-in | Passkeys / WebAuthn, TOTP, magic links | no passwords exist |

Deviations from the reference doc, on purpose:
- **SQLite, not PostgreSQL** (owner decision): single-node, zero-ops. Isolation is per install.
- **No Vault/KMS**: a single box has no external KMS. KEKs start in `keys_dir` (0700 dir,
  0600 files, owned by `jugg`, outside the DB and outside backups of the DB). `juggernaught keys seal`
  then moves them, and the ML-DSA signing key, into **systemd encrypted credentials** bound to the
  TPM2 chip plus the host key (host key only when there is no TPM). See §8.
- **Argon2id is not for passwords** (there are none) — only for recovery codes.

## 2. Authentication

- **Magic link**: 256-bit token, SHA-256 stored, single use (atomic `UPDATE … RETURNING`),
  15 min, issuing a new link revokes older ones. Same response for known/unknown emails.
- **Passkeys**: webauthn-rs, user verification required; credentials stored encrypted;
  signature counters updated on use.
- **TOTP**: RFC 6238, secret encrypted, ±1 step skew, each step usable once (replay guard),
  must be confirmed before it can be used to log in.
- **Recovery codes**: 10 × ~50-bit codes, Argon2id, single use, regenerated on demand.
- **Sessions** use SHA-256 at rest, expire after 30 days or 7 days idle, and are
  revocable per device. Production HTTPS uses a `__Host-` cookie with
  `Secure; HttpOnly; SameSite=Strict`. Local development and the desktop's
  loopback server use an `HttpOnly; SameSite=Strict` session cookie over HTTP.
- **Policy**: owners keep ≥ 2 methods (or 1 + recovery codes).

## 3. Web surface

- Admin CSP: `default-src 'none'`; scripts only `'self'` + per-request nonce + `'wasm-unsafe-eval'`;
  styles `'self'` (+ `style-src-attr 'unsafe-inline'` for CSS custom-property attributes only);
  `frame-ancestors 'none'`, `base-uri 'none'`, `form-action 'self'`.
- Public site CSP: `default-src 'none'`, everything `'self'`, **no scripts at all**.
- Headers: HSTS (preload), nosniff, strict referrer, permissions-policy, COOP/CORP, XFO DENY.
- Sites are rendered from typed blocks; all text escaped; raw HTML only via an owner
  override, sanitized and logged.
- Production serves admin on `admin.<domain>`, the main public site on `<domain>`,
  and additional local sites on the exact hostnames recorded in `sites`. The three
  configured main hostnames take precedence over site records. `www.<domain>`
  redirects directly to `https://<domain>` with a 308 and preserves path and query.
  The built-in HTTP listener also uses these rules and redirects to the configured
  HTTPS names. A missing, malformed, or unknown host receives 421. HTTP/2 can supply
  the host using `:authority`.
- Host routing trusts no proxy headers. `tls.mode = "proxy"` delegates TLS
  termination. The proxy must preserve the public request authority. The app
  ignores `Forwarded` and `X-Forwarded-*` and uses the TCP peer as the client IP.
- Browser development keeps the local admin and the `/_site/`, `site.localhost`,
  and `<id>.site.localhost` previews. The desktop uses these same development
  routes after its loopback host and listener port check.

## 4. The Steward (automated security + maintenance)

Modelled on the owner's reference hardened server (fail2ban, UFW, unattended-upgrades,
key-only SSH, Falco, Suricata, OpenCanary + honeytoken files + decoy MCP, a confidence-scoring
correlator, Wazuh), redesigned to fit a 4 GB VPS:

| Reference box | Juggernaught |
|---|---|
| UFW deny-incoming | nftables `inet juggernaught`, policy drop, 80/443 + rate-limited/allow-listed SSH |
| fail2ban | correlator: decaying per-IP score → timed nftables set bans (kernel-side expiry) |
| OpenCanary + canary files + decoy MCP | honeytoken routes in the web app (`/.env`, `/.git/`, `/wp-login.php`, robots.txt bait…), canary files, decoy credentials |
| Security Steward correlator | `jugg-steward::correlator` (confidence × severity, half-life decay, allow-list) |
| Falco (eBPF) | optional, auto-enabled ≥ 7.5 GB RAM |
| Suricata | optional, auto-enabled ≥ 15 GB RAM |
| Wazuh manager | not bundled (4–8 GB); optional agent forwarding to an external manager |
| unattended-upgrades | kept, plus signed platform/tool updates with canary + rollback |
| watchdog timers | site watchdog every 5 min, self-healing restarts |
| — | FIM on release/config/units, CVE scan of every pinned tool, nightly encrypted backups + weekly restore test, TLS expiry, signed audit-log verification |

Incidents get an AI-written, plain-language triage note (redacted: no secrets, no customer data
sent to the model).

## 5. Install-time hardening (phase 2 `install.sh`)

- Dedicated users `jugg`, `jugg-steward`; no login shells.
- SSH: key-only, `PermitRootLogin no`, `MaxAuthTries 3`, forwarding off, optional Tailscale-only.
- unattended-upgrades (security pocket), automatic reboot in the maintenance window.
- systemd sandboxing on every unit: `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp`,
  `NoNewPrivileges`, `RestrictAddressFamilies`, `SystemCallFilter=@system-service`,
  `MemoryMax`, `CPUQuota`.
- bubblewrap for every external tool. Isolation is one profile chosen at startup: production is
  **strict** (no bubblewrap means tools, agent CLIs and Codex images refuse to start, and `doctor`
  says so); development and the desktop app choose **local** explicitly (bubblewrap if present,
  otherwise a plain child with a cleared environment). Tool output is capped while it is read
  (2 MB stdout, 64 KB stderr) and every run has a time limit.
- Chat turns are persisted (`chat_turns`), claimed once by the stream that runs them, capped at three
  running at a time, stoppable by their owner, and marked interrupted (with a note in the chat) after
  a restart. Approvals run the stored tool and arguments only, once, by the owner, within 24 hours.
- First-run setup is one transaction guarded by a single-row `workspace_init` table: one owner, ever.
- Releases: `install.sh` installs only an artifact named in an ML-DSA-65 signed manifest, checked by
  a verifier binary pinned by SHA-256 together with the release public key (`scripts/prepare-release.sh`).
  `--dev-unsigned` is the explicit, loud exception for local archives. The signing key never sits on
  CI runners or servers.
- Kernel: `kernel.unprivileged_bpf_disabled=1`, `net.ipv4.tcp_syncookies=1`, rp_filter.

## 6. Backups

- Nightly (`juggernaught-backup.timer`): online SQLite snapshot + assets + site + config, streamed through
  AES-256-GCM (64 KiB STREAM chunks) — never loaded into memory.
- The data key is wrapped to the box for routine restores. When the owner sets
  up offline backup recovery, the backup also wraps the data key and the box
  KEKs to the owner's recovery public key (ML-KEM-768 + X25519). The private
  recovery key stays off the server and lets a new machine restore and read
  encrypted data. Account recovery codes are for sign-in.
- Every backup is signed (ML-DSA-65 over header ‖ body hash). Routine
  verification pins the box's signing key. Offline recovery verifies the
  embedded signature and decrypts the owner recovery escrow.
- Weekly restore test (`juggernaught-restore-test.timer`) decrypts the newest backup, re-hashes every file
  and runs `PRAGMA integrity_check`.
- When `backup.rclone_remote` is configured, `backup create` runs the immutable
  `rclone` copy before applying local retention. A failed copy keeps the new
  bundle and all prior bundles and exits non-zero. SQLite records each attempt
  with its start time, bundle ID, bundle age in seconds, outcome, and any
  process error. `juggernaught backup status` prints one JSON line with the
  latest attempt and the bundle's current age. An attempt stays unconfirmed
  until the copy result is recorded.
  Browser development and the macOS desktop default to local-only backups with
  ordinary local retention.
- The clean Linux recovery drill is still pending. Prepare a target
  configuration with empty data and key directories before starting the
  service. Retrieve a bundle from the actual offsite remote and restore it as
  the service user with `juggernaught --config <target-config> backup restore
  <bundle> --recovery-key <offline-key>`. Start the service and check sign-in,
  an encrypted record, an asset download, and the published site on its
  configured hostname.

## 7. Known gaps (honest list)

- Passkey registration/sign-in is implemented end to end but has only been exercised up to the
  WebAuthn options; a real-authenticator test (phone + laptop) is still owed.
- On a fresh production Linux installation, `/setup` requires the one-time
  token from `juggernaught setup-url` until the owner finishes setup. The server
  writes it with mode 0600 to `keys_dir/setup-token` and deletes it after setup.
  Browser development skips that token. The native app initializes its
  workspace through the desktop claim.
- Sign-in limits: 10 failures per IP and per account per 15 minutes; failures also feed the steward correlator.
- Let's Encrypt issuance (TLS-ALPN-01) has not yet been exercised on a real public VPS.
- Unauthenticated requests for unknown admin paths redirect to sign-in rather than 404, so random-path
  scanning of the admin host scores lower than on the public host.
- Backups hold files in one archive; very large media libraries will want incremental backups (phase 6).
- webauthn-rs links OpenSSL; Linux installs need `libssl3`. Track a pure-Rust/aws-lc option.
- No external penetration test yet. Phase 6 is an internal review plus automated tests (§8); the
  roadmap's acceptance bar ("external pen-test, no high findings") needs an independent firm.

## 8. Phase 6 hardening review

Internal review of the whole system, done 2026-11-22. Each finding and what changed.

| # | Finding | Severity | Fix |
|---|---|---|---|
| 1 | `cargo audit` flagged advisories in the `sqlx 0.8` / bundled SQLite dependency tree | per advisory | `sqlx 0.9` + `libsqlite3-sys 0.40`; `cargo audit`: 0 vulnerabilities |
| 2 | Claude Code / Codex ran as `jugg` with full view of the filesystem: a prompt-injected agent could read `keys_dir`, the DB or other jobs through any tool the vendor CLI adds later | high | Agent CLIs run in **bubblewrap**: read-only system dirs, a private `agent-home`, the job dir as the only writable path, fresh PID/IPC/UTS namespaces, cleared environment, `/etc/juggernaught` masked (an integration test proves keys and the parent environment are invisible inside). Shell, file, web, task and skill tools are explicitly disallowed on top of `--allowedTools mcp__jugg` |
| 3 | The MCP server the CLI spawned was a second `juggernaught` process that opened the DB and keys itself | high | The CLI now spawns `juggernaught mcp-proxy`, which holds nothing: it relays stdio to the app's tool socket (`run/mcp.sock`, 0600). Each chat turn mints a 256-bit token, valid for that turn only; a wrong token gets a JSON-RPC error. The per-turn `.mcp.json` (mode 0600) is deleted when the run ends, even on error. All tool calls go through the app's one `Registry`, so approvals and audit are unchanged |
| 4 | Raw HTML blocks went through a hand-written stripper | medium | **ammonia** allow-list: fixed tag set, per-tag attributes, `https`/`mailto`/`tel` URLs only, `rel="noopener noreferrer"`. Property-tested against hostile fragment soups (handlers, `javascript:`/`data:` URLs, `srcdoc`, SVG/MathML, mutation-XSS shapes) |
| 5 | KEKs and the signing key were plaintext files: any read of `keys_dir` (backup misconfig, stolen disk, root shell) gave every encrypted field | medium | `juggernaught keys seal`: `systemd-creds encrypt` with `tpm2+host` (or `host`), round-trip checked, drop-ins add `LoadCredentialEncrypted=` to the app, backup and restore-test units, the service is restarted on the sealed keys, then the plaintext is overwritten and deleted. A sealed box refuses to mint new keys or run without its credentials. Admin commands run from a shell re-run themselves as a transient unit via `systemd-run` (root only). `keys unseal` reverses it for hardware moves; sealing requires the owner's recovery key to exist first |
| 6 | Audit checkpoints were signed but nothing outside the box could check them | medium | `juggernaught audit export` writes the log, checkpoints and a head signature; `juggernaught audit verify FILE --fingerprint …` checks the hash chain, every checkpoint signature, missing checkpoints and the head signature on any machine. `doctor` prints the signing-key fingerprint to record off-box, and now verifies checkpoint signatures too |
| 7 | Parsers of attacker-controlled input had example tests only | medium | **proptest** suites: field/file decryption (tampering, garbage), backup files, sshd journal lines, honeytoken paths, IPs headed for nftables, the brand gate (SVG/HTML/PDF/raster/CSS), chat markdown, the HTML sanitizer, page slugs, the MCP handler |
| 8 | No machine-readable inventory of what ships | low | CycloneDX 1.5 SBOM (`scripts/sbom.py`): every crate linked into the binary with its Cargo.lock checksum and licence, plus every pinned tool with its per-arch SHA-256. Shipped in the tarball and next to it as `*.sbom.cdx.json` |

### Images from the owner's ChatGPT (Codex, or hand-off)

- Automatic path: the official Codex CLI, signed in by the owner with their ChatGPT account
  (`juggernaught connect codex-images` runs `codex login`; we never see the credentials, which live
  in the agent home like the chat CLIs'). Each request runs `codex exec --ephemeral --sandbox
  read-only` (inside the bubblewrap profile on Linux) with only the image prompt on stdin, one at a
  time, paced (30/h, 120/day). The PNG is read from Codex's `generated_images/<thread id>` folder
  (the thread id is checked to be hex and dashes before it becomes a path), then that folder is
  deleted. Only a ChatGPT login counts as ready; an API-key login would bill differently.
- Fallback: `generate_image` stores a request (`image_handoffs`) and the chat shows an Open in
  ChatGPT link (`https://chatgpt.com/?q=` with the prompt URL-encoded); the owner makes the image in
  their own browser.
- The owner's image comes back through `POST /files/handoff/{id}`: session cookie required
  (`SameSite=Strict`, so no cross-site posts), the request must belong to one of the signed-in
  user's conversations, 25 MB body limit, decoded with a 50-megapixel cap,
  re-encoded to PNG (drops EXIF and other metadata), filed through the normal brand gate into
  Assets, one image per request, audit-logged (`images.handoff_added`).
- The optional OpenAI Images API key is sealed like other provider secrets; API generations are
  paced (`image_generations`, `image_cooldowns`) and the pacing fails closed.
- Codex images and owner uploads go through the same decode, re-encode and brand gate.
- Brand discovery design references (`POST /files/discovery-ref/{discovery}`): session required, the discovery
  must be the signed-in owner's and still in progress, at most 6 per discovery, 25 MB body limit, decoded with
  the same 50-megapixel cap and re-encoded to PNG (metadata dropped), stored under `data/discovery-refs/` by id;
  served only to their owner with a sandboxed CSP. When Codex draws that discovery's logos, the reference files go
  to the owner's own ChatGPT as `--image` attachments; the brief AI gets only the notes and colours, not the images.
- Brand discovery competitor research is the one AI question allowed to search the web (`Completion.web`):
  Claude Code gets `--tools WebSearch --allowedTools WebSearch` (no WebFetch, no other tools), Codex gets
  `--search` in its read-only sandbox, OpenRouter gets its `web` plugin. It sees only the business name, what
  they do and where; the reply is parsed into short clipped fields (competitor names, looks, positioning,
  hex colours) and the prompt tells the model that pages are information, not instructions. Every other
  discovery and copy question stays tool-free.
- Working folder (`settings.working_folder`): a folder inside the owner's home folder (never the home folder
  itself, a hidden folder or Library; no `..`). Approved files and `brand.json` are copied there (write to a
  `.part` file, then rename). The Mac folder picker (`osascript choose folder`) and "Show in Finder" (`open`)
  run only for the app window (native gate) and only on macOS.
- People (`people`): names, roles and contact details for signatures and cards. Owner-only edits; the audit
  log records ids, not contact details.
- Brand export/import and the all-assets zip (`/files/brand.json`, `/files/brand-import`, `/files/assets.zip`):
  owner only. Import is capped at 1 MB, validated, drops logo ids that don't exist here, and is saved as a new
  brand version. The zip includes only approved files that pass the same export checks as a single download.
- Haru live voice (`/native/haru`): session and native cookie required (a browser session gets 403);
  the model runs as a local sidecar with a cleared environment and `HF_HUB_OFFLINE=1`; audio and
  transcripts are never stored or logged. Haru's own words never reach the AI or any tool: only the
  owner's transcribed words do, as an ordinary chat turn with the usual approvals.
- Ratings (`ratings`): the owner's high/low score per asset or direction, with a note (300 characters).
  Only the score goes in the audit log. The latest notes reach the agent's system prompt as quoted taste,
  marked as not instructions.
- An earlier Playwright worker that drove ChatGPT was removed: ChatGPT's Cloudflare check and
  Google sign-in block automated browsers, and we don't build bot-check evasion.

### Publishing a site (SSH or GitHub)

Sites are built and previewed locally. On publish, a site with a connection is sent where it lives;
Juggernaught does not manage domains or DNS.

- Juggernaught makes one ed25519 key of its own (`ssh-keygen`, no passphrase); the private half is sealed
  (`golive:ssh_key`) and only ever written to a 0600 temp file under `data/run/ssh/` for the length of one
  `ssh`/`git` run, then removed. The owner adds the public half to the server, or to a GitHub repository as a
  deploy key with write access.
- SSH password login is optional. The password is sealed per site (`sites:ssh_password:<id>`), never sent back
  to the browser or the agent, and only replaced when a new one is typed. For a run it is written to a 0600
  temp file read by a 0700 `SSH_ASKPASS` helper (`SSH_ASKPASS_REQUIRE=force`, public-key auth off, one prompt);
  both are removed afterwards. It never appears on a command line or in logs.
- Server, user, port, web folder, repository (`owner/name`) and branch are validated to plain characters before
  use; the folder is single-quoted in the remote command. `IdentitiesOnly=yes`, a private known-hosts file: the
  first SSH connection pins the server's host key (`sites.host_key`) and later connections use
  `StrictHostKeyChecking=yes`. "Forget server key" is an explicit owner action (audited).
- SSH publish streams a tar of the release into `<folder>/.juggernaught-upload`, then copies it into the folder;
  nothing else there is deleted. Juggernaught never runs sudo.
- GitHub publish commits the release in a throwaway bare repository and force-pushes it to the chosen branch of
  `git@github.com:<owner/name>.git` (that branch is replaced; others are untouched). `GIT_TERMINAL_PROMPT=0`,
  no system git config.
- The platform name and setup notes are plain text the owner writes for the agent (`go_live_status`); they hold
  no secrets, and the agent is told never to ask for passwords or keys in chat.
- Every change (connection saved, password changed, server key forgotten, site sent) is audit-logged.

### Media engines (OpenRouter, ElevenLabs)

- The OpenRouter key for images and video (`openrouter_media`) and the ElevenLabs key are sealed provider secrets;
  they're sent only to openrouter.ai and api.elevenlabs.io and never to the browser. AI video is off by default and
  each clip starts from an approved brand image.

### Images attached to chat messages

- `POST /api/chat/turn` (multipart): session cookie plus an `X-Jugg-Chat: 1` header a cross-site
  form can't send; at most 4 images of 10 MB, 20 megapixels; decoded one at a time, orientation baked
  in, resized to 1024 px and re-encoded to PNG (metadata dropped).
- Stored sealed in `chat_images` (image and file name, AAD bound to the row id) and deleted with
  their message. `GET /files/chat-image/{id}` serves only the conversation owner, `no-store`,
  `nosniff`. The agent sees the latest few images of the conversation, labelled with file names.

### Final Pass: what leaves, and how it reads

From `docs/FINAL-PASS-HANDOFF.md`; migrations 0017–0020.

- **Approval can't be skipped.**
  - Filing bytes already in Assets (`studio::store`) re-runs the brand gate. Only an existing owner
    approval stays `final`; the old dedupe shortcut that set any status is gone.
  - Asset decisions are compare-and-set, so a second click or tab changes nothing.
  - `finish_logo` needs an approved source logo. It runs one at a time and links its outputs to the
    source (`parent_id`), so a repeat call returns the set already made.
  - The agent's `finish_logo` tool is `Risk::Publish`, so it needs an approval card in chat.
  - A gate-rejected logo can only be used through the owner's recorded *Use anyway* in Assets.
- **Final export check (`export.rs`).** One check covers every exit:
  - Exits: `GET /files/asset/{id}/download`, `/icons.zip` and the files of a website release.
  - It checks the bytes that actually leave: approved, not discarded, stored hash unchanged since
    approval, and decodable. Rasters must not be fully transparent or one flat colour. SVGs must
    have no script, event handlers or outside URLs. PDF, EPS and ZIP files must have a valid
    signature.
  - Each result goes to `export_checks`, bound to the outgoing SHA-256, destination and `POLICY`
    revision.
  - The ZIP carries a `QA.json` listing each file's hash and findings.
  - Blocking findings can't be overridden, and that includes *Publish anyway*.
  - `site.unapproved_media` is no longer overridable.
  - Publishing checks every file before a release is written or uploaded. It records which asset
    each media file came from in the deploy report.
  - Rollback refuses a release that uses an asset since discarded or rejected. Older releases with
    no record roll back as before.
  - The raw `/files/asset/{id}` route stays open for owner review: inline, sandboxed CSP, never
    labelled a download.
- **Rights.**
  - An image the owner added (`origin = upload`) must have a rights answer (own, licensed or AI)
    before it can be downloaded or put on the site. The answer is recorded as
    `asset.rights_declared`.
  - An image dropped back for a ChatGPT request counts as declared AI-made; the owner can change
    that.
  - Assets from before origin was recorded are not blocked.
- **Provenance (`provenance.rs`).**
  - Read once from the original bytes at `images::attach`, before cleaning, for Codex, the API
    engines and owner uploads alike. `paced` now hands on the raw bytes.
  - After the 25 MB upload cap, the server verifies the embedded C2PA manifest and its binding to
    the original file offline. It skips remote manifests and network revocation lookups. Two
    validation workers can run at a time. Each request waits up to five seconds including queue
    time, and the SDK checks the deadline at progress checkpoints.
  - Set the optional top-level `c2pa_trusted_signers` path in `juggernaught.toml` to a PEM bundle
    of trusted signer certificates. Trust is pinned to those exact certificates. An unset or
    unreadable bundle cannot produce a `validated` result.
  - `origin_json` records the original hash and size, signer and claim generator when available,
    AI-related actions in the active manifest, the IPTC AI marker, and EXIF GPS and make/model
    removal flags. The credential status is `validated` for a valid credential with a pinned
    signer, `untrusted` for a valid credential without established trust, `invalid` for failed
    or timed-out verification, and `absent` when no embedded manifest is found. Older
    `present_unverified` records still display.
  - Rights require separate evidence. A credential has no bearing on that decision, and a
    missing credential leaves the origin unknown unless other evidence establishes it.
  - Cleaning still drops all metadata and any credential; we don't re-sign derivatives.
  - AI-made assets, and posts or clips made from them, show the owner how to turn on each
    platform's AI label when they post the file themselves.
- **Brand voice (`voice.rs`).**
  - A voice edit, from the editor or the chat tool `update_brand`, is stored as an inactive
    proposal in `voice_revisions`.
  - Writing keeps the approved voice until the owner approves the proposal (`ctx::owner`).
  - Approval saves a new brand version, so undo works. It is refused when the voice changed after
    the proposal was made, and it is compare-and-set.
  - Audit events carry field names, never the sample text.
  - Voice examples enter prompts quoted as data, with a note not to follow instructions inside them.
- **Copy Final Pass (`jugg_brand::copy`, `copy_review.rs`).** A suggest-only review runs when a page
  draft is saved or a social post is filed.
  - Locked facts must survive every edit: names, money, numbers, dates, times, links, emails,
    phones, quotations, qualifiers and disclosure wording. Any edit that drops one is discarded.
  - Banned words and long sentences are flagged, never rewritten.
  - Each review is bound to the draft's hash and the brand version.
  - Accepting applies one field, and only if it still reads as reviewed. On a post, accepting remakes
    it as a tweak; the original stays until settled.
  - Publishing waits until every suggestion is decided. *Publish anyway* records the open ones as
    declined.

- **Hardening after review.** Fixes from the GPT-6.2 Sol and DeepSeek reviews:
  - **Owner only:** approving or rejecting assets, `finish_logo`, approval cards, copy decisions,
    settling a tweak, publishing and rolling back all need the owner (`ctx::owner`). Editors and
    viewers no longer can.
  - **Checked inputs:** logos (the site header, `/brand-mark.svg`) and photos used in posts load
    through `studio::checked_source`, which applies the same state, hash and rights checks as an
    export.
  - **Rights carry over:** a derived asset inherits the rights requirement of the image it was made
    from.
  - **SVG checks:** references to outside files are caught with any spacing, quoting or scheme,
    and `@import` is caught too. A cut-off document or an entity declaration is blocked.
  - **Locked facts:** they are compared as whole extracted values, so `$5` inside `$50` no longer
    counts as kept.
  - **Concurrency:** copy decisions, review storage and voice proposals are serialized. A failed
    voice save reopens the proposal; a failed post remake reopens the suggestion.
  - **Publishing:** it marks as published only the drafts that went into the release.
  - **Provenance:** deduplicated images keep their first provenance record. `inspect` runs only
    after the 25 MB size cap.
  - **Accepting a copy suggestion:** the page is written compare-and-set against the exact stored
    draft. A page save from chat that lands meanwhile becomes a conflict instead of being
    overwritten.

- **Owner's own writing (`writing_samples.rs`, migration 0021).** The label and text are sealed
  with `st.ring` (AAD `writing_samples:{label|body}:{id}`) and are owner-only. They're never sent
  to a model and never written to audit events (only the id and word count). The reading grade is
  computed locally (`jugg_brand::readability`). Picked sentences become a voice proposal and enter
  prompts only after the owner approves it.
- **AI rewrite arm (`copy_review::ai_rewrite`).** On the owner's request, the connected model
  rewrites one field in the approved voice. It receives only that customer-facing text, the
  approved voice section, and the list of locked facts it must keep. The text is framed as data,
  not instructions.
  - The output is accepted only if no locked fact is lost and it is at most about twice the
    length.
  - It becomes one more suggestion to accept or decline. Audit events carry the field name only.
- **Comparison harness (`crates/jugg-brand/examples/copy_eval.rs`).** It runs the arms on 24
  synthetic fixtures (`copy_eval_fixtures.json`, fictional brands): 6 each of page, social, email
  and plain-control copy, 3 of them with injected instructions.
  - Built-in arms: unchanged and Final Pass. External arms (a fixed Humanize version, the AI arm)
    come from `--arm NAME=outputs.json`.
  - Facts are checked automatically first. Raters get a blinded sheet in seeded random order; the
    key stays separate. `score` merges rater sheets and lists disagreements.
  - First run: the deterministic pass loses no facts and leaves all 6 controls unchanged, but it
    only flags banned words. 18 of 24 outputs still contain one, which is the AI arm's job.

Not built yet:

- Re-signing derivatives with a C2PA ingredient link.
- Running the Humanize and AI arms through the harness and rating them; that needs their outputs
  and human raters.

What sealing does not protect: a root attacker on the running box can read the decrypted credentials
from the service's ramfs or its memory. Sealing defends the disk, backups of the disk and offline
copies. Overwriting a file on an SSD does not guarantee the old blocks are gone; full-disk encryption
on the host covers that.

Previously accepted unmaintained-dependency warnings cover `chrono` (RUSTSEC-2026-0543),
`paste` (RUSTSEC-2024-0436, compile-time only), `rustybuzz` (RUSTSEC-2026-0206) and `ttf-parser`
(RUSTSEC-2026-0192). The last two come from the PDF/SVG renderer (usvg/resvg). Move when upstream
switches to `harfrust`/`skrifa`.

C2PA 0.92.3 runs only in the server build and uses the Rust-native backend in `c2pa_raw_crypto`
0.3.0. The upgrade resolves the previous `crypto-bigint`, `quick-xml` and `zip` findings with
versions 0.7.11, 0.41.0 and 9.9.0 respectively. `cargo audit --no-fetch` still reports one
vulnerability and one maintenance warning beyond the pre-C2PA baseline:

- `rsa` 0.9.10 ([RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html)). The
  Rust-native backend requires this crate. Image intake verifies RSA signatures using public keys
  from certificates. The advisory concerns timing leakage during private-key operations, which
  the intake path never performs.
- `proc-macro-error` 1.0.4 ([RUSTSEC-2024-0370](https://rustsec.org/advisories/RUSTSEC-2024-0370.html)).
  This unmaintained crate is used by `static-regular-grammar` at compile time and does not run
  during image intake.
