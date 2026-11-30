//! The HTTP app: every route and layer, shared by `juggernaught serve` and the desktop shell.
#![cfg(feature = "ssr")]

use crate::app::{shell, App};
use crate::server::*;
use axum::routing::{get, post};
use axum::Router;
use leptos_axum::{generate_route_list, LeptosRoutes};

/// Background work the server runs beside the HTTP app: the job worker, the
/// go-live watcher and the agent bridge socket. Fails if another Juggernaught
/// (server or desktop app) already serves this workspace: two would race the job
/// queue and replace each other's agent socket.
pub fn spawn_background(state: &AppState) -> Result<(), String> {
    lock_workspace(&state.cfg)?;
    tokio::spawn(crate::assets::worker(state.clone()));
    tokio::spawn(crate::golive::watch(state.clone()));
    // Agent bridge: sandboxed CLIs reach the tools only through this socket.
    let st = state.clone();
    let registry = state.registry.clone();
    tokio::spawn(async move {
        let tokens = st.mcp_tokens.clone();
        let r = jugg_tools::mcp::serve_socket(st.mcp_socket(), registry, move |t| {
            let now = jugg_core::now_unix();
            tokens.lock().ok().and_then(|m| m.get(t).filter(|(_, exp)| *exp > now).map(|(ctx, _)| ctx.clone()))
        })
        .await;
        if let Err(e) = r {
            tracing::error!(error = %e, "agent bridge socket stopped");
        }
    });
    Ok(())
}

/// Hold an exclusive lock on `<data>/run/serve.lock` for the life of the process.
fn lock_workspace(cfg: &jugg_core::Config) -> Result<(), String> {
    static HELD: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
    if HELD.get().is_some() {
        return Ok(());
    }
    let dir = cfg.data_dir.join("run");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("serve.lock");
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.try_lock().map_err(|_| format!("This workspace ({}) is already open in another Juggernaught app or server. Close that one first.", cfg.data_dir.display()))?;
    let _ = HELD.set(f);
    Ok(())
}

/// The admin app, public sites and file routes, behind auth, host routing and
/// the security headers.
pub fn router(state: AppState) -> Router {
    let routes = generate_route_list(App);
    let leptos_options = state.leptos_options.clone();
    Router::new()
        .route("/brand.css", get(brand_css))
        .route("/brand-mark.svg", get(brand_mark))
        .route("/brand-fonts/{name}", get(brand_font))
        .route("/auth/magic/{token}", get(magic_redeem))
        .route("/auth/passkey/register/start", post(passkey_register_start))
        .route("/auth/passkey/register/finish", post(passkey_register_finish))
        .route("/auth/passkey/login/start", post(passkey_login_start))
        .route("/auth/passkey/login/finish", post(passkey_login_finish))
        .route("/auth/logout", post(logout))
        .route("/native/claim", get(crate::native::claim))
        .route("/native/haru", get(crate::haru::ws))
        .route("/native/speak", post(crate::haru::speak).layer(axum::extract::DefaultBodyLimit::max(64 * 1024)))
        .route("/native/voice/transcribe", post(crate::speech::transcribe).layer(axum::extract::DefaultBodyLimit::max(crate::speech::MAX_BYTES)))
        .route("/api/chat/stream/{turn_id}", get(chat_stream))
        .route("/api/chat/turn", post(crate::chat_images::upload).layer(axum::extract::DefaultBodyLimit::max(crate::chat_images::MAX_REQUEST_BYTES)))
        .route("/files/chat-image/{id}", get(crate::chat_images::serve))
        .route("/files/asset/{id}", get(crate::assets::serve))
        .route("/files/handoff/{id}", post(crate::images::upload).layer(axum::extract::DefaultBodyLimit::max(crate::images::MAX_UPLOAD_BYTES + 1024)))
        .route(
            "/files/discovery-ref/{id}",
            get(crate::discover::serve_ref).post(crate::discover::upload_ref).layer(axum::extract::DefaultBodyLimit::max(crate::images::MAX_UPLOAD_BYTES + 1024)),
        )
        .route("/files/brand.json", get(crate::portable::brand_json))
        .route("/files/brand-import", post(crate::portable::brand_import))
        .route("/files/assets.zip", get(crate::portable::assets_zip))
        .route("/_preview", get(|st: axum::extract::State<AppState>, req: axum::extract::Request| async move { crate::site::preview(st, axum::extract::Path(String::new()), req).await }))
        .route("/_preview/", get(|st: axum::extract::State<AppState>, req: axum::extract::Request| async move { crate::site::preview(st, axum::extract::Path(String::new()), req).await }))
        .route("/_preview/{*rest}", get(crate::site::preview))
        .route("/files/asset/{id}/{variant}", get(crate::assets::serve))
        .leptos_routes(&state, routes, {
            let opts = leptos_options.clone();
            move || shell(opts.clone())
        })
        .fallback(leptos_axum::file_and_error_handler::<AppState, _>(shell))
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth_gate))
        .layer(axum::middleware::from_fn_with_state(state.clone(), crate::web::host_router))
        .layer(axum::middleware::from_fn_with_state(state.clone(), security_layer))
        .layer(tower_http::compression::CompressionLayer::new())
        .with_state(state)
}
