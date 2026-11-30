//! Website builder: pages in SQLite, immutable releases on disk, atomic switch.
//!
//! ```text
//! site_save_page ─▶ site_pages (draft) ─▶ /_preview/… (owner only)
//! site_publish (owner approves) ─▶ build: validate + media + fonts
//!     ─▶ data/site/releases/<deploy>/  ─▶ symlink data/site/current  (instant, atomic)
//! site_rollback ─▶ point `current` at the previous release
//! ```

use crate::server::AppState;
use async_trait::async_trait;
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use jugg_brand::BrandStandards;
use jugg_core::{Config, Risk};
use jugg_crypto::{Keyring, Signer};
use jugg_db::sqlx::{self, SqlitePool};
use jugg_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use jugg_web::{Block, FontFace, Image, Override, Page, SiteContext};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;

/// What the site tools need (a subset of AppState, so tools can live inside it).
#[derive(Clone)]
pub struct SiteEnv {
    pub pool: SqlitePool,
    pub cfg: Arc<Config>,
    pub brand: Arc<RwLock<BrandStandards>>,
    pub signer: Arc<Signer>,
    pub ring: Arc<Keyring>,
}

const KEEP_RELEASES: usize = 5;
/// The first website (the one Juggernaught started with).
pub const MAIN: &str = "main";

impl SiteEnv {
    /// Where a site's releases live on this box: the main site keeps its old place.
    fn site_root(&self, site: &str) -> PathBuf {
        if site == MAIN { self.cfg.data_dir.join("site") } else { self.cfg.data_dir.join("sites").join(site) }
    }

    /// The main site's address when it's served from this box.
    pub fn public_url(&self) -> String {
        match (&self.cfg.domain, self.cfg.dev) {
            (Some(d), false) => format!("https://{d}"),
            _ => format!("http://site.localhost:{}", self.cfg.listen_http.rsplit(':').next().unwrap_or("3700")),
        }
    }

    /// A site's public address: its own domain once it has one, else where this box
    /// shows it.
    pub async fn url_of(&self, site: &str) -> String {
        let host: Option<String> = sqlx::query_scalar("SELECT host FROM sites WHERE id = ?").bind(site).fetch_optional(&self.pool).await.ok().flatten().flatten();
        match host {
            Some(h) if !self.cfg.dev || site != MAIN => format!("https://{h}"),
            _ if site == MAIN => self.public_url(),
            _ => format!("http://{site}.site.localhost:{}", self.cfg.listen_http.rsplit(':').next().unwrap_or("3700")),
        }
    }

