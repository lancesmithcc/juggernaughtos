//! Trusted native host: tells the desktop app's own window apart from any browser.
//!
//! The desktop shell starts the server in-process and creates a [`NativeHost`]. Its
//! one-time claim token never leaves process memory except as the first URL the
//! shell's webview loads (`/native/claim?t=…`). Redeeming it sets an HttpOnly,
//! SameSite=Strict cookie holding a second secret, in the webview's own cookie
//! store. A browser on this machine, even one signed in to the admin on the same
//! port, never sees either secret, so it is never treated as the native host.
//!
//! What the native host unlocks is decided by callers of [`is_native`]: today only
//! the `Permissions-Policy` allows the microphone, and voice input
//! (`crate::speech`) transcribes only for the native window.
//! The gate is not a sign-in: every admin page still needs a session.
#![cfg(feature = "ssr")]

use crate::server::AppState;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use base64::Engine;
use serde::Deserialize;
use std::sync::{Arc, Mutex};

pub const COOKIE: &str = "jugg_native";

pub struct NativeHost {
    claim: Mutex<Option<String>>,
    cookie: String,
}

impl NativeHost {
    /// A new gate and its one-time claim token (give the token to the webview only).
    pub fn new() -> (Arc<Self>, String) {
        let claim = secret();
        (Arc::new(Self { claim: Mutex::new(Some(claim.clone())), cookie: secret() }), claim)
    }

    /// Redeem the claim token once; afterwards every claim is refused.
    fn redeem(&self, token: &str) -> Option<String> {
        let mut slot = self.claim.lock().ok()?;
        let ok = slot.as_deref().is_some_and(|c| jugg_crypto::ct_eq(c.as_bytes(), token.as_bytes()));
        if ok {
            *slot = None;
            Some(self.cookie.clone())
        } else {
            None
        }
    }

    fn holds_cookie(&self, headers: &HeaderMap) -> bool {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|h| h.split(';'))
            .filter_map(|kv| kv.trim().split_once('='))
            .any(|(k, v)| k == COOKIE && jugg_crypto::ct_eq(v.as_bytes(), self.cookie.as_bytes()))
    }
}

fn secret() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(jugg_crypto::random_bytes::<32>())
}

/// True only for requests from the desktop app's own window.
pub fn is_native(st: &AppState, headers: &HeaderMap) -> bool {
    st.native.as_ref().is_some_and(|n| n.holds_cookie(headers))
}

#[derive(Deserialize)]
pub struct Claim {
    #[serde(default)]
    t: String,
}

/// `GET /native/claim?t=…`: the shell's first navigation. Refused everywhere else.
pub async fn claim(State(st): State<AppState>, Query(q): Query<Claim>) -> Response {
    let Some(cookie) = st.native.as_ref().and_then(|n| n.redeem(&q.t)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Session-length cookie: a new app launch makes a new gate and a new secret.
    let set = format!("{COOKIE}={cookie}; Path=/; HttpOnly; SameSite=Strict");
    let mut res = Redirect::to("/").into_response();
    if let Ok(v) = set.parse() {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res.headers_mut().insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie_headers(v: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, v.parse().unwrap());
        h
    }

    #[test]
    fn claim_is_single_use_and_exact() {
        let (gate, token) = NativeHost::new();
        assert!(gate.redeem("wrong").is_none());
        assert!(gate.redeem(&token[..token.len() - 1]).is_none());
        let cookie = gate.redeem(&token).expect("first claim");
        assert!(gate.redeem(&token).is_none(), "second claim must fail");
        assert!(gate.holds_cookie(&cookie_headers(&format!("a=b; {COOKIE}={cookie}"))));
        assert!(!gate.holds_cookie(&cookie_headers(&format!("{COOKIE}={token}"))));
        assert!(!gate.holds_cookie(&cookie_headers("jugg_native=")));
        assert!(!gate.holds_cookie(&HeaderMap::new()));
    }

    /// The whole router: claim once → cookie → only that cookie unlocks the mic policy.
    #[tokio::test]
    async fn router_claim_and_policy() {
        use axum::body::Body;
        use axum::extract::connect_info::MockConnectInfo;
        use tower::ServiceExt;

        let dir = tempfile::tempdir().unwrap();
        let mut cfg = jugg_core::Config::desktop("127.0.0.1:9".into());
        cfg.data_dir = dir.path().join("data");
        cfg.keys_dir = dir.path().join("keys");
        cfg.tools_dir = dir.path().join("tools");
        cfg.steward_socket = dir.path().join("steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        let mut st = AppState::init(cfg, opts).await.expect("state");
        let (gate, token) = NativeHost::new();
        st.native = Some(gate);
        let app = crate::routes::router(st).layer(MockConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
        let get_at = |host: &str, uri: String, cookie: Option<String>| {
            let mut r = axum::http::Request::get(uri).header(header::HOST, host);
            if let Some(c) = cookie {
                r = r.header(header::COOKIE, c);
            }
            r.body(Body::empty()).unwrap()
        };
        let get = |uri: String, cookie: Option<String>| get_at("localhost:9", uri, cookie);
        let mic = |r: &Response| r.headers().get("permissions-policy").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();

        let res = app.clone().oneshot(get(format!("/native/claim?t={token}"), None)).await.unwrap();
        assert!(res.status().is_redirection(), "{}", res.status());
        let set = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().to_string();
        assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict"), "{set}");
        let cookie = set.split(';').next().unwrap().to_string();

        let again = app.clone().oneshot(get(format!("/native/claim?t={token}"), None)).await.unwrap();
        assert_eq!(again.status(), StatusCode::NOT_FOUND);

        let native = app.clone().oneshot(get("/login".into(), Some(cookie.clone()))).await.unwrap();
        assert!(mic(&native).contains("microphone=(self)"), "{}", mic(&native));
        let preview = app.clone().oneshot(get("/_preview/".into(), Some(cookie))).await.unwrap();
        assert!(mic(&preview).contains("microphone=()"), "{}", mic(&preview));
        let browser = app.clone().oneshot(get("/login".into(), Some(format!("{COOKIE}=forged")))).await.unwrap();
        assert!(mic(&browser).contains("microphone=()"), "{}", mic(&browser));

        // Desktop answers only its own loopback name and port (DNS rebinding).
        for host in ["evil.example:9", "localhost:3700", "localhost", "127.0.0.1.evil.example:9"] {
            let r = app.clone().oneshot(get_at(host, "/login".into(), None)).await.unwrap();
            assert_eq!(r.status(), StatusCode::MISDIRECTED_REQUEST, "{host}");
        }
        for host in ["127.0.0.1:9", "site.localhost:9"] {
            let r = app.clone().oneshot(get_at(host, "/login".into(), None)).await.unwrap();
            assert_ne!(r.status(), StatusCode::MISDIRECTED_REQUEST, "{host}");
        }
    }

    #[test]
    fn gates_do_not_share_secrets() {
        let (a, ta) = NativeHost::new();
        let (b, _) = NativeHost::new();
        let ca = a.redeem(&ta).unwrap();
        assert!(!b.holds_cookie(&cookie_headers(&format!("{COOKIE}={ca}"))));
    }
}
