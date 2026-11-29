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
6. **Downloads.** Only from the app's own origin, into `~/Downloads`, never overwriting a file. Download links carry a `download` attribute (and `rel="external"`), or the in-app router would swallow them; pictures open in the in-app viewer instead of replacing the window.
7. **Permissions.** The microphone is allowed only when the window shows one of the app's own admin pages (not `/_preview`, `/_site`, `/files/`, `/pkg/`, `/api/` or `/native/`). Every camera or other permission request is refused (`on_permission_request`). WKWebView ignores the server's `Permissions-Policy`, so this handler is the real gate. `desktop/Info.plist` carries the `NSMicrophoneUsageDescription` macOS asks for.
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
- **No sign-in in the app.** The window is the owner on their own Mac.
  - Redeeming the claim signs the owner in with a session of method `native` (migration `0022`).
  - On first run, it also creates the workspace (named "Juggernaught", owner email `owner@juggernaught.localhost`), then opens brand discovery. There's no setup wizard.
  - Discovery opens by itself only on that first launch (the `onboarding` setting remembers it). After that it's the owner's choice: Brand → **Full Re-Brand** (`/discover?new=1`). Once a brand is chosen, `/discover` without `?new=1` says so instead of starting the quiz.
  - A window page load without a session gets one renewed in place. `/login` and `/setup` send the window to the workspace. Only GET page loads are redirected, never assets or server functions, and never to `//host`.
  - A browser on the same port still needs a real session (`native::tests::router_claim_and_policy`).
  - Anyone signed in to this Mac account can open the app, as with any Mac app. To sign in from a browser too, set a real owner email (`juggernaught owner set-email`) and add a sign-in method in Settings.
- **Sign-in shortcuts.** The desktop runs `Config::desktop()`: development semantics plus restrictions.
  - Tokenless first-run setup and the on-screen sign-in link (with no mail server) work **only in the app's window**. A browser or another local page on the same port gets the normal behaviour: no link shown, and no hint about whether an email has an account.
- **No passkeys in the window.** WKWebView needs an Apple entitlement for them (`api::native_host()`). The login and setup pages hide passkeys there, and setup defaults to authenticator + email. In Settings, "Add a passkey" becomes a note pointing to Safari or Chrome. The "add a passkey" prompt after sign-in isn't shown in the window.
- **Working folder.** The first discovery screen and Settings offer the Mac folder picker; approved files and `brand.json` are copied into the chosen folder (a folder per kind, one sub-folder per logo with its formats).
- **Microphone policy.** Admin pages send `Permissions-Policy: microphone=(self)`. `/_preview`, `/_site`, `/files/`, `/pkg/`, `/api/` and every browser keep `microphone=()`.
- **Voice input** (below).

## Voice input (Haru, first slice)

The chat composer in the app window has a mic button. Browsers never show it, and the transcription route refuses them.

1. **First click** opens the mic (macOS asks once). The button turns red with a level ring and a timer; a second button discards the recording.
2. **Second click** stops recording and closes the mic. The window sends 16 kHz mono WAV (`app/js/voice.js`) to `POST /native/voice/transcribe`. That route needs a session, the native cookie and an `X-Jugg-Voice` header. It checks the WAV (2 minutes at most), runs `whisper-cli` on this Mac (one at a time, 90 s limit) and returns text. Neither audio nor text is stored or logged. See `app/src/speech.rs`.
3. **The text goes into the chat box**, after any words already typed. Only Send starts a turn. Empty, cancelled and failed recordings start none, and cancel leaves the typed draft alone.
4. **Readback.** When the draft sent was dictated, the finished reply is read aloud with macOS's on-device voices (`speechSynthesis`). The reading skips code and web addresses, and says when something is waiting for approval. It never runs while the mic is open, and clicking stop ends it. The next recording needs a fresh click.

**Engine.** The app looks for `JUGG_WHISPER_CLI`, then Homebrew's `whisper-cli` (`brew install whisper-cpp`). It looks for a model in `JUGG_WHISPER_MODEL`, then `<data>/models/whisper/`, `~/.cache/whisper` and `~/.cache/hyperframes/whisper/models`, smaller English models first. With no engine, the mic button explains what is missing and typed chat works as before. `ggml-small.en` transcribes a short request in about 0.3 s on an M4 Max.

**Remaining voice work**

- live partial text while you speak;
- [ ] **Optional Haru-4B live two-way voice in the native desktop app.**
  The first release already supports Whisper dictation into the editable draft and macOS readback.
  Keep the web app unchanged. The configured AI backend continues to propose tool calls, and
  Juggernaught handles execution and owner approvals through its existing flow.
  See the [Haru voice handoff](HARU-VOICE-HANDOFF.md).
- reading back job and approval outcomes that finish after the reply.

Tests:
- `speech::tests` covers the route's gates (no session, native cookie alone, browser session, missing header, bad, short or too big WAV, no engine) with a fake engine, plus the WAV checks. `real_whisper` (ignored) runs the real engine.
- `pages::chat::tests` covers the spoken-reply text.
- Checked by hand: `voice.js` driven by a fake 48 kHz mic in Node produced a valid 16 kHz WAV that whisper transcribed correctly, and cancel closed the mic.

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

A signed `.app`/`.dmg` needs `cargo install tauri-cli --version '^2' --locked`, then `cargo leptos build --release` and `cargo tauri build` in `desktop/`. `tauri.conf.json` bundles `target/site` as the app's `site/` resource. The bundle lands in `target/release/bundle/macos/Juggernaught.app`; copy it to `/Applications`.

**Opened from Finder or the Dock**:
- **No shell PATH.** On start, the app takes PATH from your login shell (`$SHELL -ilc`, 4 s limit), then adds `/opt/homebrew/bin`, `/usr/local/bin` and `~/.local/bin`. That's how it finds `claude`, `codex` (and nvm's `node`) and `whisper-cli`.
- **Logs.** With no terminal attached, logs go to `~/Library/Logs/Juggernaught/desktop.log`.
- **Workspace.** It's `~/Library/Application Support/com.genexmarketing.juggernaught`, unless `JUGG_DEV_ROOT` is set.

## Known gaps

- **Passkeys.** Not offered in the window. A native Touch ID sign-in (LocalAuthentication, then an owner session) would bring them back.
- **Emailed magic links** open in the default browser, so they sign that browser in, not the app. With no mail server, the link shows in the app and works there.
- **Preview content shares the admin origin.** `/_preview` has a script-free CSP today. If previews ever run scripts, move them to their own origin, away from the admin and native cookies.
- **Not done yet:** signing, notarization and auto-update.
- **Mic permission comes from the main frame's URL.** wry passes the handler only the window, not the requesting frame. Previews are same-origin iframes with a script-free CSP, so they can't call `getUserMedia` today. If previews ever run scripts, the move to their own origin (above) covers this too.