    /// The site id for `site` (an id, a name or a hostname); the main site when empty.
    pub async fn resolve_site(&self, site: Option<&str>) -> Result<String, String> {
        let Some(s) = site.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(MAIN.into()) };
        let s = s.to_ascii_lowercase();
        let id: Option<String> = sqlx::query_scalar("SELECT id FROM sites WHERE id = ? OR lower(name) = ? OR host = ? LIMIT 1").bind(&s).bind(&s).bind(&s).fetch_optional(&self.pool).await.map_err(|e| e.to_string())?;
        match id {
            Some(id) => Ok(id),
            None => Err(format!("There's no website called “{s}”. Sites: {}", self.site_names().await.join(", "))),
        }
    }

    pub async fn site_names(&self) -> Vec<String> {
        sqlx::query_scalar::<_, String>("SELECT name FROM sites ORDER BY created_at").fetch_all(&self.pool).await.unwrap_or_default()
    }

    pub async fn pages(&self, site: &str) -> Vec<(Page, String, i64)> {
        let rows: Vec<(String, String, i64)> = sqlx::query_as("SELECT blocks_json, status, updated_at FROM site_pages WHERE site_id = ? AND status != 'archived' ORDER BY slug").bind(site).fetch_all(&self.pool).await.unwrap_or_default();
        rows.into_iter().filter_map(|(j, s, at)| serde_json::from_str::<Page>(&j).ok().map(|p| (p, s, at))).collect()
    }

    pub async fn save_page(&self, site: &str, page: Page) -> Result<jugg_web::Report, String> {
        self.save_page_reviewed(site, page, true).await
    }

    /// Save a page draft; `review` runs the copy Final Pass on it (an accepted
    /// suggestion saves without a new review, since it was the review's own edit).
    pub async fn save_page_reviewed(&self, site: &str, page: Page, review: bool) -> Result<jugg_web::Report, String> {
        if !jugg_web::valid_slug(&page.slug) {
            return Err(format!("“{}” isn't a valid page address. Use / for the homepage or /about, /services/web …", page.slug));
        }
        let overrides = self.overrides().await;
        let mut ov = overrides.get(&page.slug).cloned().unwrap_or_default();
        ov.extend(overrides.get("*").cloned().unwrap_or_default());
        let report = jugg_web::validate_page(&page, &ov);
        let json = serde_json::to_string(&page).map_err(|e| e.to_string())?;
        sqlx::query(
            "INSERT INTO site_pages (id, site_id, slug, title, blocks_json, status, updated_at) VALUES (?,?,?,?,?,'draft',?)
             ON CONFLICT(site_id, slug) DO UPDATE SET title = excluded.title, blocks_json = excluded.blocks_json, status = 'draft', updated_at = excluded.updated_at",
        )
        .bind(jugg_core::new_id())
        .bind(site)
        .bind(&page.slug)
        .bind(&page.title)
        .bind(json)
        .bind(jugg_core::now_unix())
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        let _ = jugg_db::audit::append(&self.pool, Some(&self.signer), "agent", "site.page_saved", &json!({ "site": site, "slug": page.slug })).await;
        if review {
            crate::copy_review::review_page(self, site, &page).await?;
        }
        Ok(report)
    }

    pub async fn overrides(&self) -> HashMap<String, Vec<Override>> {
        let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT rule, target, reason FROM standards_overrides WHERE revoked_at IS NULL AND rule != 'brand.gate'").fetch_all(&self.pool).await.unwrap_or_default();
        let mut m: HashMap<String, Vec<Override>> = HashMap::new();
        for (rule, target, reason) in rows {
            m.entry(target).or_default().push(Override { rule, reason });
        }
        m
    }

    /// Fonts for the brand: bundled Plus Jakarta Sans, others from the Google Fonts repo (cached).
    pub(crate) async fn fonts(&self, brand: &BrandStandards) -> (Vec<FontFace>, Vec<(String, Vec<u8>)>) {
        let mut faces = Vec::new();
        let mut files = Vec::new();
        for family in brand.font_families() {
            let found: Vec<(String, Vec<u8>, String)> = if family == "Plus Jakarta Sans" {
                bundled_jakarta().map(|b| ("PlusJakartaSans-Variable.ttf".to_string(), b, "200 800".to_string())).into_iter().collect()
            } else {
                let f = google_font(&self.cfg.data_dir.join("fonts"), family).await;
                if !f.is_empty() {
                    jugg_print::load_fonts(&self.cfg.data_dir.join("fonts"));
                }
                f
            };
            if found.is_empty() {
                tracing::warn!(family, "font not available; the site falls back to system fonts");
            }
            for (name, bytes, weight) in found {
                faces.push(FontFace { family: family.to_string(), url: format!("/fonts/{name}"), weight, format: "truetype".into() });
                files.push((format!("fonts/{name}"), bytes));
            }
        }
        (faces, files)
    }

    /// Resolve `asset:<id>` images: approved assets only, resized and re-encoded.
    async fn media(&self, pages: &mut [Page]) -> (Vec<(String, Vec<u8>)>, HashMap<String, Vec<String>>, Vec<(String, String)>) {
        let mut files = Vec::new();
        // Which asset each published media file came from.
        let mut used: Vec<(String, String)> = Vec::new();
        let mut problems: HashMap<String, Vec<String>> = HashMap::new();
        let mut cache: HashMap<String, Image> = HashMap::new();
        for page in pages.iter_mut() {
            let slug = page.slug.clone();
            for img in images_mut(page) {
                let Some(id) = img.src.strip_prefix("asset:").map(str::to_string) else { continue };
                if let Some(done) = cache.get(&id) {
                    img.src = done.src.clone();
                    img.width = done.width;
                    img.height = done.height;
                    img.bytes = done.bytes;
                    continue;
                }
                let row: Option<(String, String, String, Option<i64>, Option<String>, Option<String>)> =
                    sqlx::query_as("SELECT storage_path, status, sha256, discarded_at, origin, rights FROM assets WHERE id = ?").bind(&id).fetch_optional(&self.pool).await.ok().flatten();
                let Some((stored, status, sha, discarded, origin, rights)) = row else {
                    problems.entry(slug.clone()).or_default().push(format!("image {id} doesn't exist"));
                    continue;
                };
                if stored.contains('/') || stored.contains("..") {
                    problems.entry(slug.clone()).or_default().push(format!("image {id} can't be read"));
                    continue;
                }
                let Ok(bytes) = std::fs::read(self.cfg.assets_dir().join(&stored)) else {
                    problems.entry(slug.clone()).or_default().push(format!("image {id} is missing its file"));
                    continue;
                };
                let mut state = crate::export::asset_state(&status, discarded.is_some(), &sha, &bytes);
                state.extend(crate::export::rights(origin.as_deref(), rights.as_deref()));
                if crate::export::blocked(&state) {
                    let why: Vec<&str> = state.iter().map(|f| f.message.as_str()).collect();
                    problems.entry(slug.clone()).or_default().push(format!("image {id}: {}", why.join("; ")));
                    continue;
                }
                match tokio::task::spawn_blocking(move || optimise(&stored, &bytes)).await {
                    Ok(Some((name, out, w, h))) => {
                        img.src = format!("/media/{name}");
                        img.width = w;
                        img.height = h;
                        img.bytes = Some(out.len() as u64);
                        cache.insert(id.clone(), img.clone());
                        used.push((format!("media/{name}"), id));
                        files.push((format!("media/{name}"), out));
                    }
                    _ => problems.entry(slug.clone()).or_default().push(format!("image {id} couldn't be processed")),
                }
            }
        }
        (files, problems, used)
    }

    pub async fn build(&self, site: &str) -> Result<(jugg_web::Built, Vec<(String, Vec<u8>)>, Vec<(String, String)>), String> {
        let brand = self.brand.read().await.clone();
        let mut pages: Vec<Page> = self.pages(site).await.into_iter().map(|(p, _, _)| p).collect();
        if pages.is_empty() {
            return Err("There are no pages yet. Ask me to build your homepage first.".into());
        }
        let (mut extra, problems, used) = self.media(&mut pages).await;
        let (faces, font_files) = self.fonts(&brand).await;
        extra.extend(font_files);
        let overrides = self.overrides().await;
        let host: Option<String> = sqlx::query_scalar("SELECT host FROM sites WHERE id = ?").bind(site).fetch_optional(&self.pool).await.ok().flatten().flatten();
        let base = host.map(|h| format!("https://{h}")).or_else(|| self.cfg.domain.as_ref().filter(|_| !self.cfg.dev && site == MAIN).map(|d| format!("https://{d}")));
        let mut built = jugg_web::build_site(&pages, &brand, &faces, &overrides, base.as_deref()).map_err(|e| e.to_string())?;
        // The brand logo kit: header lockup (adopted logos only; otherwise the
        // name in type), favicon from the icon, and the icon PNG email
        // signatures link to.
        let (kit, adopted) = crate::studio::logo_kit(self).await;
        let surface = brand.color("surface").unwrap_or("#faf8f4").to_string();
        let k2 = kit.clone();
        let b2 = brand.clone();
        let (header_svg, icon_svg) = tokio::task::spawn_blocking(move || (k2.lockup_on(&b2, &surface), k2.icon_on(&b2, &surface))).await.map_err(|e| e.to_string())?;
        if let Some(f) = built.files.iter_mut().find(|(p, _)| p == "favicon.svg") {
            f.1 = icon_svg.into_bytes();
        }
        if let Some((path, png)) = crate::studio::email_icon(&kit) {
            extra.push((path, png));
        }
        if adopted {
            let svg = header_svg;
            let ar = jugg_print::logo::aspect(&svg);
            // Stacked lockups (mark above the name) need more height to stay legible.
            let (class, h) = if ar < 2.2 { ("brand brand-stacked", 56.0) } else { ("brand", 36.0) };
            let name = format!("media/logo-{}.svg", &jugg_crypto::sha256_hex(svg.as_bytes())[..10]);
            let img = format!("<a class=\"{class}\" href=\"/\"><img src=\"/{name}\" alt=\"{alt}\" width=\"{iw}\" height=\"{h}\"></a>", alt = brand.name.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;"), iw = (ar * h).round());
            let plain = format!("<a class=\"brand\" href=\"/\">{}</a>", brand.name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;"));
            for (path, bytes) in built.files.iter_mut() {
                if path.ends_with(".html") {
                    *bytes = String::from_utf8_lossy(bytes).replacen(&plain, &img, 1).into_bytes();
                }
            }
            extra.push((name, svg.into_bytes()));
        }
        for (slug, report) in built.reports.iter_mut() {
            for p in problems.get(slug.as_str()).into_iter().flatten() {
                // Not overridable: only approved, unchanged images go public.
                report.violations.push(jugg_web::Violation { rule: "site.unapproved_media".into(), level: jugg_web::rule_level("site.unapproved_media"), message: p.clone(), overridden: false });
            }
        }
        Ok((built, extra, used))
    }

    /// Build, validate and switch the live site. Only runs after owner approval.
    pub async fn publish(&self, site: &str, by: &str) -> Result<String, String> {
        self.publish_with(site, by, false).await
    }

    /// `anyway`: the owner chose to publish despite standards that allow it; each
    /// broken rule is recorded as their override. Security rules still block.
    pub async fn publish_with(&self, site: &str, by: &str, anyway: bool) -> Result<String, String> {
        // Drafts saved after this moment aren't in this release, so they stay drafts.
        let started = jugg_core::now_unix();
        let (mut built, mut extra, mut used) = self.build(site).await?;
        if !built.publishable() && anyway {
            let mut recorded = 0;
            for (slug, r) in &built.reports {
                for v in r.violations.iter().filter(|v| v.level == jugg_web::Level::Error && !v.overridden && rule_info(&v.rule).0) {
                    sqlx::query("INSERT INTO standards_overrides (id, rule, target, reason, user_id, created_at) VALUES (?,?,?,?,?,?)")
                        .bind(jugg_core::new_id())
                        .bind(&v.rule)
                        .bind(slug)
                        .bind("Owner chose to publish anyway")
                        .bind(by)
                        .bind(jugg_core::now_unix())
                        .execute(&self.pool)
                        .await
                        .map_err(|e| e.to_string())?;
                    recorded += 1;
                }
            }
            if recorded > 0 {
                let _ = jugg_db::audit::append(&self.pool, Some(&self.signer), by, "site.published_anyway", &json!({ "overrides": recorded })).await;
                (built, extra, used) = self.build(site).await?;
            }
        }
        if !built.publishable() {
            let mut lines = Vec::new();
            let mut all_overridable = true;
            for (slug, r) in &built.reports {
                for v in r.violations.iter().filter(|v| v.level == jugg_web::Level::Error && !v.overridden) {
                    let (overridable, why) = rule_info(&v.rule);
                    all_overridable &= overridable;
                    let page = if slug == "/" { "Homepage".to_string() } else { slug.clone() };
                    lines.push(format!("• {page}: {}. {why}", v.message));
                }
            }
            let next = if all_overridable {
                "Ask me in chat to fix it, or press Publish anyway to go live as it is (I'll note that you chose to)."
            } else {
                "Ask me in chat to fix it; security standards can't be skipped."
            };
            return Err(format!("Not published yet. {} to sort out:\n{}\n\n{next}", if lines.len() == 1 { "One thing".to_string() } else { format!("{} things", lines.len()) }, lines.join("\n")));
        }
        // Copy Final Pass: suggestions must be decided first. Publish anyway
        // keeps the copy as written (recorded as declining them).
        let waiting = crate::copy_review::waiting_pages(self, site).await;
        if !waiting.is_empty() {
            if anyway {
                crate::copy_review::decline_site(self, site, by).await?;
            } else {
                let pages: Vec<String> = waiting.iter().map(|s| if s == "/" { "the homepage".to_string() } else { s.clone() }).collect();
                return Err(format!("Not published yet. There are copy suggestions waiting on {}: accept or decline them under Copy suggestions on the Website page, or press Publish anyway to keep the words as written.", pages.join(", ")));
            }
        }
        // Final export: every file is checked as the bytes that go out (after
        // resizing and re-encoding), before anything is written or uploaded.
        // These checks can't be skipped, Publish anyway included.
        let mut findings = Vec::new();
        let mut media = Vec::new();
        for (path, bytes) in built.files.iter().chain(extra.iter()) {
            let f = crate::export::check_bytes(path, bytes);
            if path.starts_with("media/") || !f.is_empty() {
                let asset = used.iter().find(|(p, _)| p == path).map(|(_, a)| a.clone());
                media.push(json!({ "path": path, "asset": asset, "sha256": jugg_crypto::sha256_hex(bytes), "findings": f }));
            }
            findings.extend(f);
        }
        let site_dest = format!("site:{site}");
        if crate::export::blocked(&findings) {
            crate::export::record(&self.pool, None, &site_dest, "", &findings, Some(by)).await;
            return Err(format!("Not published. {}\n\nAsk me in chat to remake it; this check can't be skipped.", crate::export::explain("The website", &findings)));
        }
        let id = jugg_core::new_id();
        let releases = self.site_root(site).join("releases");
        let dir = releases.join(&id);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut hasher = Vec::new();
        for (path, bytes) in built.files.iter().chain(extra.iter()) {
            if path.contains("..") || path.starts_with('/') {
                return Err(format!("refusing unsafe path {path}"));
            }
            let full = dir.join(path);
            if let Some(p) = full.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            std::fs::write(&full, bytes).map_err(|e| e.to_string())?;
            hasher.extend_from_slice(path.as_bytes());
            hasher.extend_from_slice(jugg_crypto::sha256_hex(bytes).as_bytes());
        }
        swap_current(&self.site_root(site), &id).map_err(|e| e.to_string())?;
        // Hosted elsewhere: send the same files to the site's server.
        let remote = crate::hosting::upload(self, site, &dir).await;
        let content_sha = jugg_crypto::sha256_hex(&hasher);
        crate::export::record(&self.pool, None, &site_dest, &content_sha, &findings, Some(by)).await;
        let report = json!({
            "pages": built.reports.iter().map(|(s, r)| json!({ "slug": s, "violations": r.violations })).collect::<Vec<_>>(),
            "export": { "policy": crate::export::POLICY, "media": media },
        });
        sqlx::query("UPDATE site_deploys SET status = 'superseded' WHERE status = 'live' AND site_id = ?").bind(site).execute(&self.pool).await.map_err(|e| e.to_string())?;
        sqlx::query("INSERT INTO site_deploys (id, status, report_json, content_sha256, created_by, created_at, live_at, site_id) VALUES (?,'live',?,?,?,?,?,?)")
            .bind(&id)
            .bind(report.to_string())
            .bind(&content_sha)
            .bind(Some(by).filter(|b| b.len() == 36))
            .bind(jugg_core::now_unix())
            .bind(jugg_core::now_unix())
            .bind(site)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        sqlx::query("UPDATE site_pages SET status = 'published' WHERE status = 'draft' AND site_id = ? AND updated_at < ?").bind(site).bind(started).execute(&self.pool).await.map_err(|e| e.to_string())?;
        prune_releases(&releases, &id);
        let _ = jugg_db::audit::append(&self.pool, Some(&self.signer), by, "site.published", &json!({ "site": site, "deploy": id, "pages": built.reports.len() })).await;
        let warnings: usize = built.reports.iter().map(|(_, r)| r.warnings().count()).sum();
        let url = self.url_of(site).await;
        let notes = if warnings > 0 { format!(", {warnings} note(s) to look at") } else { String::new() };
        match remote {
            Some(Err(e)) => Err(format!("The new version is ready here, but sending it to your server failed: {e}. Fix that on the Go live page and publish again.")),
            Some(Ok(server)) => Ok(format!("The website is live at {url} ({} page(s){notes}), sent to {server}.", built.reports.len())),
            None => Ok(format!("The website is live at {url} ({} page(s){notes}).", built.reports.len())),
        }
    }

    pub async fn rollback(&self, site: &str, by: &str) -> Result<String, String> {
        let prev: Option<String> = sqlx::query_scalar("SELECT id FROM site_deploys WHERE status = 'superseded' AND site_id = ? ORDER BY live_at DESC LIMIT 1").bind(site).fetch_optional(&self.pool).await.map_err(|e| e.to_string())?;
        let Some(prev) = prev else { return Err("There's no earlier version to go back to.".into()) };
        let dir = self.site_root(site).join("releases").join(&prev);
        if !dir.exists() {
            return Err("The earlier version was cleaned up and can't be restored.".into());
        }
        // An image approved then has since been discarded or rejected: going back
        // would put it public again.
        let report: Option<String> = sqlx::query_scalar("SELECT report_json FROM site_deploys WHERE id = ?").bind(&prev).fetch_optional(&self.pool).await.map_err(|e| e.to_string())?.flatten();
        let ids = released_assets(report.as_deref().unwrap_or("{}"));
        let mut withdrawn = Vec::new();
        for a in &ids {
            let row: Option<(String, String, Option<i64>)> = sqlx::query_as("SELECT title, status, discarded_at FROM assets WHERE id = ?").bind(a).fetch_optional(&self.pool).await.map_err(|e| e.to_string())?;
            match row {
                Some((_, status, None)) if status == "final" => {}
                Some((title, _, _)) => withdrawn.push(format!("“{title}”")),
                None => withdrawn.push("an image that's no longer in Assets".into()),
            }
        }
        if !withdrawn.is_empty() {
            return Err(format!("The earlier version uses {} that you've since withdrawn, so it can't go back up. Publish the current pages instead, or ask me to rebuild that version without it.", withdrawn.join(", ")));
        }
        if let Some(Err(e)) = crate::hosting::upload(self, site, &dir).await {
            return Err(format!("Couldn't send the earlier version to your server: {e}"));
        }
        swap_current(&self.site_root(site), &prev).map_err(|e| e.to_string())?;
        sqlx::query("UPDATE site_deploys SET status = 'rolled_back' WHERE status = 'live' AND site_id = ?").bind(site).execute(&self.pool).await.map_err(|e| e.to_string())?;
        sqlx::query("UPDATE site_deploys SET status = 'live', live_at = ? WHERE id = ?").bind(jugg_core::now_unix()).bind(&prev).execute(&self.pool).await.map_err(|e| e.to_string())?;
        let _ = jugg_db::audit::append(&self.pool, Some(&self.signer), by, "site.rolled_back", &json!({ "site": site, "to": prev })).await;
        Ok(format!("Rolled back. {} is showing the previous version again.", self.url_of(site).await))
    }
}

/// The assets a release was built from (empty for releases made before export
/// checks were recorded).
fn released_assets(report_json: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(report_json).unwrap_or_default();
    let mut ids: Vec<String> = v["export"]["media"].as_array().into_iter().flatten().filter_map(|m| m["asset"].as_str().map(str::to_string)).collect();
    ids.sort();
    ids.dedup();
    ids
}

fn images_mut(page: &mut Page) -> Vec<&mut Image> {
    let mut out = Vec::new();
    for b in page.blocks.iter_mut() {
        match b {
            Block::Hero { image: Some(i), .. } => out.push(i),
            Block::Gallery { images, .. } => out.extend(images.iter_mut()),
            Block::Cards { cards, .. } => out.extend(cards.iter_mut().filter_map(|c| c.image.as_mut())),
            _ => {}
        }
    }
    out
}

/// ≤1600 px wide; photos → JPEG q82, graphics with transparency → PNG, SVG as is.
fn optimise(stored: &str, bytes: &[u8]) -> Option<(String, Vec<u8>, u32, u32)> {
    let stem: String = stored.chars().take(16).collect();
    if stored.ends_with(".svg") {
        let s = String::from_utf8_lossy(bytes);
        let num = |attr: &str| -> Option<u32> {
            let i = s.find(&format!("{attr}=\""))? + attr.len() + 2;
            s[i..].split(|c: char| !c.is_ascii_digit() && c != '.').next()?.parse::<f32>().ok().map(|f| f as u32)
        };
        let (w, h) = (num("width").unwrap_or(800), num("height").unwrap_or(600));
        return Some((format!("{stem}.svg"), bytes.to_vec(), w.max(1), h.max(1)));
    }
    let original = image::load_from_memory(bytes).ok()?;
    let has_alpha = original.color().has_alpha() && original.to_rgba8().pixels().any(|p| p[3] < 255);
    // Step down quality, then size, until the image fits the page budget, so a
    // publish never stops on a heavy photo. The smallest try is kept regardless.
    let mut best: Option<(String, Vec<u8>, u32, u32)> = None;
    'sizes: for max_w in [1600u32, 1400, 1200, 1000, 800] {
        let img = if original.width() > max_w { original.resize(max_w, u32::MAX, image::imageops::FilterType::Lanczos3) } else { original.clone() };
        let (w, h) = (img.width(), img.height());
        let tries: &[u8] = if has_alpha { &[0] } else { &[82, 74, 66] };
        for &q in tries {
            let mut out = std::io::Cursor::new(Vec::new());
            let name = if has_alpha {
                img.write_to(&mut out, image::ImageFormat::Png).ok()?;
                format!("{stem}-{w}.png")
            } else {
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q).encode_image(&img.to_rgb8()).ok()?;
                format!("{stem}-{w}.jpg")
            };
            let out = out.into_inner();
            let fits = (out.len() as u64) <= IMAGE_TARGET;
            best = Some((name, out, w, h));
            if fits {
                break 'sizes;
            }
        }
        if original.width() <= max_w && max_w < 1000 {
            break;
        }
    }
    best
}

