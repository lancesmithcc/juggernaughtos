//! Owner-only brand backups and approved asset bundles.

use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use jugg_brand::{BrandStandards, Severity, SCHEMA_VERSION};
use jugg_db::sqlx;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use tracing::instrument::WithSubscriber;

use crate::{export, server::AppState};

const FORMAT: &str = "juggernaught-brand";
const VERSION: u64 = 1;
const MAX_IMPORT_BYTES: usize = 1024 * 1024;

async fn owner(st: &AppState, headers: &HeaderMap) -> Result<String, (StatusCode, &'static str)> {
    let user = crate::server::session_user(st, headers)
        .await
        .ok_or((StatusCode::UNAUTHORIZED, "Sign in first."))?;
    let role: Option<String> =
        sqlx::query_scalar("SELECT role FROM users WHERE id = ? AND disabled_at IS NULL")
            .bind(&user)
            .fetch_optional(&st.pool)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not check your access.",
                )
            })?;
    if role.as_deref() != Some("owner") {
        return Err((StatusCode::FORBIDDEN, "Only the owner can do this."));
    }
    Ok(user)
}

fn error(status: StatusCode, message: impl AsRef<str>) -> Response {
    (status, Json(json!({ "error": message.as_ref() }))).into_response()
}

// Match the asset download's ASCII filename rules. Cap the stem to leave room
// for extensions and numeric suffixes on common filesystems.
fn safe_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .take(120)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    safe.trim().to_owned()
}

fn attachment(bytes: Vec<u8>, mime: &'static str, name: &str, suffix: &str) -> Response {
    let fallback = safe_name(name);
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .map(|c| if matches!(c, '/' | '\\') { '-' } else { c })
        .collect();
    let filename = if name.is_empty() {
        format!("Juggernaught {suffix}")
    } else {
        format!("{name} {suffix}")
    };
    let encoded: String = url::form_urlencoded::byte_serialize(filename.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
        .replace('*', "%2A");
    let fallback = if fallback.is_empty() {
        "Juggernaught"
    } else {
        &fallback
    };
    let disposition =
        format!("attachment; filename=\"{fallback} {suffix}\"; filename*=UTF-8''{encoded}");
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).expect("attachment filename is ASCII and escaped"),
    );
    response
}

fn brand_backup(brand: &BrandStandards) -> serde_json::Result<Vec<u8>> {
    #[derive(Serialize)]
    struct Backup<'a> {
        format: &'static str,
        version: u64,
        exported_at: i64,
        brand: &'a BrandStandards,
    }

    serde_json::to_vec_pretty(&Backup {
        format: FORMAT,
        version: VERSION,
        exported_at: jugg_core::now_unix(),
        brand,
    })
}

pub async fn brand_json(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if let Err((status, message)) = owner(&st, &headers).await {
        return error(status, message);
    }
    let brand = st.brand.read().await.clone();
    match brand_backup(&brand) {
        Ok(bytes) => attachment(bytes, "application/json", &brand.name, "brand.json"),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not export the brand.",
        ),
    }
}

fn parse_backup(bytes: &[u8]) -> Result<BrandStandards, String> {
    let mut value: Value =
        serde_json::from_slice(bytes).map_err(|_| "Choose a valid brand JSON file.".to_string())?;
    if let Some(fields) = value
        .as_object_mut()
        .filter(|fields| fields.contains_key("format"))
    {
        if fields.get("format").and_then(Value::as_str) != Some(FORMAT)
            || fields.get("version").and_then(Value::as_u64) != Some(VERSION)
        {
            return Err("This brand backup format or version is unsupported.".into());
        }
        value = fields
            .remove("brand")
            .ok_or("The backup has no brand settings.")?;
    }
    let brand: BrandStandards = serde_json::from_value(value)
        .map_err(|_| "The file has invalid brand settings.".to_string())?;
    if brand.schema_version != SCHEMA_VERSION {
        return Err("This version of the brand settings is unsupported.".into());
    }
    Ok(brand)
}

