//! Juggernaught desktop: the whole app in one window, no server to host.
//!
//! The Axum server runs in this process on a random loopback port. The window
//! loads it through `/native/claim`, which marks this webview (and only this
//! webview) as the trusted native host; see `juggernaught::native`. Tauri still
//! injects its IPC bridge, but the app grants no capabilities (and none for remote
//! URLs), so the page can't call into the shell. Links that leave the app open in
//! the default browser. Only the microphone is allowed, for the app's own admin
//! pages (voice input); camera and every other permission are refused.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;
use tauri::webview::{DownloadEvent, NewWindowResponse, PermissionKind, PermissionResponse};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

fn main() {
    // Agent CLIs reach the tools through `<this exe> mcp-proxy --socket …`
    // (see `server::run_turn`), so the desktop binary must answer it too.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("mcp-proxy") {
        std::process::exit(mcp_proxy(&args[2..]));
    }

    #[cfg(target_os = "macos")]
    adopt_login_path();

    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into());
    // Opened from Finder there's no terminal: keep the log in ~/Library/Logs.
    match log_file() {
        Some(file) => tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).with_writer(std::sync::Mutex::new(file)).init(),
        None => tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init(),
    }

    tauri::Builder::default()
        .setup(|app| {
            let root = data_root(app)?;
            let site_root = site_root(app);
            let origin = tauri::async_runtime::block_on(start_server(root, site_root))?;
            open_window(app, origin)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Juggernaught desktop failed to start");
}

/// `~/Library/Logs/Juggernaught/desktop.log`, appended to, when stderr isn't a
/// terminal (the app was opened from Finder or the Dock).
fn log_file() -> Option<std::fs::File> {
    use std::io::IsTerminal;
    if std::io::stderr().is_terminal() {
        return None;
    }
    let dir = PathBuf::from(std::env::var_os("HOME")?).join("Library/Logs/Juggernaught");
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::OpenOptions::new().create(true).append(true).open(dir.join("desktop.log")).ok()
}

/// Apps opened from Finder get launchd's minimal PATH, not the one the owner's
/// shell sets up, so `claude`, `codex` (and the `node` it runs on) and
/// `whisper-cli` wouldn't be found. Use the login shell's PATH first, then the
/// current one, then the usual install folders.
#[cfg(target_os = "macos")]
fn adopt_login_path() {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |d: PathBuf| {
        if !d.as_os_str().is_empty() && !dirs.contains(&d) {
            dirs.push(d);
        }
    };
    if let Some(p) = login_shell_path() {
        std::env::split_paths(&p).for_each(&mut add);
    }
    if let Some(p) = std::env::var_os("PATH") {
        std::env::split_paths(&p).for_each(&mut add);
    }
    add("/opt/homebrew/bin".into());
    add("/usr/local/bin".into());
    if let Some(home) = std::env::var_os("HOME") {
        add(PathBuf::from(home).join(".local/bin"));
    }
    if let Ok(p) = std::env::join_paths(&dirs) {
        std::env::set_var("PATH", p);
    }
}

/// PATH as an interactive login shell sets it (nvm, Homebrew, ~/.local/bin…).
/// `None` if the shell fails or takes more than a few seconds.
#[cfg(target_os = "macos")]
fn login_shell_path() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    const MARK: &str = "__JUGG_PATH__";
    let shell = std::env::var("SHELL").ok().filter(|s| s.starts_with('/')).unwrap_or_else(|| "/bin/zsh".into());
    let mut child = Command::new(shell)
        .args(["-ilc", &format!("printf '\\n{MARK}%s{MARK}\\n' \"$PATH\"")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // A slow shell profile mustn't hold up the window.
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    let start = out.find(MARK)? + MARK.len();
    let end = start + out[start..].find(MARK)?;
    Some(out[start..end].to_string()).filter(|p| !p.trim().is_empty())
}

/// Where the workspace lives: `JUGG_DEV_ROOT` when set (to open an existing
/// development workspace), otherwise the app's own data folder.
fn data_root(app: &tauri::App) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Some(dir) = std::env::var_os("JUGG_DEV_ROOT") {
        return Ok(PathBuf::from(dir));
    }
    let dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The built admin client (`cargo leptos build`): bundled in the app's
/// resources, or the workspace's `target/site` when run from a checkout.
fn site_root(app: &tauri::App) -> PathBuf {
    if let Some(dir) = std::env::var_os("LEPTOS_SITE_ROOT") {
        return PathBuf::from(dir);
    }
    if let Ok(res) = app.path().resource_dir() {
        let bundled = res.join("site");
        if bundled.join("pkg").exists() {
            return bundled;
        }
    }
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../target/site"))
}

/// Start the server in this process; returns the admin origin the window loads.
async fn start_server(root: PathBuf, site_root: PathBuf) -> Result<(url::Url, String), Box<dyn std::error::Error>> {
    // Children (agent CLIs → `mcp-proxy`) resolve the same data folder.
    std::env::set_var("JUGG_DEV_ROOT", &root);
    std::env::set_var("LEPTOS_OUTPUT_NAME", "juggernaught");
    std::env::set_var("LEPTOS_SITE_ROOT", &site_root);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    // Desktop runs with development semantics on loopback: plain HTTP, no ACME,
    // passkeys for rp_id `localhost` at this launch's port.
    let cfg = jugg_core::Config::desktop(addr.to_string());
    let mut leptos_options = leptos::config::get_configuration(None)?.leptos_options;
    leptos_options.site_addr = addr;

    let mut state = juggernaught::server::AppState::init(cfg, leptos_options).await?;
    let (gate, claim) = juggernaught::native::NativeHost::new();
    state.native = Some(gate);
    // Voice input: a local whisper.cpp, if this Mac has one (the chat says why not).
    state.speech = juggernaught::speech::Speech::discover(&state.cfg.data_dir);

    juggernaught::routes::spawn_background(&state)?;
    let app = juggernaught::routes::router(state);
    tauri::async_runtime::spawn(async move {
        if let Err(e) = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await {
            tracing::error!(error = %e, "server stopped");
        }
    });
    tracing::info!("Juggernaught desktop serving on http://localhost:{}", addr.port());
    let origin = url::Url::parse(&format!("http://localhost:{}/", addr.port()))?;
    Ok((origin, claim))
}

fn open_window(app: &tauri::App, (origin, claim): (url::Url, String)) -> tauri::Result<()> {
    let mut first = origin.join("native/claim").expect("claim url");
    first.query_pairs_mut().append_pair("t", &claim);
    let mic_origin = origin.clone();
    let downloads = Downloads::new(app.path().download_dir().ok());
    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(first)).title("Juggernaught").inner_size(1360.0, 880.0).min_inner_size(900.0, 600.0);
    with_handlers(builder, app.handle().clone(), origin, downloads)
        // WKWebView ignores the server's Permissions-Policy, so this is the real
        // gate: the microphone (voice input in Chat) for the app's own admin
        // pages only; never previews or site files, never anything else.
        .on_permission_request(move |webview, kind| match kind {
            PermissionKind::Microphone if webview.url().is_ok_and(|u| mic_allowed(&mic_origin, &u)) => PermissionResponse::Allow,
            _ => PermissionResponse::Deny,
        })
        .build()?;
    Ok(())
}

/// Where downloads land, and which URL is being saved where (WebKit doesn't
/// report the path when a download finishes).
#[derive(Clone)]
struct Downloads {
    dir: Option<PathBuf>,
    pending: std::sync::Arc<std::sync::Mutex<Vec<(url::Url, PathBuf)>>>,
}

impl Downloads {
    fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, pending: Default::default() }
    }
}

