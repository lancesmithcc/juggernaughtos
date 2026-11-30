//! Host routing and the public website.
//!
//! * `admin.<domain>` → the admin app (everything else in the router).
//! * `<domain>` → the published static site from `data_dir/site/current`, or a
//!   brand-rendered "coming soon" page until the first deploy.
//! * `www.<domain>` → permanent redirect to the apex.
//! * Other production hosts must be configured as sites served from this box.
//!
//! In development the public site is previewed under `/_site/` or on `site.localhost`.

use crate::server::AppState;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, uri::Authority, HeaderValue, StatusCode, Version};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use tower::ServiceExt;

enum ProductionHost {
    Admin(String),
    Apex(String),
    Www(String),
    Hosted { id: String, host: String },
}

/// Use the HTTP authority only. Forwarded host, scheme and client IP are untrusted,
/// including when TLS is terminated by a proxy.
fn request_host(req: &Request) -> Option<String> {
    let mut hosts = req.headers().get_all(header::HOST).iter();
    let uri_authority = req.uri().authority();
    let authority = match hosts.next() {
        Some(value) => {
            let value = value.to_str().ok()?;
            if hosts.next().is_some()
                || uri_authority.is_some_and(|uri| !uri.as_str().eq_ignore_ascii_case(value))
            {
                return None;
            }
            value.parse::<Authority>().ok()?
        }
        None if req.version() == Version::HTTP_2 => uri_authority?.clone(),
        None => return None,
    };
    let host = authority.host();
    if host.is_empty()
        || host.len() > 253
        || !host.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
        || authority.as_str().contains('@')
        || (authority.as_str().len() != host.len() && authority.port().is_none())
    {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

async fn classify(st: &AppState, host: Option<String>) -> Option<ProductionHost> {
    let host = host?;
    if let Some(apex) = st.cfg.domain.as_ref().filter(|d| !d.is_empty()) {
        let apex = apex.to_ascii_lowercase();
        let admin = format!("admin.{apex}");
        if host == admin {
            return Some(ProductionHost::Admin(admin));
        }
        if host == apex {
            return Some(ProductionHost::Apex(apex));
        }
        if host == format!("www.{apex}") {
            return Some(ProductionHost::Www(apex));
        }
    }

    hosted_site(st, &host).await.map(|(id, host)| ProductionHost::Hosted { id, host })
}

/// Match the exact configured host, retaining the legacy local-hosting default.
async fn hosted_site(st: &AppState, host: &str) -> Option<(String, String)> {
    jugg_db::sqlx::query_as("SELECT id, host FROM sites WHERE host = ? AND id != 'main' AND COALESCE(hosting, 'here') = 'here'")
        .bind(host)
        .fetch_optional(&st.pool)
        .await
        .ok()
        .flatten()
}

async fn dev_site(st: &AppState, host: &str) -> Option<String> {
    if let Some(id) = host.strip_suffix(".site.localhost") {
        return jugg_db::sqlx::query_scalar("SELECT id FROM sites WHERE id = ? AND id != 'main'")
            .bind(id)
            .fetch_optional(&st.pool)
            .await
            .ok()
            .flatten();
    }
    let bare = host.strip_prefix("www.").unwrap_or(host);
    hosted_site(st, bare).await.map(|(id, _)| id)
}

pub async fn host_router(State(st): State<AppState>, axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>, req: Request, next: Next) -> Response {
    let host = request_host(&req);
    let path = req.uri().path().to_string();
    let (site, path) = if st.cfg.dev {
        let host = host.as_deref().unwrap_or_default();
        if let Some(id) = dev_site(&st, host).await {
            (id, path)
        } else if host == "site.localhost" {
            (crate::site::MAIN.into(), path)
        } else if let Some(rest) = path.strip_prefix("/_site").filter(|p| p.is_empty() || p.starts_with('/')) {
            (crate::site::MAIN.into(), if rest.is_empty() { "/".into() } else { rest.into() })
        } else {
            return next.run(req).await;
        }
    } else {
        match classify(&st, host).await {
            Some(ProductionHost::Admin(_)) => return next.run(req).await,
            Some(ProductionHost::Apex(_)) => (crate::site::MAIN.into(), path),
            Some(ProductionHost::Www(apex)) => return https_redirect(&apex, &req),
            Some(ProductionHost::Hosted { id, .. }) => (id, path),
            None => return StatusCode::MISDIRECTED_REQUEST.into_response(),
        }
    };
    public(&st, &site, &path, &crate::server::client_ip(&addr), req).await
}

/// :80 in production: resolve the same hosts as HTTPS and redirect to their canonical names.
pub async fn redirect_to_https(State(st): State<AppState>, req: Request) -> Response {
    let host = request_host(&req);
    match classify(&st, host).await {
        Some(ProductionHost::Admin(host) | ProductionHost::Apex(host) | ProductionHost::Www(host)
            | ProductionHost::Hosted { host, .. }) => https_redirect(&host, &req),
        None => StatusCode::MISDIRECTED_REQUEST.into_response(),
    }
}

fn https_redirect(host: &str, req: &Request) -> Response {
    let uri = req.uri();
    let path = uri.path();
    let path = if path.starts_with('/') { path } else { "/" };
    let query = uri.query().map_or_else(String::new, |q| format!("?{q}"));
    Redirect::permanent(&format!("https://{host}{path}{query}")).into_response()
}

async fn public(st: &AppState, site_id: &str, path: &str, ip: &str, req: Request) -> Response {
    if *req.method() == axum::http::Method::POST {
        if let Some(name) = path.strip_prefix("/forms/").filter(|n| !n.is_empty() && n.len() < 60 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
            return harden(crate::site::handle_form(st, name, ip, req).await);
        }
        return harden(StatusCode::METHOD_NOT_ALLOWED.into_response());
    }
    if !matches!(*req.method(), axum::http::Method::GET | axum::http::Method::HEAD) {
        return harden(StatusCode::METHOD_NOT_ALLOWED.into_response());
    }
    let site = if site_id == crate::site::MAIN { st.cfg.site_dir() } else { st.cfg.data_dir.join("sites").join(site_id).join("current") };
    if path == "/forms.json" {
        return harden(StatusCode::NOT_FOUND.into_response());
    }
    let res = if site.join("index.html").exists() {
        let mut sub = Request::new(Body::empty());
        *sub.uri_mut() = path.parse().unwrap_or_else(|_| "/".parse().expect("static uri"));
        let not_found = tower_http::services::ServeFile::new(site.join("404.html"));
        match tower_http::services::ServeDir::new(&site).append_index_html_on_directories(true).not_found_service(not_found).oneshot(sub).await {
            Ok(r) => {
                let mut r = r.map(Body::new).into_response();
                // Hashed CSS, media and fonts never change under the same name.
                let immutable = path.starts_with("/media/") || path.starts_with("/fonts/") || (path.starts_with("/site.") && path.ends_with(".css"));
                let cc = if immutable { "public, max-age=31536000, immutable" } else { "public, max-age=0, must-revalidate" };
                r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(cc));
                r
            }
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else {
        placeholder(st, path).await
    };
    harden(res)
}

/// Until the first deploy: a calm, on-brand holding page.
async fn placeholder(st: &AppState, path: &str) -> Response {
    let brand = st.brand.read().await.clone();
    match path {
        "/site.css" => ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], jugg_web::site_css(&brand)).into_response(),
        "/" => {
            let css = if st.cfg.dev && st.cfg.domain.is_none() { "/_site/site.css" } else { "/site.css" };
            let page = jugg_web::Page {
                slug: "/".into(),
                title: format!("{} — coming soon", brand.name),
                description: brand.tagline.clone().unwrap_or_else(|| format!("{} is getting ready.", brand.name)),
                lang: None,
                nav: None,
                blocks: vec![jugg_web::Block::Hero {
                    eyebrow: Some("Coming soon".into()),
                    heading: brand.name.clone(),
                    body: brand.tagline.clone(),
                    cta: None,
                    secondary: None,
                    image: None,
                    tone: jugg_web::Tone::Dark,
                }],
            };
            ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], jugg_web::render_page(&page, &brand, css)).into_response()
        }
        "/robots.txt" => ([(header::CONTENT_TYPE, "text/plain")], format!("User-agent: *\nAllow: /\n{}", jugg_steward::honeytokens::ROBOTS_BAIT)).into_response(),
        _ => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

/// Public responses carry the strict public CSP (the security layer leaves it alone).
fn harden(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(jugg_web::Csp::PUBLIC));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::connect_info::MockConnectInfo, Router};

    async fn state(root: &std::path::Path, mut cfg: jugg_core::Config) -> AppState {
        cfg.data_dir = root.join("data");
        cfg.keys_dir = root.join("keys");
        cfg.tools_dir = root.join("tools");
        cfg.steward_socket = root.join("steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        let st = AppState::init(cfg, opts).await.unwrap();
        jugg_db::sqlx::query(
            "INSERT INTO sites (id, name, host, hosting, created_at, updated_at) VALUES
                ('shop', 'Shop', 'shop.example.net', 'here', 0, 0),
                ('external', 'External', 'external.example.net', 'vps', 0, 0),
                ('shadow', 'Shadow', 'admin.example.com', NULL, 0, 0)",
        )
        .execute(&st.pool)
        .await
        .unwrap();
        for (dir, body) in [
            (st.cfg.site_dir(), "main site"),
            (st.cfg.data_dir.join("sites/shop/current"), "shop site"),
        ] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("index.html"), body).unwrap();
        }
        st
    }

    fn app(st: AppState) -> Router {
        crate::routes::router(st).layer(MockConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))))
    }

    fn request(host: Option<&str>, uri: &str) -> Request {
        let mut builder = axum::http::Request::get(uri);
        if let Some(host) = host {
            builder = builder.header(header::HOST, host);
        }
        builder.body(Body::empty()).unwrap()
    }

    async fn assert_site(app: &Router, req: Request, expected: &str) {
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(axum::body::to_bytes(res.into_body(), 100).await.unwrap(), expected);
    }

    #[tokio::test]
    async fn production_routes_only_configured_hosts() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = jugg_core::Config { domain: Some("example.com".into()), ..Default::default() };
        let st = state(temp.path(), cfg).await;
        let app = app(st.clone());
        let http = Router::new().fallback(redirect_to_https).with_state(st);

        let admin = app.clone().oneshot(request(Some("admin.example.com"), "/")).await.unwrap();
        assert_eq!(admin.headers()[header::LOCATION], "/setup");
        assert_site(&app, request(Some("example.com"), "/"), "main site").await;
        assert_site(&app, request(Some("shop.example.net"), "/"), "shop site").await;
        let mut h2 = request(None, "https://example.com/");
        *h2.version_mut() = Version::HTTP_2;
        assert_site(&app, h2, "main site").await;

        let www = app.clone().oneshot(request(Some("WWW.EXAMPLE.COM:443"), "/a%20b?x=%2F&y=1")).await.unwrap();
        assert_eq!(www.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(www.headers()[header::LOCATION], "https://example.com/a%20b?x=%2F&y=1");

        for (host, canonical) in [
            ("ADMIN.EXAMPLE.COM:80", "admin.example.com"),
            ("EXAMPLE.COM:80", "example.com"),
            ("WWW.EXAMPLE.COM:80", "example.com"),
            ("SHOP.EXAMPLE.NET:80", "shop.example.net"),
        ] {
            let res = http.clone().oneshot(request(Some(host), "/a%20b?x=%2F&y=1")).await.unwrap();
            assert_eq!(res.status(), StatusCode::PERMANENT_REDIRECT);
            assert_eq!(res.headers()[header::LOCATION], format!("https://{canonical}/a%20b?x=%2F&y=1"));
        }

        for listener in [&app, &http] {
            for host in [None, Some(""), Some("unknown.example.net"), Some("external.example.net"),
                Some("www.shop.example.net"), Some("site.localhost"), Some("shop.site.localhost"),
                Some("admin.example.com:invalid")] {
                let mut req = request(host, "/_site/");
                req.headers_mut().insert("forwarded", HeaderValue::from_static("host=admin.example.com;proto=https"));
                req.headers_mut().insert("x-forwarded-host", HeaderValue::from_static("admin.example.com"));
                let res = listener.clone().oneshot(req).await.unwrap();
                assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST, "{host:?}");
                assert!(!res.headers().contains_key(header::LOCATION));
            }
            let mut duplicate = request(Some("admin.example.com"), "/");
            duplicate.headers_mut().append(header::HOST, HeaderValue::from_static("example.com"));
            let mut conflicting = request(Some("admin.example.com"), "https://example.com/");
            *conflicting.version_mut() = Version::HTTP_2;
            for req in [duplicate, conflicting] {
                let res = listener.clone().oneshot(req).await.unwrap();
                assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST);
            }
        }
    }

    #[tokio::test]
    async fn development_preserves_local_previews_and_admin() {
        let temp = tempfile::tempdir().unwrap();
        let app = app(state(temp.path(), jugg_core::Config::dev()).await);
        assert_site(&app, request(Some("localhost:3700"), "/_site"), "main site").await;
        assert_site(&app, request(Some("site.localhost:3700"), "/"), "main site").await;
        assert_site(&app, request(Some("shop.site.localhost:3700"), "/"), "shop site").await;

        let admin = app.oneshot(request(Some("localhost:3700"), "/")).await.unwrap();
        assert_eq!(admin.headers()[header::LOCATION], "/setup");
    }
}