async fn prepare_import(st: &AppState, bytes: &[u8]) -> Result<BrandStandards, String> {
    let mut brand = parse_backup(bytes)?;
    for slot in [
        &mut brand.logo.primary_asset,
        &mut brand.logo.reversed_asset,
        &mut brand.logo.mono_asset,
        &mut brand.logo.mark_asset,
    ] {
        let Some(id) = slot.as_deref() else { continue };
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ? AND discarded_at IS NULL)",
        )
        .bind(id)
        .fetch_one(&st.pool)
        .await
        .map_err(|_| "Could not check the brand's logo files.")?;
        if !exists {
            *slot = None;
        }
    }

    let errors: Vec<_> = brand
        .validate()
        .into_iter()
        .filter(|finding| finding.severity == Severity::Error)
        .map(|finding| finding.message)
        .collect();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }

    // These fields are interpolated into generated CSS by BrandStandards.
    if brand.colors.iter().chain(&brand.dark).any(|color| {
        color.slug.is_empty()
            || !color
                .slug
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || !color.hex.strip_prefix('#').is_some_and(|hex| {
                hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
    }) {
        return Err("Use letters, numbers, hyphens or underscores in colour token names and #rrggbb for colours.".into());
    }
    let css_value = |value: &str| {
        !value.contains([';', '{', '}', '\\'])
            && !value.contains("/*")
            && !value.chars().any(char::is_control)
    };
    if brand
        .font_families()
        .into_iter()
        .any(|family| !css_value(family) || family.contains('\''))
        || !css_value(&brand.typography.heading.fallback)
        || !css_value(&brand.typography.body.fallback)
        || !css_value(&brand.motion.easing)
    {
        return Err("The font or motion settings contain invalid CSS characters.".into());
    }
    Ok(brand)
}

pub async fn brand_import(State(st): State<AppState>, request: Request) -> Response {
    let user = match owner(&st, request.headers()).await {
        Ok(user) => user,
        Err((status, message)) => return error(status, message),
    };
    // A same-site page on another origin cannot send a JSON POST without a CORS preflight.
    let is_json = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"));
    if !is_json {
        return error(
            StatusCode::BAD_REQUEST,
            "Send the brand file as application/json.",
        );
    }
    let Ok(bytes) = to_bytes(request.into_body(), MAX_IMPORT_BYTES).await else {
        return error(
            StatusCode::BAD_REQUEST,
            "Could not read the brand file. The limit is 1 MB.",
        );
    };
    let brand = match prepare_import(&st, &bytes).await {
        Ok(brand) => brand,
        Err(message) => return error(StatusCode::BAD_REQUEST, message),
    };
    if crate::studio::save_brand(&st.site, &brand).await.is_err() {
        return error(
            StatusCode::BAD_REQUEST,
            "Could not save the brand. Try again.",
        );
    }
    let _ = jugg_db::audit::append(
        &st.pool,
        Some(&st.signer),
        &user,
        "brand.imported",
        &json!({ "name": &brand.name }),
    )
    .await;
    // Font lookup normally logs missing family names. Keep imported settings
    // out of the logs.
    st.site
        .fonts(&brand)
        .with_subscriber(tracing::subscriber::NoSubscriber::default())
        .await;
    Json(json!({ "ok": true, "name": brand.name })).into_response()
}

struct Asset {
    id: String,
    title: String,
    kind: String,
    status: String,
    storage_path: String,
    sha256: String,
    origin: Option<String>,
    rights: Option<String>,
    parent_origin: Option<String>,
    parent_rights: Option<String>,
}

#[derive(Serialize)]
struct ManifestEntry {
    id: String,
    title: String,
    kind: String,
    file: String,
    sha256: String,
}

fn asset_folder(kind: &str) -> String {
    match kind {
        "logo" | "logo_vector" => "logos".into(),
        "icon_set" => "icons".into(),
        "social_post" => "social".into(),
        "image" => "images".into(),
        "video" => "videos".into(),
        "business_card" => "business-cards".into(),
        "email_signature" => "email-signatures".into(),
        "texture" => "textures".into(),
        "poster" => "posters".into(),
        "web_page" => "web-pages".into(),
        _ => safe_name(kind).replace(' ', "-"),
    }
}

fn archive_path(asset: &Asset, occupied: &mut HashSet<String>) -> String {
    let folder = asset_folder(&asset.kind);
    let folder = if folder.is_empty() { "other" } else { &folder };
    let name = safe_name(&asset.title);
    let name = if name.is_empty() { "asset" } else { &name };
    let ext = asset
        .storage_path
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| {
            !ext.is_empty() && ext.len() <= 16 && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .unwrap_or("bin");
    let mut file = format!("{folder}/{name}.{ext}");
    let mut suffix = 2;
    while !occupied.insert(file.to_ascii_lowercase()) {
        file = format!("{folder}/{name}-{suffix}.{ext}");
        suffix += 1;
    }
    file
}

async fn approved_bytes(
    st: &AppState,
    asset: &Asset,
) -> Result<(Vec<u8>, Vec<export::Finding>), String> {
    if asset.status != "final" {
        return Err(format!("awaiting approval ({})", asset.status));
    }
    // Same storage, hash and rights policy as assets::outgoing. Parent rights are
    // read in the same query as the asset inventory.
    if asset.storage_path.contains('/') || asset.storage_path.contains("..") {
        return Err("the stored file could not be read".into());
    }
    let bytes = tokio::fs::read(st.cfg.assets_dir().join(&asset.storage_path))
        .await
        .map_err(|_| "the stored file could not be read")?;
    let mut findings = export::asset_state(&asset.status, false, &asset.sha256, &bytes);
    findings.extend(export::rights(
        asset.origin.as_deref(),
        asset.rights.as_deref(),
    ));
    findings.extend(
        export::rights(
            asset.parent_origin.as_deref(),
            asset.parent_rights.as_deref(),
        )
        .into_iter()
        .map(|mut finding| {
            finding.message = format!("the image it was made from: {}", finding.message);
            finding
        }),
    );

    let stored = asset.storage_path.clone();
    let (bytes, findings) = tokio::task::spawn_blocking(move || {
        findings.extend(export::check_bytes(&stored, &bytes));
        (bytes, findings)
    })
    .await
    .map_err(|_| "the file could not be checked")?;
    if export::blocked(&findings) {
        let reasons = findings
            .iter()
            .filter(|f| f.blocking)
            .map(|f| f.message.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(reasons);
    }
    Ok((bytes, findings))
}

async fn asset_archive(
    st: &AppState,
    brand: &BrandStandards,
    user: &str,
) -> Result<Vec<u8>, String> {
    let assets = sqlx::query_as(
        "SELECT a.id, a.title, a.kind, a.status, a.storage_path, a.sha256, a.origin, a.rights,
                p.origin AS parent_origin, p.rights AS parent_rights
         FROM assets a LEFT JOIN assets p ON p.id = a.parent_id
         WHERE a.discarded_at IS NULL ORDER BY a.created_at, a.id",
    )
    .fetch_all(&st.pool)
    .await
    .map_err(|_| "Could not list the assets.")?;
    let mut files = vec![(
        "brand.json".into(),
        brand_backup(brand).map_err(|_| "Could not export the brand.")?,
    )];
    let mut manifest = Vec::new();
    let mut checks = Vec::new();
    let mut occupied = HashSet::new();
    let mut skipped = String::new();
    for (
        id,
        title,
        kind,
        status,
        storage_path,
        sha256,
        origin,
        rights,
        parent_origin,
        parent_rights,
    ) in assets
    {
        let asset = Asset {
            id,
            title,
            kind,
            status,
            storage_path,
            sha256,
            origin,
            rights,
            parent_origin,
            parent_rights,
        };
        match approved_bytes(st, &asset).await {
            Ok((bytes, findings)) => {
                let file = archive_path(&asset, &mut occupied);
                files.push((file.clone(), bytes));
                manifest.push(ManifestEntry {
                    id: asset.id,
                    title: asset.title,
                    kind: asset.kind,
                    file,
                    sha256: asset.sha256,
                });
                checks.push(findings);
            }
            Err(reason) => {
                use std::fmt::Write;
                let title = asset.title.replace(char::is_control, " ");
                let reason = reason.replace(char::is_control, " ");
                let _ = writeln!(skipped, "{title}: {reason}");
            }
        }
    }
    files.push((
        "manifest.json".into(),
        serde_json::to_vec_pretty(&manifest).map_err(|_| "Could not write the asset manifest.")?,
    ));
    if !skipped.is_empty() {
        files.push(("SKIPPED.txt".into(), skipped.into_bytes()));
    }

    let bytes = tokio::task::spawn_blocking(move || pack_archive(files))
        .await
        .map_err(|_| "Could not build the asset ZIP.")??;
    for (asset, findings) in manifest.iter().zip(&checks) {
        export::record(
            &st.pool,
            Some(&asset.id),
            "assets_zip",
            &asset.sha256,
            findings,
            Some(user),
        )
        .await;
    }
    Ok(bytes)
}

fn pack_archive(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, &'static str> {
    // The shared ZIP writer uses classic ZIP fields. Check their range before
    // it casts sizes, offsets and counts to the on-disk widths.
    let size = 22
        + files
            .iter()
            .map(|(name, bytes)| 30 + 46 + 2 * name.len() as u64 + bytes.len() as u64)
            .sum::<u64>();
    if u16::try_from(files.len()).is_err() || u32::try_from(size).is_err() {
        return Err("The asset library is too large for one ZIP.");
    }
    Ok(crate::icon_sets::zip(&files))
}

pub async fn assets_zip(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let user = match owner(&st, &headers).await {
        Ok(user) => user,
        Err((status, message)) => return error(status, message),
    };
    let brand = st.brand.read().await.clone();
    match asset_archive(&st, &brand, &user).await {
        Ok(bytes) => attachment(bytes, "application/zip", &brand.name, "assets.zip"),
        Err(message) => error(StatusCode::INTERNAL_SERVER_ERROR, message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::connect_info::MockConnectInfo;
    use std::collections::HashMap;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    struct Fixture {
        state: AppState,
        app: axum::Router,
        owner: String,
        _dir: tempfile::TempDir,
    }

    impl Fixture {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let cfg = jugg_core::Config {
                data_dir: dir.path().join("data"),
                keys_dir: dir.path().join("keys"),
                tools_dir: dir.path().join("tools"),
                steward_socket: dir.path().join("steward.sock"),
                ..jugg_core::Config::dev()
            };
            let options = leptos::config::LeptosOptions::builder()
                .output_name("juggernaught")
                .build();
            let state = AppState::init(cfg, options).await.unwrap();
            std::fs::create_dir_all(state.cfg.assets_dir()).unwrap();
            let owner = Self::cookie(&state, "owner@example.test", jugg_core::Role::Owner).await;
            let app = crate::routes::router(state.clone())
                .layer(MockConnectInfo(SocketAddr::from(([127, 0, 0, 1], 3700))));
            Self {
                state,
                app,
                owner,
                _dir: dir,
            }
        }

        async fn cookie(st: &AppState, email: &str, role: jugg_core::Role) -> String {
            let id = jugg_auth::create_user(&st.pool, &st.ring, email, role)
                .await
                .unwrap();
            let token = jugg_auth::session::create(&st.pool, &id, "magic_link", None)
                .await
                .unwrap();
            format!("{}={token}", jugg_auth::session::cookie_name(st.cfg.dev))
        }

        async fn request(
            &self,
            path: &str,
            cookie: Option<&str>,
            body: Option<Vec<u8>>,
        ) -> Response {
            let request = if body.is_some() {
                Request::post(path).header(header::CONTENT_TYPE, "application/json")
            } else {
                Request::get(path)
            };
            let request = request.header(header::HOST, "localhost:3700");
            let request = match cookie {
                Some(cookie) => request.header(header::COOKIE, cookie),
                None => request,
            };
            self.app
                .clone()
                .oneshot(request.body(Body::from(body.unwrap_or_default())).unwrap())
                .await
                .unwrap()
        }

        async fn asset(&self, id: &str, title: &str, status: &str, bytes: &[u8]) {
            let file = format!("{id}.pdf");
            std::fs::write(self.state.cfg.assets_dir().join(&file), bytes).unwrap();
            sqlx::query("INSERT INTO assets (id, kind, title, status, storage_path, mime, bytes, sha256, created_at)
                         VALUES (?, 'social_post', ?, ?, ?, 'application/pdf', ?, ?, 1)")
                .bind(id).bind(title).bind(status).bind(file).bind(bytes.len() as i64)
                .bind(jugg_crypto::sha256_hex(bytes)).execute(&self.state.pool).await.unwrap();
        }
    }

    async fn body(response: Response) -> Vec<u8> {
        to_bytes(response.into_body(), MAX_IMPORT_BYTES)
            .await
            .unwrap()
            .to_vec()
    }

    #[tokio::test]
    async fn export_import_round_trip_keeps_brand_and_drops_unavailable_logos() {
        let fixture = Fixture::new().await;
        let st = &fixture.state;
        fixture
            .asset("existing", "Existing", "final", b"%PDF-fixture")
            .await;
        fixture
            .asset("discarded", "Discarded", "final", b"%PDF-discarded")
            .await;
        sqlx::query("UPDATE assets SET discarded_at = 1 WHERE id = 'discarded'")
            .execute(&st.pool)
            .await
            .unwrap();

        let mut brand = BrandStandards {
            name: "Café Trail".into(),
            ..BrandStandards::default()
        };
        brand
            .colors
            .iter_mut()
            .find(|color| color.slug == "primary")
            .unwrap()
            .hex = "#18485b".into();
        brand.logo.primary_asset = Some("missing".into());
        brand.logo.reversed_asset = Some("discarded".into());
        brand.logo.mono_asset = Some("also-missing".into());
        brand.logo.mark_asset = Some("existing".into());
        crate::studio::save_brand(&st.site, &brand).await.unwrap();

        let owner = Some(fixture.owner.as_str());
        let response = fixture.request("/files/brand.json", owner, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(response.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .contains("filename*=UTF-8''Caf%C3%A9%20Trail%20brand.json"));
        let exported = body(response).await;
        let wrapper: Value = serde_json::from_slice(&exported).unwrap();
        assert_eq!(wrapper["format"], FORMAT);
        assert_eq!(wrapper["version"], VERSION);
        assert!(wrapper["exported_at"].as_i64().is_some());
        assert_eq!(wrapper["brand"]["logo"]["primary_asset"], "missing");

        let response = fixture
            .request("/files/brand-import", owner, Some(exported))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<Value>(&body(response).await).unwrap(),
            json!({ "ok": true, "name": brand.name })
        );

        let active = st.brand.read().await;
        assert_eq!(active.name, brand.name);
        assert_eq!(active.colors, brand.colors);
        assert_eq!(active.voice, brand.voice);
        assert_eq!(active.logo.primary_asset, None);
        assert_eq!(active.logo.reversed_asset, None);
        assert_eq!(active.logo.mono_asset, None);
        assert_eq!(active.logo.mark_asset, brand.logo.mark_asset);

        let versions: Vec<(i64, bool)> =
            sqlx::query_as("SELECT version, is_active FROM brands ORDER BY version")
                .fetch_all(&st.pool)
                .await
                .unwrap();
        assert_eq!(versions, vec![(1, false), (2, true)]);
        let audit: String =
            sqlx::query_scalar("SELECT detail_json FROM audit_log WHERE action = 'brand.imported'")
                .fetch_one(&st.pool)
                .await
                .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&audit).unwrap(),
            json!({ "name": brand.name })
        );
    }

    #[tokio::test]
    async fn import_accepts_bare_brand_and_refuses_validation_errors_and_oversized_body() {
        let fixture = Fixture::new().await;
        let owner = Some(fixture.owner.as_str());
        let mut brand = BrandStandards::default();
        brand.colors.retain(|color| color.slug != "surface");
        let response = fixture
            .request(
                "/files/brand-import",
                owner,
                Some(serde_json::to_vec(&brand).unwrap()),
            )
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let json: Value = serde_json::from_slice(&body(response).await).unwrap();
        assert!(json["error"]
            .as_str()
            .unwrap()
            .contains("missing required colour token `surface`"));

        let response = fixture
            .request(
                "/files/brand-import",
                owner,
                Some(vec![b' '; MAX_IMPORT_BYTES + 1]),
            )
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let json: Value = serde_json::from_slice(&body(response).await).unwrap();
        assert!(json["error"].as_str().unwrap().contains("1 MB"));
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM brands")
            .fetch_one(&fixture.state.pool)
            .await
            .unwrap();
        assert_eq!(count, 0);

        let bare = serde_json::to_vec(&BrandStandards::default()).unwrap();
        let response = fixture
            .request("/files/brand-import", owner, Some(bare))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    // The shared writer uses stored entries, so the test can read their local
    // headers and contents without another ZIP dependency.
    fn zip_entries(mut zip: &[u8]) -> HashMap<&str, &[u8]> {
        let mut files = HashMap::new();
        while zip.starts_with(b"PK\x03\x04") {
            let size = u32::from_le_bytes(zip[18..22].try_into().unwrap()) as usize;
            let name_len = u16::from_le_bytes(zip[26..28].try_into().unwrap()) as usize;
            let extra_len = u16::from_le_bytes(zip[28..30].try_into().unwrap()) as usize;
            let name = std::str::from_utf8(&zip[30..30 + name_len]).unwrap();
            let start = 30 + name_len + extra_len;
            assert!(files.insert(name, &zip[start..start + size]).is_none());
            zip = &zip[start + size..];
        }
        assert!(zip.starts_with(b"PK\x01\x02"));
        files
    }

    #[tokio::test]
    async fn zip_includes_checked_final_assets_and_lists_skips() {
        let fixture = Fixture::new().await;
        let final_bytes = b"%PDF-final";
        fixture
            .asset("a", "Trail / Guide", "final", final_bytes)
            .await;
        fixture
            .asset("b", "Trail / Guide", "final", b"%PDF-second")
            .await;
        fixture
            .asset("c", "Needs review", "review", b"%PDF-review")
            .await;
        fixture
            .asset("d", "Bad file", "final", b"invalid PDF")
            .await;
        fixture
            .asset("e", "Unknown rights", "final", b"%PDF-upload")
            .await;
        fixture
            .asset("f", "Derived file", "final", b"%PDF-derived")
            .await;
        sqlx::query("UPDATE assets SET origin = 'upload' WHERE id = 'e'")
            .execute(&fixture.state.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE assets SET parent_id = 'e' WHERE id = 'f'")
            .execute(&fixture.state.pool)
            .await
            .unwrap();

        let response = fixture
            .request("/files/assets.zip", Some(&fixture.owner), None)
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/zip");
        assert!(response.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment; filename=\"Juggernaught assets.zip\""));
        let zip = body(response).await;
        let files = zip_entries(&zip);
        let brand: Value = serde_json::from_slice(files["brand.json"]).unwrap();
        assert_eq!(brand["format"], FORMAT);
        assert_eq!(files["social/Trail - Guide.pdf"], final_bytes);
        assert_eq!(files["social/Trail - Guide-2.pdf"], b"%PDF-second");
        assert_eq!(files.len(), 5);
        let manifest: Vec<Value> = serde_json::from_slice(files["manifest.json"]).unwrap();
        assert_eq!(manifest.len(), 2);
        let sha = jugg_crypto::sha256_hex(final_bytes);
        assert_eq!(
            manifest[0],
            json!({
                "id": "a", "title": "Trail / Guide", "kind": "social_post",
                "file": "social/Trail - Guide.pdf", "sha256": sha
            })
        );
        let skipped = std::str::from_utf8(files["SKIPPED.txt"]).unwrap();
        assert!(skipped.contains("Needs review: awaiting approval (review)"));
        assert!(skipped.contains("Bad file:"));
        assert!(skipped.contains("Unknown rights:"));
        assert!(skipped.contains("Derived file: the image it was made from:"));
        let checks: Vec<(String, String, bool)> = sqlx::query_as(
            "SELECT asset_id, sha256, passed FROM export_checks WHERE destination = 'assets_zip' ORDER BY asset_id",
        ).fetch_all(&fixture.state.pool).await.unwrap();
        assert_eq!(
            checks,
            vec![
                (String::from("a"), sha, true),
                (
                    String::from("b"),
                    jugg_crypto::sha256_hex(b"%PDF-second"),
                    true
                )
            ]
        );
    }

    #[tokio::test]
    async fn every_portable_route_requires_an_owner() {
        let fixture = Fixture::new().await;
        let editor = Fixture::cookie(
            &fixture.state,
            "editor@example.test",
            jugg_core::Role::Editor,
        )
        .await;
        for (path, body) in [
            ("/files/brand.json", None),
            ("/files/brand-import", Some(b"{}".to_vec())),
            ("/files/assets.zip", None),
        ] {
            assert_eq!(
                fixture.request(path, None, body.clone()).await.status(),
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                fixture.request(path, Some(&editor), body).await.status(),
                StatusCode::FORBIDDEN
            );
        }
    }
}