/// Whether the owner may override a web standard, and why it exists.
fn rule_info(id: &str) -> (bool, &'static str) {
    jugg_web::RULES.iter().find(|r| r.id == id).map(|r| (r.chat_overridable, r.why)).unwrap_or((false, ""))
}

/// Comfortably under the web standards' 300 KB per-image limit.
const IMAGE_TARGET: u64 = 280 * 1024;

#[cfg(test)]
mod optimise_tests {
    #[test]
    fn heavy_photos_fit_the_budget() {
        // Noise is the worst case for JPEG: it must still come in under budget.
        let mut seed = 1u32;
        let img = image::RgbImage::from_fn(2400, 1600, |_, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            image::Rgb([seed as u8, (seed >> 8) as u8, (seed >> 16) as u8])
        });
        let mut raw = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img).write_to(&mut raw, image::ImageFormat::Png).unwrap();
        let (name, out, w, _) = super::optimise("abcdef0123456789.png", &raw.into_inner()).unwrap();
        assert!(name.ends_with(".jpg"), "{name}");
        assert!(w <= 1600);
        assert!(out.len() as u64 <= super::IMAGE_TARGET, "{} KB", out.len() / 1024);
    }
}

fn bundled_jakarta() -> Option<Vec<u8>> {
    let root = std::env::var("LEPTOS_SITE_ROOT").unwrap_or_else(|_| "target/site".into());
    [PathBuf::from(&root).join("fonts/PlusJakartaSans-Variable.ttf"), PathBuf::from("public/fonts/PlusJakartaSans-Variable.ttf")].iter().find_map(|p| std::fs::read(p).ok())
}

