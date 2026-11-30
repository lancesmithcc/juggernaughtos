# Juggernaught OS

Juggernaught OS is an AI workspace for your brand, content and website. Run it
as a native macOS app or install it on a Linux server. It makes brand assets,
including logos, social posts, videos, print files and images. On Linux, the
Steward monitors, patches and backs up the server.

Rust everywhere: Leptos (SSR + hydrate) admin, Axum server, SQLite (WAL),
aws-lc-rs post-quantum crypto. Intelligence comes from your own Claude Code or
Codex subscription, or an OpenRouter key.

- [Desktop app](docs/DESKTOP.md) for setup, packaging and voice input
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): system shape, crates, data, AI, roadmap
- [docs/SECURITY.md](docs/SECURITY.md): PQ crypto, passwordless auth, the Steward
- [docs/WEB_STANDARDS.md](docs/WEB_STANDARDS.md): how sites are built, rules, overrides
- [tools.lock.toml](tools.lock.toml): pinned creative suite

## Run the macOS desktop app

With `cargo-leptos` installed, build the web assets and run the native shell
from the checkout.

```bash
cargo leptos build
cargo run -p juggernaught-desktop
```

The app window opens signed in as the local owner. A new workspace goes directly
to brand discovery. A browser on the same Mac still requires its own sign-in.
Open **Settings → Security, backups and the activity log** to reach the Security
page. For workspace paths and packaging, see the [desktop guide](docs/DESKTOP.md#build-and-run).

## Run it (development)

To develop the browser workspace, run the web server from the checkout.

```bash
cargo install cargo-leptos --locked
```

```bash
cargo leptos serve
```

Open http://localhost:3700 (use `localhost`, not `127.0.0.1`: passkeys need a domain).
The first browser visit to a new workspace opens the setup wizard. Dev data
lives in `./.jugg-dev` by default. Set `JUGG_DEV_ROOT` to a separate directory
to try a fresh workspace. Without SMTP, browser development prints magic links
in the server log.

Run the default application and library tests from the checkout. The desktop
crate builds separately because it requires a GUI toolkit.

```bash
cargo test
```

```bash
./target/debug/juggernaught doctor
```

Connect intelligence in **Settings → Intelligence**, or from the server shell:

```bash
./target/debug/juggernaught connect claude
```

`connect` accepts `claude`, `codex` (each runs the vendor's own login) or `openrouter`
(asks for a key, stored encrypted). On a fresh production box, get the one-time setup link with:

```bash
juggernaught setup-url
```

Change the email the owner signs in with (for example after a test setup), from the box:

```bash
juggernaught owner set-email you@example.com
```

## Go live

Open **Go live** to publish your public website and connect its domain. From the
desktop app, publish to a separate host, such as a VPS or an existing host that
accepts SSH uploads. A Linux server running Juggernaught can also serve the
website itself. Go live shows the Cloudflare or registrar steps that need the
owner's action. You can also ask in chat to put the site online.

## Install on a server

On a fresh Ubuntu 24.04+ or Debian 12+ machine with DNS for `example.com`, `www.` and `admin.`
pointing at it:

```bash
curl -fsSLO https://github.com/lancesmithcc/juggernaughtos/releases/latest/download/install.sh
```

```bash
sudo bash install.sh --domain example.com --email you@example.com
```

Behind a tunnel (Cloudflare Tunnel, Tailscale Funnel, a reverse proxy) use `--tls proxy`, and the app
listens on `127.0.0.1:8080`. `--ssh-allow 100.64.0.0/10` limits SSH to your tailnet. The installer
prints a one-time setup link and the command to create the offline backup
recovery key used for restoring to another machine.

Build a release tarball yourself (needs Docker):

```bash
scripts/build-linux.sh
```

```bash
scripts/smoke-linux.sh
```

## Security operations

On Linux, create the offline backup recovery key before sealing the server's
encryption and signing keys into systemd credentials. Sealing uses TPM2 when
available. Store the private recovery key off the server. Sign-in recovery
codes serve a separate purpose. See [Security and backups](docs/SECURITY.md#6-backups).

```bash
sudo juggernaught keys seal
```

```bash
sudo juggernaught keys status
```

Export the signed audit log and check it anywhere, against the key fingerprint `doctor` prints:

```bash
sudo juggernaught audit export > audit.json
```

```bash
juggernaught audit verify audit.json --fingerprint 0123:4567:…
```

Every release ships a CycloneDX SBOM (`sbom.cdx.json`, also published next to the tarball).

## Creative tools

Pinned in [tools.lock.toml](tools.lock.toml) with a SHA-256 per CPU; anything that doesn't match is refused.
The installer fetches them; manage them later with:

```bash
sudo juggernaught tools status
```

```bash
sudo juggernaught tools install --all
```

Built-in tools cover brand guides, social layouts, print-ready business cards,
email signatures, logo vectorizing and CSS brand checks. Brand discovery draws
logos with GPT Image and needs a usable image-generation route. Photo-style
images, textures and icons can use the configured image route. With Codex image
generation connected, an image made in the background appears in chat and Assets.

```bash
juggernaught connect codex-images
```

On a server (or over SSH) it signs in with a device code: Codex shows a link and a short code, and
you enter the code on chatgpt.com from your phone or laptop. `--device-code` forces this anywhere.

Without Codex you get an Open in ChatGPT button with the brand-aware prompt filled in; make it there
and drop the image back into the chat. An OpenAI API key (Settings) is a third option.

Approve a logo image (in Assets or right in the chat) and Vectorverter 5000 traces it, drops the
background (letter counters included) and makes the full set: SVG, print PDF and EPS, plus PNG and
WebP at 4000 px and 1000 px. It becomes the brand logo for the website header and favicon.

PhotoCraft, VectorCraft, PdfCraft and impeccable install from their
upstream releases; HyperFrames video needs Node.js 22+; Kokoro voice and open-design are not yet
available as server binaries upstream.

## Hardware

The LLM runs remotely (subscription or API), so no GPU is needed. What costs
resources is rendering: HyperFrames video (headless Chrome + ffmpeg), PhotoCraft
on large layered files, and optional heavy sensors.

| Tier | CPU | RAM | Disk | Good for |
|---|---|---|---|---|
| **Minimum** | 2 vCPU (x86-64 or arm64) | 4 GB + 2 GB swap | 40 GB SSD | Website, chat, images, PDFs, voice. Videos render slowly (≈ 3–5× real time). Steward core sensors only. |
| **Recommended** | 4 vCPU | 8 GB | 100 GB NVMe | Everything comfortably; one video render at a time at ≈ real time; Falco runtime detection enabled. |
| **Video-heavy / agency** | 8+ vCPU | 16–32 GB | 250 GB+ NVMe | Parallel renders, large PSDs, Suricata IDS enabled, long asset history. |

Per-component budget (peak): Juggernaught server 150–300 MB · SQLite negligible ·
Kokoro TTS ~0.5–1 GB · HyperFrames render 1.5–3 GB per worker · PhotoCraft 0.5–4 GB
(document size) · Node runtime for open-design/HyperFrames ~300 MB · Claude Code /
Codex CLI ~300–500 MB per active session · Falco ~0.5–1 GB · Suricata 1.5–3 GB.
Disk: Google Fonts mirror ~1.2 GB, Kokoro model ~350 MB, Chrome ~400 MB, toolchain
builds happen in our release pipeline, not on the box.

OS: Ubuntu 24.04 LTS or Debian 13, 64-bit. A public IPv4 (or a tunnel) and a domain.
A spare computer works the same; a UPS and an off-site backup target are strongly recommended.

## Decisions to confirm

1. **Consumer subscriptions in a distributed product.** Anthropic's terms do not allow
   third-party products to offer Claude.ai subscription login unless approved; OpenAI's
   Codex/ChatGPT terms are similarly scoped. Recommended stance: the box's owner installs
   and signs in to the vendor CLI themselves (`juggernaught connect` just runs the vendor's
   own login), Juggernaught never handles those credentials, and API-key providers
   (OpenRouter / Anthropic / OpenAI) are the default for anything resold or managed.
   Get a quick legal read before selling managed installs on subscriptions.
2. **GPT Image through Codex or hand-off, not browser automation (decided).** The agent writes the
   prompt. With the official Codex CLI signed in to the owner's ChatGPT account, the image is made
   headless and comes back by itself (Codex's own image tool, the owner's plan limits apply).
   Otherwise the owner makes it in their own ChatGPT (one click opens it with the prompt filled in)
   and drops it back into the chat. Driving ChatGPT with Playwright was tried and dropped:
   ChatGPT's Cloudflare check and Google sign-in both refuse automated browsers, getting past them
   would mean disguising the automation, and OpenAI's terms restrict automated access anyway. The
   OpenAI Images API key is the automatic option (billed to the key, paced: ≤ 60 an hour).
3. **SQLite over PostgreSQL** (as chosen). Fine for one business per box; the schema stays
   portable if a hosted multi-tenant edition ever happens.
4. **Licences.** Creative suite is MIT/Apache-2.0 (redistributable). Google Fonts are
   OFL/Apache/UFL per family; we mirror and self-host, keeping each family's licence file.
   Vectorverter 5000 engine is vendored from the owner's own MIT project.
