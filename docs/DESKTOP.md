# Desktop app (Tauri)

The desktop app is the whole Juggernaught workspace in one macOS window. It does
not need a server to host it. The public website still has to be published
somewhere else, such as Cloudflare Pages, a static host or a VPS.

## How it works

`desktop/` is a Tauri 2 shell (crate `juggernaught-desktop`):

1. **Start the server in-process.** The shell starts the normal Axum app (`juggernaught::routes::router`) on a random `127.0.0.1` port. It's the same router `juggernaught serve` uses.
2. **Choose the workspace folder.**
   - `JUGG_DEV_ROOT`, when set. Use this to open an existing development workspace such as `.jugg-dev`.
   - Otherwise the app's own data folder, `~/Library/Application Support/com.genexmarketing.juggernaught`.
3. **Mark the window as native.** The window's first page is `/native/claim?t=<one-time token>`. Redeeming the token sets an HttpOnly, SameSite=Strict `jugg_native` cookie in the webview's own cookie store, then redirects to `/`. See `app/src/native.rs`.
4. **No IPC commands.** Tauri still injects its IPC bridge, but the app grants no capabilities (none for remote URLs) and `withGlobalTauri` is off, so the page can't call into the shell.
5. **Links and windows.**
   - Same-origin navigation stays in the window.
   - Other `http(s)`/`mailto` links open in the default browser; any other scheme is blocked.
   - `target=_blank` never makes an unmanaged popup (it would skip these rules). The app's own pages load in the main window.
6. **Downloads.** Only from the app's own origin, into `~/Downloads`, never overwriting a file.
7. **Permissions.** Every camera, microphone or other permission request is refused (`on_permission_request`). WKWebView ignores the server's `Permissions-Policy`, so this handler is the real gate.
8. **Agent bridge.** Agent CLIs call `<exe> mcp-proxy --socket …`, so the desktop binary answers `mcp-proxy` itself. If the data path is too deep for a Unix socket (104 bytes on macOS), the socket moves to the temp dir.
9. **One server per workspace.** Both `juggernaught serve` and the app lock `<data>/run/serve.lock`. A second one refuses to start rather than race the job queue or replace the agent socket.

## The native-host gate

`juggernaught::native::is_native(state, headers)` is true only for requests from the desktop window. It doesn't depend on being on localhost or on being signed in.

| Client | Claim token | `jugg_native` cookie | Native |
| --- | --- | --- | --- |
| Desktop window | Redeemed once at launch | Holds this launch's secret | Yes |
| Browser on the same Mac, same port | Never sees it (refused after first use) | No | No |
| Forged / old cookie | n/a | Wrong secret (new per launch) | No |

What "native" unlocks today:
- **Sign-in shortcuts.** The desktop runs `Config::desktop()`: development semantics plus restrictions.
  - Tokenless first-run setup and the on-screen sign-in link (with no mail server) work **only in the app's window**. A browser or another local page on the same port gets the normal behaviour: no link shown, and no hint about whether an email has an account.
- **No passkeys in the window.** The login and setup pages hide passkeys there (`api::native_host()`); WKWebView needs an Apple entitlement for them. Setup defaults to authenticator + email instead.
- **Microphone policy.** Admin pages send `Permissions-Policy: microphone=(self)`. `/_preview`, `/_site`, `/files/`, `/pkg/`, `/api/` and every browser keep `microphone=()`. The shell's permission handler still refuses the mic until Haru adds a real one.

Also in desktop mode: requests must name `localhost`, `127.0.0.1` or `*.localhost` at the app's port, otherwise 421. That blocks DNS-rebinding pages.

The gate is **not** sign-in: every admin page still needs a session.

Tests:
- `native::tests::router_claim_and_policy` drives the full router: one-time claim, cookie flags, mic policy only for native admin pages, and the Host check (rebinding, wrong port, missing port).
- Checked by hand: the app window hydrates and hides passkeys. A browser on the same port shows passkeys and gets no development link or account hint.

## Build and run

The desktop crate is not a default workspace member: Linux servers lack WebKitGTK, so plain `cargo build` / `cargo test` skip it.

```bash
cargo leptos build            # admin client → target/site
```

Plain `cargo build` and cargo-leptos must render identical HTML, or hydration panics. Two settings keep them identical:
- `LEPTOS_OUTPUT_NAME` is set for every build in `.cargo/config.toml`.
- `disable-erase-components = true` in the workspace's leptos metadata stops cargo-leptos adding `--cfg erase_components` to dev builds.

```bash
cargo run -p juggernaught-desktop
```

```bash
JUGG_DEV_ROOT=$PWD/.jugg-dev cargo run -p juggernaught-desktop
```

The last command opens your existing development workspace instead of a new one. Stop the dev server first, so two servers don't share one database.

A signed `.app`/`.dmg` needs `cargo install tauri-cli --version '^2' --locked`, then `cargo tauri build` in `desktop/`. `tauri.conf.json` bundles `target/site` as the app's `site/` resource.

## Known gaps

- **Passkeys.** Not offered in the window. A native Touch ID sign-in (LocalAuthentication, then an owner session) would bring them back.
- **Emailed magic links** open in the default browser, so they sign that browser in, not the app. With no mail server, the link shows in the app and works there.
- **Preview content shares the admin origin.** `/_preview` has a script-free CSP today. If previews ever run scripts, move them to their own origin, away from the admin and native cookies.
- **Not done yet:** signing, notarization, auto-update and a microphone usage string (`NSMicrophoneUsageDescription`, needed before Haru).
