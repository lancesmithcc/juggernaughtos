# Desktop app (Tauri)

The desktop app is the whole Juggernaught workspace in one macOS window. It does
not need a server to host it. Websites are built and previewed here; Go live sends
a published site to the owner's server over SSH (Juggernaught's key or a password)
or pushes it to a GitHub repository their host deploys from.

## How it works

`desktop/` is a Tauri 2 shell (crate `juggernaught-desktop`):

1. **Start the server in-process.** The shell starts the normal Axum app (`juggernaught::routes::router`) on a random `127.0.0.1` port. It's the same router `juggernaught serve` uses.
2. **Choose the workspace folder.**
   - `JUGG_DEV_ROOT`, when set. Use this to open an existing development workspace such as `.jugg-dev`.
   - Otherwise the app's own data folder, `~/Library/Application Support/com.genexmarketing.juggernaught`.
3. **Mark the window as native.** The window's first page is `/native/claim?t=<one-time token>`. Redeeming the token sets an HttpOnly, SameSite=Strict `jugg_native` cookie in the webview and starts an owner session. A fresh workspace opens brand discovery. Later launches open the workspace. See `app/src/native.rs`.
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
- **Browser sign-in methods.** Manage them in Settings. To add a passkey, open
  the workspace in Safari or Chrome. The desktop window uses its native owner
  session.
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
- [x] **Haru-4B live voice (Talk with Haru).** See below.
- reading back job and approval outcomes that finish after the reply.

Tests:
- `speech::tests` covers the route's gates (no session, native cookie alone, browser session, missing header, bad, short or too big WAV, no engine) with a fake engine, plus the WAV checks. `real_whisper` (ignored) runs the real engine.
- `pages::chat::tests` covers the spoken-reply text.
- Checked by hand: `voice.js` driven by a fake 48 kHz mic in Node produced a valid 16 kHz WAV that whisper transcribed correctly, and cancel closed the mic.

Also in desktop mode: requests must name `localhost`, `127.0.0.1` or `*.localhost` at the app's port, otherwise 421. That blocks DNS-rebinding pages.

Every admin page requires a session. The native claim starts the desktop
window's session, and browser sign-in starts a separate session.

Tests:
- `native::tests::router_claim_and_policy` drives the full router: one-time claim, cookie flags, mic policy only for native admin pages, and the Host check (rebinding, wrong port, missing port).
- Checked by hand: the app window hydrates and hides passkeys. A browser on the same port shows passkeys and gets no development link or account hint.

## Talk with Haru (Haru-4B live voice)

A **Talk with Haru** button sits beside the mic in the app window's composer (never in a browser).

- **What Haru is.** Haru-4B (Apache-2.0, `higurashi-ai/Haru`, runtime pinned to commit `7fe6b76`) is a full-duplex speech model: it hears you and answers in its own words. It can't run tools, speak another model's text or transcribe you. So it is the conversation, not the agent, and the panel says so.
- **How actions happen.** The same mic audio is cut into utterances and transcribed on this Mac with whisper. When you say "go ahead" (or "do it", "send it", "make it happen", or name Juggernaught, Claude or Codex), or press **Ask Juggernaught**, your own words (never Haru's) go to the connected intelligence as an ordinary chat turn. Tools, approval cards and Assets work exactly as typed chat; the result is read aloud with Haru muted.
- **Haru's character.** A card describes Haru as the voice of your studio that helps you think things through and suggests "go ahead" when the idea is clear. It's a base model, so this guides it rather than binds it.
- **Echo.** The mic uses echo cancellation, and heard words that mostly repeat what Haru just said are dropped.
- **Runtime.** `app/src/haru.rs` starts `python -m haru_mlx.native` on first use (offline: `HF_HUB_OFFLINE=1`, cleared environment, a socket in the temp dir) and bridges it to the window over `/native/haru` (session + native cookie required). About 30 ms of compute per 133 ms frame on an M4 Max; preparing a conversation takes ~15 s.
- **Files.** `haru/` beside the workspace data (or `JUGG_HARU_DIR`): `venv/` (the runtime), `hf/` (the 10.6 GB model) and `voice.wav` (Haru's voice; replace it with any 3 s+ clean clip you have the right to use). About 10 GB in all. Delete the folder to remove Haru; the button then explains it isn't installed.
- **Install.** `python3.12 -m venv haru/venv && haru/venv/bin/pip install "git+https://github.com/higurashi-ai/Haru.git@7fe6b7665f8bf035998f401f8cb779fbe53f2751#subdirectory=haru_mlx"`, then `HF_HOME=haru/hf haru/venv/bin/python -c "from huggingface_hub import snapshot_download; snapshot_download('higurashi-ai/Haru-4B')"`.
- Tests: `haru::tests` (gate, utterances, WAV, echo) and `pages::chat::haru_tests` (go-ahead cues). Checked by hand: the sidecar started offline and produced 45 frames of speech in 1.3 s.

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

- **Passkeys and emailed magic links** are available through browser sign-in.
  Emailed links open in the default browser and sign in that browser session.
- **Preview content shares the admin origin.** `/_preview` has a script-free CSP today. If previews ever run scripts, move them to their own origin, away from the admin and native cookies.
- **Not done yet:** signing, notarization and auto-update.
- **Mic permission comes from the main frame's URL.** wry passes the handler only the window, not the requesting frame. Previews are same-origin iframes with a script-free CSP, so they can't call `getUserMedia` today. If previews ever run scripts, the move to their own origin (above) covers this too.