/// Fetch a family from the google/fonts repo once; cached with its licence.
/// CSS weight for a static Google Fonts file name ("Poppins-SemiBold.ttf" → 600).
fn static_weight(name: &str) -> Option<u16> {
    let style = name.rsplit_once('-').map(|(_, s)| s).unwrap_or("").trim_end_matches(".ttf");
    Some(match style {
        "Thin" => 100,
        "ExtraLight" => 200,
        "Light" => 300,
        "Regular" => 400,
        "Medium" => 500,
        "SemiBold" => 600,
        "Bold" => 700,
        "ExtraBold" => 800,
        "Black" => 900,
        _ => return None,
    })
}

/// The family's upright files as (public name, bytes, CSS weight): one variable file
/// ("100 900"), or the static weights from Regular to Black (renderers without
/// variable-font support need real weights to draw bold headings bold).
async fn google_font(cache: &FsPath, family: &str) -> Vec<(String, Vec<u8>, String)> {
    let dir_name: String = family.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if dir_name.is_empty() {
        return vec![];
    }
    let local = cache.join(&dir_name);
    let describe = |name: &str| -> Option<String> {
        if name.contains("wght") {
            Some("100 900".into())
        } else {
            static_weight(name).or(Some(400)).map(|w| w.to_string())
        }
    };
    let cached: Vec<(String, Vec<u8>, String)> = std::fs::read_dir(&local)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "ttf"))
                .filter_map(|p| {
                    let name = p.file_name()?.to_string_lossy().to_string();
                    Some((public_font_name(&name), std::fs::read(&p).ok()?, describe(&name)?))
                })
                .collect()
        })
        .unwrap_or_default();
    // Older caches kept a single static file (often Bold): refetch until Regular is there.
    if cached.iter().any(|(_, _, w)| w == "100 900" || w == "400") {
        return cached;
    }
    let Ok(http) = reqwest::Client::builder().user_agent("juggernaught-os").timeout(std::time::Duration::from_secs(30)).build() else { return vec![] };
    for license in ["ofl", "apache", "ufl"] {
        let list: Value = match http.get(format!("https://api.github.com/repos/google/fonts/contents/{license}/{dir_name}")).send().await {
            Ok(r) if r.status().is_success() => match r.json().await {
                Ok(v) => v,
                Err(_) => return vec![],
            },
            _ => continue,
        };
        let Some(files) = list.as_array() else { return vec![] };
        let upright: Vec<&Value> = files.iter().filter(|f| f["name"].as_str().is_some_and(|n| n.ends_with(".ttf") && !n.to_lowercase().contains("italic"))).collect();
        // A variable file covers every weight; otherwise take Regular..Black statics.
        let picks: Vec<&Value> = match upright.iter().find(|f| f["name"].as_str().is_some_and(|n| n.contains("wght"))) {
            Some(v) => vec![*v],
            None => {
                let statics: Vec<&Value> = upright.iter().copied().filter(|f| f["name"].as_str().and_then(static_weight).is_some_and(|w| w >= 400)).collect();
                if statics.is_empty() { upright.iter().copied().min_by_key(|f| f["name"].as_str().map(|n| n.len()).unwrap_or(usize::MAX)).into_iter().collect() } else { statics }
            }
        };
        let mut out = Vec::new();
        for pick in picks {
            let (Some(name), Some(url)) = (pick["name"].as_str(), pick["download_url"].as_str()) else { continue };
            if !url.starts_with("https://raw.githubusercontent.com/google/fonts/") {
                continue;
            }
            let Ok(resp) = http.get(url).send().await else { continue };
            let Ok(bytes) = resp.bytes().await else { continue };
            if std::fs::create_dir_all(&local).is_err() || std::fs::write(local.join(name), &bytes).is_err() {
                continue;
            }
            if let Some(w) = describe(name) {
                out.push((public_font_name(name), bytes.to_vec(), w));
            }
        }
        if let Some(lic) = files.iter().find(|f| f["name"].as_str().is_some_and(|n| n == "OFL.txt" || n == "LICENSE.txt")).and_then(|f| f["download_url"].as_str()) {
            if let Ok(r) = http.get(lic).send().await {
                if let Ok(t) = r.bytes().await {
                    let _ = std::fs::write(local.join("LICENSE.txt"), t);
                }
            }
        }
        return out;
    }
    vec![]
}