/// Navigation, pop-ups and downloads, the same for the main window and for
/// viewer windows: the app's own pages stay in the app, web links open in the
/// browser, and a page never replaces the main window behind the owner's back.
fn with_handlers<'a, M: Manager<tauri::Wry>>(
    builder: WebviewWindowBuilder<'a, tauri::Wry, M>,
    handle: tauri::AppHandle,
    origin: url::Url,
    downloads: Downloads,
) -> WebviewWindowBuilder<'a, tauri::Wry, M> {
    let nav_origin = origin.clone();
    let win_origin = origin.clone();
    let dl_origin = origin;
    let reveal_dir = downloads.dir.clone();
    let win_handle = handle.clone();
    let win_downloads = downloads.clone();
    let dl_handle = handle;
    builder
        .on_navigation(move |url| {
            // "Show in Finder" on the download notice: handled here, never loaded.
            if same_origin(&nav_origin, url) && url.path() == "/native/reveal" {
                reveal(reveal_dir.as_deref(), url);
                return false;
            }
            stay_or_open(&nav_origin, url)
        })
        .on_new_window(move |url, _features| {
            // `target=_blank`: no unmanaged popups (they'd skip these handlers).
            // The app's own files and previews open in a viewer window, so the
            // owner's place in the main window is kept; anything else in the browser.
            if same_origin(&win_origin, &url) {
                let h = win_handle.clone();
                let o = win_origin.clone();
                let d = win_downloads.clone();
                let _ = win_handle.run_on_main_thread(move || {
                    if let Err(e) = open_viewer(&h, &o, d, url) {
                        tracing::warn!(error = %e, "couldn't open a viewer window");
                    }
                });
            } else {
                open_in_browser(&url);
            }
            NewWindowResponse::Deny
        })
        .on_download(move |_webview, event| match event {
            DownloadEvent::Requested { url, destination } => {
                // Only the app's own files; never a download a page redirects elsewhere.
                if !same_origin(&dl_origin, &url) {
                    tracing::warn!(%url, "blocked download from another origin");
                    return false;
                }
                let Some(dir) = &downloads.dir else { return false };
                let name = destination.file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "download".into());
                *destination = unique(dir.join(name));
                tracing::info!(%url, to = %destination.display(), "download");
                if let Ok(mut p) = downloads.pending.lock() {
                    p.retain(|(u, _)| *u != url);
                    p.push((url, destination.clone()));
                }
                true
            }
            DownloadEvent::Finished { url, path, success } => {
                let saved = downloads.pending.lock().ok().and_then(|mut p| p.iter().position(|(u, _)| *u == url).map(|i| p.remove(i).1));
                let file = path.or(saved);
                tracing::info!(?file, success, "download finished");
                // Tell the owner in the main window: WebKit shows nothing itself.
                let name = file.as_deref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(w) = dl_handle.get_webview_window("main") {
                    let detail = format!("{{\"name\":{},\"ok\":{success}}}", js_string(&name));
                    let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('jugg-download',{{detail:{detail}}}))"));
                }
                true
            }
            _ => true,
        })
}

static VIEWERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

/// A file or site preview in its own window, beside the main one.
fn open_viewer(handle: &tauri::AppHandle, origin: &url::Url, downloads: Downloads, url: url::Url) -> tauri::Result<()> {
    let label = format!("view-{}", VIEWERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let builder = WebviewWindowBuilder::new(handle, label, WebviewUrl::External(url)).title("Juggernaught").inner_size(1100.0, 800.0).min_inner_size(480.0, 360.0);
    with_handlers(builder, handle.clone(), origin.clone(), downloads).on_permission_request(|_, _| PermissionResponse::Deny).build()?;
    Ok(())
}

/// A JavaScript string literal for `s` (quotes, backslashes, control and
/// line-separator characters escaped).
fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Select a just-downloaded file in Finder (`/native/reveal?f=<file name>`).
/// Only a plain name inside the Downloads folder; anything else opens the folder.
fn reveal(dir: Option<&std::path::Path>, url: &url::Url) {
    let Some(dir) = dir else { return };
    let name = url.query_pairs().find(|(k, _)| k == "f").map(|(_, v)| v.into_owned()).unwrap_or_default();
    let file = dir.join(&name);
    let plain = !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".." && file.exists();
    #[cfg(target_os = "macos")]
    let r = if plain { std::process::Command::new("open").arg("-R").arg(&file).spawn() } else { std::process::Command::new("open").arg(dir).spawn() };
    #[cfg(target_os = "windows")]
    let r = if plain { std::process::Command::new("explorer").arg(format!("/select,{}", file.display())).spawn() } else { std::process::Command::new("explorer").arg(dir).spawn() };
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = { let _ = plain; std::process::Command::new("xdg-open").arg(dir).spawn() };
    if let Err(e) = r {
        tracing::warn!(error = %e, "couldn't show the download");
    }
}

/// The page asking is one of the app's own admin pages (not a preview or file).
fn mic_allowed(origin: &url::Url, page: &url::Url) -> bool {
    same_origin(origin, page) && !["/_preview", "/_site", "/files/", "/pkg/", "/api/", "/native/"].iter().any(|p| page.path().starts_with(p))
}

fn same_origin(origin: &url::Url, url: &url::Url) -> bool {
    url.scheme() == origin.scheme() && url.host_str() == origin.host_str() && url.port_or_known_default() == origin.port_or_known_default()
}

/// Navigation inside the app stays; web links open in the default browser.
fn stay_or_open(origin: &url::Url, url: &url::Url) -> bool {
    if same_origin(origin, url) || url.scheme() == "about" {
        return true;
    }
    open_in_browser(url);
    false
}

fn open_in_browser(url: &url::Url) {
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        tracing::warn!(scheme = url.scheme(), "blocked navigation");
        return;
    }
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = "xdg-open";
    if let Err(e) = std::process::Command::new(cmd).arg(url.as_str()).spawn() {
        tracing::warn!(error = %e, "couldn't open the browser");
    }
}

/// `name.ext` → `name (2).ext` … so a download never overwrites a file.
fn unique(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..1000).map(|n| path.with_file_name(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(path)
}

fn mcp_proxy(args: &[String]) -> i32 {
    let socket = match args {
        [flag, path] if flag == "--socket" => PathBuf::from(path),
        _ => {
            eprintln!("usage: juggernaught-desktop mcp-proxy --socket <path>");
            return 2;
        }
    };
    let token = std::env::var("JUGG_MCP_TOKEN").unwrap_or_default();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    match rt.block_on(jugg_tools::mcp::relay(&socket, &token, tokio::io::stdin(), tokio::io::stdout())) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("mcp-proxy: {e}");
            1
        }
    }
}