fn public_font_name(name: &str) -> String {
    name.replace(['[', ']', ','], "-").replace("--", "-").replace("-.ttf", ".ttf")
}

fn swap_current(root: &FsPath, release: &str) -> std::io::Result<()> {
    let tmp = root.join(".current.tmp");
    let _ = std::fs::remove_file(&tmp);
    #[cfg(unix)]
    std::os::unix::fs::symlink(PathBuf::from("releases").join(release), &tmp)?;
    std::fs::rename(&tmp, root.join("current"))
}

fn prune_releases(releases: &FsPath, keep_id: &str) {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(releases).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    dirs.sort();
    let excess = dirs.len().saturating_sub(KEEP_RELEASES);
    for d in dirs.into_iter().take(excess) {
        if d.file_name().is_some_and(|n| n != keep_id) {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

// ------------------------------------------------------------------ agent tools

const PAGE_HELP: &str = "A page is JSON: {\"slug\":\"/\" or \"/about\", \"title\":\"10–60 chars\", \"description\":\"50–160 chars\", \"nav\":\"Menu label or null\", \
\"blocks\":[…]}. Blocks (each has \"type\" and \"tone\": light|dark|accent; alternate tones): \
hero {eyebrow?, heading, body?, cta?:{label,href}, secondary?:{label,href}, image?:{src,alt,width,height}} — exactly one per page; \
section {eyebrow?, heading, body} — body paragraphs separated by blank lines; \
cards {eyebrow?, heading, cards:[{heading, body, link?, image?}]}; \
gallery {heading?, images:[…]}; cta {heading, body?, cta:{label,href}}; \
contact {heading, form:{name, submit_label, fields:[{name,label,kind:text|email|tel|textarea,required}]}}. \
Images use src \"asset:<asset id>\" of an APPROVED asset (the platform resizes them). Links: https:, mailto:, tel:, /page or #anchor. \
No raw HTML, CSS or JavaScript.";

pub struct SitePages(pub Arc<SiteEnv>);
pub struct SiteSavePage(pub Arc<SiteEnv>);
pub struct SitePublish(pub Arc<SiteEnv>);
pub struct SiteRollback(pub Arc<SiteEnv>);
pub struct SiteOverride(pub Arc<SiteEnv>);

fn spec(name: &str, description: String, input_schema: Value, risk: Risk) -> ToolSpec {
    ToolSpec { name: name.into(), description, input_schema, risk, long_running: false }
}

#[async_trait]
impl Tool for SitePages {
    fn spec(&self) -> ToolSpec {
        spec("site_pages", "List the websites and one site's pages, or get one page's full JSON (pass slug). The owner can have several sites (each with its own domain and pages).".into(), json!({"type":"object","properties":{"slug":{"type":"string"},"site":{"type":"string","description":"which website (its name, id or domain) when there is more than one; the main site if left out"}}}), Risk::Read)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let site = self.0.resolve_site(args["site"].as_str()).await.map_err(ToolError::Args)?;
        let pages = self.0.pages(&site).await;
        if let Some(slug) = args["slug"].as_str() {
            let p = pages.into_iter().find(|(p, _, _)| p.slug == slug).ok_or_else(|| ToolError::Args(format!("no page {slug}")))?;
            return Ok(ToolOutput { summary: format!("{} ({})", p.0.title, p.1), files: vec![], data: serde_json::to_value(&p.0).unwrap_or_default() });
        }
        let list: Vec<Value> = pages.iter().map(|(p, s, _)| json!({ "slug": p.slug, "title": p.title, "status": s, "nav": p.nav })).collect();
        let live: Option<String> = sqlx::query_scalar("SELECT id FROM site_deploys WHERE status = 'live' AND site_id = ?").bind(&site).fetch_optional(&self.0.pool).await.ok().flatten();
        let sites = self.0.site_names().await;
        Ok(ToolOutput {
            summary: format!("Site “{site}”: {} page(s); {}. All sites: {}.", list.len(), if live.is_some() { format!("live at {}", self.0.url_of(&site).await) } else { "not published yet".into() }, sites.join(", ")),
            files: vec![],
            data: json!(list),
        })
    }
}

#[async_trait]
impl Tool for SiteSavePage {
    fn spec(&self) -> ToolSpec {
        spec("site_save_page", format!("Create or replace a website page (saved as a draft; the owner previews it, then publishing makes it live). {PAGE_HELP}"),
            json!({"type":"object","required":["page"],"properties":{"page":{"type":"object","description":"the page JSON described above"},"site":{"type":"string","description":"which website (its name, id or domain) when there is more than one; the main site if left out"}}}), Risk::Modify)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let site = self.0.resolve_site(args["site"].as_str()).await.map_err(ToolError::Args)?;
        let page: Page = serde_json::from_value(args["page"].clone()).map_err(|e| ToolError::Args(format!("page JSON doesn't match the block schema: {e}")))?;
        let report = self.0.save_page(&site, page.clone()).await.map_err(ToolError::Args)?;
        let issues: Vec<String> = report.violations.iter().filter(|v| !v.overridden).map(|v| format!("[{}] {} — {}", format!("{:?}", v.level).to_lowercase(), v.message, v.rule)).collect();
        let prefix = if site == MAIN { "/_preview".to_string() } else { format!("/_preview/@{site}") };
        let preview = format!("{prefix}{}", if page.slug == "/" { "/" } else { &page.slug });
        Ok(ToolOutput {
            summary: if issues.is_empty() { format!("Saved {} as a draft. It passes every web standard. Owner preview: {preview}", page.slug) } else { format!("Saved {} as a draft with {} issue(s) to fix before publishing:\n{}\nPreview: {preview}", page.slug, issues.len(), issues.join("\n")) },
            files: vec![],
            data: json!({ "preview": preview, "publishable": report.publishable() }),
        })
    }
}

#[async_trait]
impl Tool for SiteOverride {
    fn spec(&self) -> ToolSpec {
        let rules: Vec<&str> = jugg_web::RULES.iter().filter(|r| r.chat_overridable).map(|r| r.id).collect();
        spec("site_override", format!("Record the owner's decision to break a web standard for a page (only after they confirmed in chat, having heard why the rule exists). Overridable rules: {}. Security rules cannot be overridden here.", rules.join(", ")),
            json!({"type":"object","required":["rule","slug","reason"],"properties":{"rule":{"type":"string"},"slug":{"type":"string","description":"page slug or * for all pages"},"reason":{"type":"string","description":"the owner's words"}}}), Risk::Modify)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let rule = args["rule"].as_str().unwrap_or_default();
        let r = jugg_web::RULES.iter().find(|r| r.id == rule).ok_or_else(|| ToolError::Args(format!("unknown rule {rule}")))?;
        if !r.chat_overridable {
            return Err(ToolError::Args(format!("{rule} protects visitors' security and can only be changed in Settings → Advanced.")));
        }
        let owner: Option<String> = sqlx::query_scalar("SELECT id FROM users WHERE role = 'owner' LIMIT 1").fetch_optional(&self.0.pool).await.ok().flatten();
        sqlx::query("INSERT INTO standards_overrides (id, rule, target, reason, user_id, created_at) VALUES (?,?,?,?,?,?)")
            .bind(jugg_core::new_id())
            .bind(rule)
            .bind(args["slug"].as_str().unwrap_or("*"))
            .bind(args["reason"].as_str().unwrap_or("owner request"))
            .bind(owner.ok_or_else(|| ToolError::Failed("no owner".into()))?)
            .bind(jugg_core::now_unix())
            .execute(&self.0.pool)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))?;
        let _ = jugg_db::audit::append(&self.0.pool, Some(&self.0.signer), "owner", "standards.override", &args).await;
        Ok(ToolOutput { summary: format!("Override recorded for {rule}. It's logged and visible in Website settings. ({})", r.why), files: vec![], data: Value::Null })
    }
}

#[async_trait]
impl Tool for SitePublish {
    fn spec(&self) -> ToolSpec {
        spec("site_publish", "Publish a website: builds every page, checks all web standards, and switches the live site in one step (the previous version is kept for rollback); a site hosted on the owner's server is sent there. Needs the owner's approval.".into(), json!({"type":"object","properties":{"site":{"type":"string","description":"which website (its name, id or domain) when there is more than one; the main site if left out"}}}), Risk::Publish)
    }
    fn approval_summary(&self, args: &Value) -> String {
        match args["site"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(s) => format!("Publish the website “{}”", s.trim()),
            None => "Publish the main website".into(),
        }
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let site = self.0.resolve_site(args["site"].as_str()).await.map_err(ToolError::Args)?;
        let msg = self.0.publish(&site, "owner").await.map_err(ToolError::Failed)?;
        Ok(ToolOutput { summary: msg, files: vec![], data: Value::Null })
    }
}

#[async_trait]
impl Tool for SiteRollback {
    fn spec(&self) -> ToolSpec {
        spec("site_rollback", "Put the previous version of a website back live. Needs the owner's approval.".into(), json!({"type":"object","properties":{"site":{"type":"string","description":"which website (its name, id or domain) when there is more than one; the main site if left out"}}}), Risk::Publish)
    }
    fn approval_summary(&self, args: &Value) -> String {
        match args["site"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(s) => format!("Roll the website “{}” back to its previous version", s.trim()),
            None => "Roll the main website back to its previous version".into(),
        }
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let site = self.0.resolve_site(args["site"].as_str()).await.map_err(ToolError::Args)?;
        let msg = self.0.rollback(&site, "owner").await.map_err(ToolError::Failed)?;
        Ok(ToolOutput { summary: msg, files: vec![], data: Value::Null })
    }
}

// ------------------------------------------------------------------ approvals

pub struct DbApprovals {
    pub pool: SqlitePool,
}

#[async_trait]
impl jugg_tools::ApprovalSink for DbApprovals {
    async fn request(&self, tool: &str, args: Value, summary: String, ctx: &ToolContext) -> Result<String, ToolError> {
        let id = jugg_core::new_id();
        let conversation = ctx.job_dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        sqlx::query("INSERT INTO approvals (id, action, risk, summary, payload_json, status, requested_at) VALUES (?,?,'publish',?,?,'pending',?)")
            .bind(&id)
            .bind(tool)
            .bind(&summary)
            .bind(json!({ "tool": tool, "args": args, "conversation": conversation }).to_string())
            .bind(jugg_core::now_unix())
            .execute(&self.pool)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))?;
        Ok(id)
    }
}

/// How long a pending approval stays open.
pub const APPROVAL_TTL_SECS: i64 = 24 * 3600;

pub async fn approvals_since(st: &AppState, conversation: &str, since: i64) -> Vec<crate::api::ApprovalView> {
    let rows: Vec<(String, String, String, String)> =
        sqlx::query_as("SELECT id, summary, status, payload_json FROM approvals WHERE status = 'pending' AND requested_at >= ? ORDER BY requested_at").bind(since).fetch_all(&st.pool).await.unwrap_or_default();
    rows.into_iter()
        .filter(|(_, _, _, p)| serde_json::from_str::<Value>(p).ok().is_some_and(|v| v["conversation"] == conversation))
        .map(|(id, summary, status, _)| crate::api::ApprovalView { id, summary, status, result: None })
        .collect()
}

/// The owner clicked Approve / Decline on a pending action.
pub async fn decide_approval(st: &AppState, user: &str, id: &str, approve: bool) -> Result<crate::api::ApprovalView, String> {
    let row: Option<(String, String, i64)> = sqlx::query_as("SELECT summary, payload_json, requested_at FROM approvals WHERE id = ? AND status = 'pending'").bind(id).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
    let (summary, payload, requested) = row.ok_or("This request was already decided or has expired.")?;
    let payload: Value = serde_json::from_str(&payload).unwrap_or_default();
    let now = jugg_core::now_unix();
    // An approval is for this exact request, now-ish: an old one is closed, not run.
    if now - requested > APPROVAL_TTL_SECS {
        let _ = sqlx::query("UPDATE approvals SET status = 'expired', decided_at = ? WHERE id = ? AND status = 'pending'").bind(now).bind(id).execute(&st.pool).await;
        return Err("This request is more than a day old, so it has expired. Ask again in chat if you still want it.".into());
    }
    if !approve {
        sqlx::query("UPDATE approvals SET status = 'rejected', decided_at = ?, decided_by = ? WHERE id = ?").bind(now).bind(user).bind(id).execute(&st.pool).await.map_err(|e| e.to_string())?;
        return Ok(crate::api::ApprovalView { id: id.into(), summary, status: "rejected".into(), result: Some("Declined. Nothing was changed.".into()) });
    }
    // Claim it first so a double click can't run the action twice.
    let claimed = sqlx::query("UPDATE approvals SET status = 'approved', decided_at = ?, decided_by = ? WHERE id = ? AND status = 'pending'").bind(now).bind(user).bind(id).execute(&st.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if claimed != 1 {
        return Err("This request was already decided.".into());
    }
    let conversation = payload["conversation"].as_str().unwrap_or("approvals").to_string();
    if conversation.contains('/') || conversation.contains("..") {
        return Err("bad approval payload".into());
    }
    let ctx = ToolContext { job_dir: st.cfg.data_dir.join("jobs").join(&conversation), brand: Arc::new(st.brand.read().await.clone()), approved: true };
    let tool = payload["tool"].as_str().unwrap_or_default();
    let result = st.registry.direct().call(tool, payload["args"].clone(), &ctx).await;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "approval.granted", &json!({ "id": id, "tool": tool, "ok": result.is_ok() })).await;
    let text = match result {
        Ok(out) => out.summary,
        Err(e) => format!("It didn't go through: {e}"),
    };
    Ok(crate::api::ApprovalView { id: id.into(), summary, status: "approved".into(), result: Some(text) })
}

// ------------------------------------------------------------------ previews

/// GET /_preview/{*rest} — drafts as visitors will see them (owner only).
pub async fn preview(State(st): State<AppState>, Path(rest): Path<String>, req: Request) -> Response {
    if crate::server::session_user(&st, req.headers()).await.is_none() {
        return Redirect::to("/login").into_response();
    }
    let env = st.site.clone();
    let brand = st.brand.read().await.clone();
    let rest = rest.trim_matches('/');
    // `/_preview/@<site>/…` previews another site; plain `/_preview/…` the main one.
    let (site, prefix, rest) = match rest.strip_prefix('@') {
        Some(r) => {
            let (id, tail) = r.split_once('/').unwrap_or((r, ""));
            if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return StatusCode::NOT_FOUND.into_response();
            }
            (id.to_string(), format!("/_preview/@{id}"), tail)
        }
        None => (MAIN.to_string(), "/_preview".to_string(), rest),
    };
    if rest == "site.css" {
        let (faces, _) = env.fonts(&brand).await;
        let faces: Vec<FontFace> = faces.into_iter().map(|f| FontFace { url: format!("{prefix}{}", f.url), ..f }).collect();
        return ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], jugg_web::site_css_with_fonts_pub(&brand, &faces)).into_response();
    }
    if let Some(font) = rest.strip_prefix("fonts/") {
        let (_, files) = env.fonts(&brand).await;
        return match files.into_iter().find(|(p, _)| p == &format!("fonts/{font}")) {
            Some((_, b)) => ([(header::CONTENT_TYPE, "font/ttf")], b).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    // The logo kit, so the draft shows the same header logo and favicon a publish will.
    if rest == "favicon.svg" || rest == "media/logo-preview.svg" {
        let (kit, _) = crate::studio::logo_kit(&env).await;
        let surface = brand.color("surface").unwrap_or("#faf8f4").to_string();
        let (b2, icon) = (brand.clone(), rest == "favicon.svg");
        let svg = tokio::task::spawn_blocking(move || if icon { kit.icon_on(&b2, &surface) } else { kit.lockup_on(&b2, &surface) }).await.unwrap_or_default();
        return ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "no-store")], svg).into_response();
    }
    if let Some(id) = rest.strip_prefix("media/asset-") {
        let row: Option<(String, String)> = sqlx::query_as("SELECT storage_path, mime FROM assets WHERE id = ?").bind(id).fetch_optional(&st.pool).await.ok().flatten();
        return match row.and_then(|(p, m)| std::fs::read(st.cfg.assets_dir().join(p)).ok().map(|b| (m, b))) {
            Some((m, b)) => ([(header::CONTENT_TYPE, m)], b).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    let slug = if rest.is_empty() { "/".to_string() } else { format!("/{rest}") };
    let pages = env.pages(&site).await;
    let nav: Vec<(String, String)> = pages.iter().filter_map(|(p, _, _)| p.nav.clone().map(|l| (l, p.slug.clone()))).collect();
    let Some((mut page, _, _)) = pages.into_iter().find(|(p, _, _)| p.slug == slug) else {
        return (StatusCode::NOT_FOUND, "No such page yet.").into_response();
    };
    for img in images_mut(&mut page) {
        if let Some(id) = img.src.strip_prefix("asset:") {
            img.src = format!("/media/asset-{id}");
        }
    }
    let ctx = SiteContext { nav, css_href: "/site.css".into(), prefix: prefix.clone(), noindex: true, ..Default::default() };
    let mut html = jugg_web::render_page_with(&page, &brand, &ctx);
    let (kit, adopted) = crate::studio::logo_kit(&env).await;
    if adopted {
        let surface = brand.color("surface").unwrap_or("#faf8f4").to_string();
        let b2 = brand.clone();
        let svg = tokio::task::spawn_blocking(move || kit.lockup_on(&b2, &surface)).await.unwrap_or_default();
        let ar = jugg_print::logo::aspect(&svg);
        let (class, h) = if ar < 2.2 { ("brand brand-stacked", 56.0) } else { ("brand", 36.0) };
        let name = brand.name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;");
        let plain = format!("<a class=\"brand\" href=\"{prefix}/\">{name}</a>");
        let img = format!("<a class=\"{class}\" href=\"{prefix}/\"><img src=\"{prefix}/media/logo-preview.svg\" alt=\"{name}\" width=\"{iw}\" height=\"{h}\"></a>", iw = (ar * h).round());
        html = html.replacen(&plain, &img, 1);
    }
    let mut res = ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response();
    res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(jugg_web::Csp::PUBLIC));
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

// ------------------------------------------------------------------ public forms

/// POST /forms/{name} on the public site.
pub async fn handle_form(st: &AppState, name: &str, ip: &str, req: Request) -> Response {
    let now = jugg_core::now_unix();
    let key = format!("form:{ip}");
    if st.limiter.lock().map(|mut l| l.blocked(&key, now)).unwrap_or(true) {
        return (StatusCode::TOO_MANY_REQUESTS, "Too many messages from this address. Please try again later.").into_response();
    }
    let forms: Vec<jugg_web::Form> = std::fs::read(st.cfg.site_dir().join("forms.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let Some(form) = forms.into_iter().find(|f| f.name == name) else { return StatusCode::NOT_FOUND.into_response() };
    let Ok(body) = axum::body::to_bytes(req.into_body(), 16 * 1024).await else { return StatusCode::PAYLOAD_TOO_LARGE.into_response() };
    let fields: HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    // Count every submission toward the IP's budget (5 per 15 minutes).
    if let Ok(mut l) = st.limiter.lock() {
        for _ in 0..2 {
            l.fail(&key, now);
        }
    }
    if fields.get("_hp").is_some_and(|v| !v.is_empty()) {
        st.steward.send(jugg_steward::Event::new("http", "form_honeypot", jugg_steward::Severity::Low, 0.4, ip, json!({ "form": name })));
        return Redirect::to("/thanks/").into_response();
    }
    let mut data = serde_json::Map::new();
    for f in &form.fields {
        let v = fields.get(&f.name).map(|v| v.trim().chars().take(5000).collect::<String>()).unwrap_or_default();
        if f.required && v.is_empty() {
            return (StatusCode::BAD_REQUEST, format!("Please fill in “{}”.", f.label)).into_response();
        }
        data.insert(f.name.clone(), Value::String(v));
    }
    let id = jugg_core::new_id();
    let Ok(enc) = jugg_crypto::seal(&st.ring, Value::Object(data).to_string().as_bytes(), format!("form_submissions:data:{id}").as_bytes()) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let _ = sqlx::query("INSERT INTO form_submissions (id, form, data_enc, created_at) VALUES (?,?,?,?)").bind(&id).bind(name).bind(enc).bind(now).execute(&st.pool).await;
    Redirect::to("/thanks/").into_response()
}

pub async fn submissions(st: &AppState) -> Vec<crate::api::SubmissionView> {
    let rows: Vec<(String, String, Vec<u8>, i64)> = sqlx::query_as("SELECT id, form, data_enc, created_at FROM form_submissions ORDER BY created_at DESC LIMIT 50").fetch_all(&st.pool).await.unwrap_or_default();
    rows.into_iter()
        .filter_map(|(id, form, enc, at)| {
            let plain = jugg_crypto::open(&st.ring, &enc, format!("form_submissions:data:{id}").as_bytes()).ok()?;
            let v: Value = serde_json::from_slice(&plain).ok()?;
            let fields = v.as_object()?.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect();
            Some(crate::api::SubmissionView { id, form, fields, created_at: at })
        })
        .collect()
}

/// First homepage, drafted from the setup wizard so the site is never empty.
pub fn starter_homepage(brand: &BrandStandards, what_you_do: &str, audience: &str) -> Page {
    use jugg_web::{Field, FieldKind, Form, Link, Tone};
    let about = if what_you_do.trim().is_empty() { format!("{} is getting ready. Here's what we do and how to reach us.", brand.name) } else { what_you_do.trim().to_string() };
    let mut description: String = about.chars().take(150).collect();
    if description.chars().count() < 50 {
        description = format!("{description} Get in touch with {} today.", brand.name);
    }
    Page {
        slug: "/".into(),
        title: {
            // ≤ 60 chars, cut at a word boundary (never mid-word).
            let full = format!("{} — {}", brand.name, brand.tagline.clone().unwrap_or_else(|| "welcome".into()));
            let mut t = String::new();
            for w in full.split_whitespace() {
                if t.chars().count() + w.chars().count() + 1 > 60 {
                    break;
                }
                if !t.is_empty() {
                    t.push(' ');
                }
                t.push_str(w);
            }
            t.trim_end_matches(['—', ',', ' ']).trim().to_string()
        },
        description: description.chars().take(160).collect(),
        lang: None,
        nav: None,
        blocks: vec![
            Block::Hero { eyebrow: Some(brand.name.clone()), heading: brand.tagline.clone().unwrap_or_else(|| format!("Welcome to {}", brand.name)), body: (!audience.trim().is_empty()).then(|| format!("For {}.", audience.trim())), cta: Some(Link { label: "Get in touch".into(), href: "#contact".into() }), secondary: None, image: None, tone: Tone::Dark },
            Block::Section { eyebrow: Some("About".into()), heading: format!("What {} does", brand.name), body: about, tone: Tone::Light },
            Block::Contact {
                heading: "Get in touch".into(),
                form: Form {
                    name: "contact".into(),
                    submit_label: "Send message".into(),
                    fields: vec![
                        Field { name: "name".into(), label: "Your name".into(), kind: FieldKind::Text, required: true },
                        Field { name: "email".into(), label: "Email".into(), kind: FieldKind::Email, required: true },
                        Field { name: "message".into(), label: "Message".into(), kind: FieldKind::Textarea, required: true },
                    ],
                },
                tone: Tone::Accent,
            },
        ],
    }
}

#[cfg(test)]
mod release_tests {
    #[test]
    fn releases_remember_their_assets() {
        let r = r#"{"pages":[],"export":{"policy":1,"media":[{"path":"media/a.jpg","asset":"A"},{"path":"media/b.png","asset":"A"},{"path":"media/logo.svg","asset":null},{"path":"media/c.jpg","asset":"C"}]}}"#;
        assert_eq!(super::released_assets(r), vec!["A".to_string(), "C".to_string()]);
        // Releases from before export records: nothing to check, rollback allowed.
        assert!(super::released_assets(r#"{"pages":[]}"#).is_empty());
        assert!(super::released_assets("not json").is_empty());
    }
}
