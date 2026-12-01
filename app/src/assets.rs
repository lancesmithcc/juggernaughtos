//! Asset library: everything tools produce lands here.
//!
//! After each turn (and each background job) the conversation's job directory
//! is swept: new files are copied into a content-addressed store
//! (`assets/<sha256>.<ext>`), typed from their sidecar metadata, run through the
//! brand gate, and recorded as `review` (passed) or `rejected` (with the report).
//! The owner approves to make an asset `final`.

use crate::api::AssetCard;
use crate::server::AppState;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use jugg_brand::gate::{check_file_with, GateContext, ImageRole, Strictness};
use jugg_core::AssetKind;
use jugg_db::sqlx;
use jugg_tools::{JobSink, ToolContext, ToolError};
use serde_json::{json, Value};
use std::path::{Path as FsPath, PathBuf};
use tower::ServiceExt;

pub fn mime_for(ext: &str) -> &'static str {
    match ext {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "eps" => "application/postscript",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn infer_kind(ext: &str) -> AssetKind {
    match ext {
        "svg" => AssetKind::LogoVector,
        "png" | "jpg" | "jpeg" | "webp" => AssetKind::Image,
        "pdf" => AssetKind::Pdf,
        "mp4" | "webm" => AssetKind::Video,
        "wav" | "mp3" => AssetKind::Audio,
        "html" => AssetKind::WebPage,
        _ => AssetKind::Image,
    }
}

fn strictness(kind: AssetKind) -> Strictness {
    match kind {
        AssetKind::Logo | AssetKind::LogoVector | AssetKind::IconSet | AssetKind::BusinessCard | AssetKind::EmailSignature | AssetKind::Poster => Strictness::Exact,
        _ => Strictness::Loose,
    }
}

/// What the gate should expect of an asset of this kind.
pub fn image_role(kind: AssetKind) -> ImageRole {
    match kind {
        AssetKind::Logo | AssetKind::LogoVector => ImageRole::Logo,
        AssetKind::IconSet => ImageRole::Icon,
        AssetKind::Texture => ImageRole::Texture,
        // A generated "image" may be a photo or an illustration: judged by its look.
        AssetKind::Image => ImageRole::Unknown,
        _ => ImageRole::Layout,
    }
}

/// Gate context for a new asset. `brand_type` = rendered here with the brand
/// fonts (cards, posts, the brand book), so substituted fonts are reported.
pub fn gate_context(brand: &jugg_brand::BrandStandards, kind: AssetKind, brand_type: bool) -> GateContext {
    GateContext { strictness: strictness(kind), role: image_role(kind), missing_fonts: if brand_type { jugg_print::missing_brand_fonts(brand) } else { vec![] } }
}

fn kind_str(k: AssetKind) -> String {
    serde_json::to_value(k).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "image".into())
}

/// Register new files from `job_dir`. Returns cards for the new assets.
pub async fn sweep(st: &AppState, conversation: &str, job_dir: &FsPath) -> Vec<AssetCard> {
    let Ok(rd) = std::fs::read_dir(job_dir) else { return vec![] };
    let files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // Previews named by a sidecar are attached to their asset, not listed separately.
    let mut previews = std::collections::HashSet::new();
    let mut metas = std::collections::HashMap::new();
    for f in files.iter().filter(|f| name(f).ends_with(".meta.json")) {
        if let Ok(v) = std::fs::read(f).map(|b| serde_json::from_slice::<Value>(&b).unwrap_or_default()) {
            if let Some(p) = v["preview"].as_str() {
                previews.insert(p.to_string());
            }
            for a in v["attachments"].as_array().into_iter().flatten().filter_map(|a| a.as_str()) {
                previews.insert(a.to_string());
            }
            metas.insert(name(f).trim_end_matches(".meta.json").to_string(), v);
        }
    }
    let brand = st.brand.read().await.clone();
    let store = st.cfg.assets_dir();
    let _ = std::fs::create_dir_all(&store);
    let mut out = Vec::new();
    for f in &files {
        let n = name(f);
        if n.starts_with('.') || n.ends_with(".meta.json") || n.ends_with(".recipe.json") || previews.contains(&n) {
            continue;
        }
        let Ok(bytes) = std::fs::read(f) else { continue };
        let sha = jugg_crypto::sha256_hex(&bytes);
        let known: Option<String> = sqlx::query_scalar("SELECT id FROM assets WHERE sha256 = ?").bind(&sha).fetch_optional(&st.pool).await.ok().flatten();
        if known.is_some() {
            continue;
        }
        let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("bin").to_ascii_lowercase();
        let meta = metas.get(&n).cloned().unwrap_or_default();
        let kind: AssetKind = serde_json::from_value(meta["kind"].clone()).unwrap_or_else(|_| infer_kind(&ext));
        let title = meta["title"].as_str().map(str::to_string).unwrap_or_else(|| n.clone());
        let stored = format!("{sha}.{ext}");
        if std::fs::write(store.join(&stored), &bytes).is_err() {
            continue;
        }
        let preview = match meta["preview"].as_str() {
            Some(p) => std::fs::read(job_dir.join(p)).ok().and_then(|b| {
                let pname = format!("{sha}.preview.png");
                std::fs::write(store.join(&pname), b).ok().map(|_| pname)
            }),
            None if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "svg") => Some(stored.clone()),
            None => None,
        };
        let typeset = matches!(kind, AssetKind::BusinessCard | AssetKind::SocialPost | AssetKind::Poster);
        let recipe = std::fs::read_to_string(job_dir.join(format!("{n}.recipe.json"))).ok().filter(|r| r.len() <= 32 * 1024 && serde_json::from_str::<Value>(r).is_ok());
        let report = check_file_with(&brand, &store.join(&stored), &gate_context(&brand, kind, typeset));
        let status = report.status("review");
        let id = jugg_core::new_id();
        let origin = sweep_origin(st, recipe.as_deref()).await;
        let res = sqlx::query(
            "INSERT INTO assets (id, kind, title, status, storage_path, mime, bytes, sha256, encrypted, brand_version, gate_report_json, preview_path, conversation_id, created_at, recipe_json, origin, origin_json, parent_id, rights)
             VALUES (?,?,?,?,?,?,?,?,0,(SELECT COALESCE(MAX(version), 1) FROM brands WHERE is_active = 1),?,?,?,?,?,?,?,?,?)",
        )
        .bind(&id)
        .bind(kind_str(kind))
        .bind(&title)
        .bind(status)
        .bind(&stored)
        .bind(mime_for(&ext))
        .bind(bytes.len() as i64)
        .bind(&sha)
        .bind(serde_json::to_string(&report).unwrap_or_default())
        .bind(&preview)
        .bind(conversation)
        .bind(jugg_core::now_unix())
        .bind(&recipe)
        .bind(&origin.0)
        .bind(origin.1.as_ref().map(|v| v.to_string()))
        .bind(&origin.2)
        .bind(origin.3)
        .execute(&st.pool)
        .await;
        if res.is_ok() {
            let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), "agent", "asset.created", &json!({ "id": id, "kind": kind_str(kind), "status": status })).await;
            // Copy Final Pass on a social post's words, bound to this exact file.
            if let Some(r) = recipe.as_deref().and_then(|r| serde_json::from_str::<Value>(r).ok()).filter(|r| r["tool"] == "social_post") {
                let voice = st.brand.read().await.voice.clone();
                let found = crate::copy_review::review_post(&r["args"], &voice, &crate::copy_review::product_terms(&st.site).await);
                let _ = crate::copy_review::store(&st.site, "asset", &id, &sha, found).await;
            }
            if let Some(card) = card(st, &id).await {
                out.push(card);
            }
        }
    }
    out
}

/// Where a tool's output came from: (origin, record, parent asset, rights).
/// Layouts are made here from the brand (and any image they use); clips and
/// voiceovers are AI-generated.
async fn sweep_origin(st: &AppState, recipe: Option<&str>) -> (String, Option<Value>, Option<String>, Option<&'static str>) {
    let r: Value = recipe.and_then(|r| serde_json::from_str(r).ok()).unwrap_or_default();
    let tool = r["tool"].as_str().unwrap_or_default();
    let media = crate::media::settings(&st.site).await;
    let generated = |provider: &str, model: String| Some(json!({ "method": "generated", "provider": provider, "model": Some(model).filter(|m| !m.is_empty()), "recorded_at": jugg_core::now_unix() }));
    match tool {
        "generate_video" => ("generated".into(), generated("OpenRouter", media.video_model), r["args"]["image"].as_str().map(str::to_string), Some("ai")),
        "voiceover" => ("generated".into(), generated("ElevenLabs", media.eleven_model), None, Some("ai")),
        "speak" => ("generated".into(), generated("Kokoro (on this machine)", String::new()), None, Some("ai")),
        _ => {
            let ingredient = r["args"]["photo"].as_str().and_then(|p| p.strip_prefix("asset:")).map(str::to_string);
            let origin = if ingredient.is_some() { "derived" } else { "rendered" };
            (origin.into(), Some(json!({ "method": origin, "tool": tool, "recorded_at": jugg_core::now_unix() })), ingredient, None)
        }
    }
}

type CardRow = (String, String, String, String, String, Option<String>, Option<String>, i64, Option<i64>, Option<String>, Option<String>);
macro_rules! card_query {
    ($tail:literal) => {
        concat!(
            "SELECT id, kind, title, status, mime, gate_report_json, preview_path, created_at, brand_version, tweak_of, \
             (SELECT o.title FROM assets o WHERE o.id = assets.tweak_of AND o.discarded_at IS NULL) FROM assets ",
            $tail
        )
    };
}

pub async fn card(st: &AppState, id: &str) -> Option<AssetCard> {
    let row: CardRow = sqlx::query_as(card_query!("WHERE id = ?")).bind(id).fetch_optional(&st.pool).await.ok()??;
    let brand = st.brand.read().await.clone();
    let mut c = to_card(&brand, row);
    attach_copy(st, &mut c).await;
    attach_formats(st, &mut c).await;
    attach_rating(st, &mut c).await;
    attach_style(st, &mut c).await;
    Some(c)
}

/// A logo's file set (SVG, PDF, EPS, PNG, WebP and the variants), shown as
/// formats of the one logo rather than as cards of their own.
async fn attach_formats(st: &AppState, c: &mut AssetCard) {
    if !matches!(c.kind.as_str(), "logo" | "logo_vector") {
        return;
    }
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, title FROM assets WHERE parent_id = ? AND discarded_at IS NULL ORDER BY rowid").bind(&c.id).fetch_all(&st.pool).await.unwrap_or_default();
    c.formats = rows.into_iter().map(|(id, t)| (t.rsplit(" · ").next().unwrap_or(&t).to_string(), id)).collect();
}

/// What a picture was made as, and which style references it is.
async fn attach_style(st: &AppState, c: &mut AssetCard) {
    c.style_role = sqlx::query_scalar("SELECT style_role FROM assets WHERE id = ?").bind(&c.id).fetch_optional(&st.pool).await.ok().flatten().flatten();
    c.reference_for = sqlx::query_scalar("SELECT role FROM style_refs WHERE asset_id = ?").bind(&c.id).fetch_all(&st.pool).await.unwrap_or_default();
    let check: Option<String> = sqlx::query_scalar("SELECT style_check_json FROM assets WHERE id = ?").bind(&c.id).fetch_optional(&st.pool).await.ok().flatten().flatten();
    c.style_check = check.and_then(|j| serde_json::from_str(&j).ok());
}

/// The owner's high/low rating of this asset, if any.
async fn attach_rating(st: &AppState, c: &mut AssetCard) {
    let row: Option<(i64, String)> = sqlx::query_as("SELECT score, note FROM ratings WHERE target = ? ORDER BY updated_at DESC LIMIT 1").bind(format!("asset:{}", c.id)).fetch_optional(&st.pool).await.ok().flatten();
    if let Some((score, note)) = row {
        c.score = score.signum() as i8;
        c.score_note = note;
    }
}

/// Provenance for the card, then a social post's copy suggestions.
async fn attach_copy(st: &AppState, c: &mut AssetCard) {
    type Origin = (Option<String>, Option<String>, Option<String>, Option<String>);
    let row: Option<Origin> = sqlx::query_as("SELECT origin, origin_json, rights, parent_id FROM assets WHERE id = ?").bind(&c.id).fetch_optional(&st.pool).await.ok().flatten();
    if let Some((origin, record, rights, parent)) = row {
        let rec: Value = record.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
        c.origin = crate::provenance::label(origin.as_deref(), rights.as_deref(), &rec);
        c.ai = crate::provenance::is_ai(origin.as_deref(), rights.as_deref(), &rec);
        c.needs_rights = !crate::export::rights(origin.as_deref(), rights.as_deref()).is_empty();
        // Made from an AI image (a post using it, a clip from it): AI too.
        if !c.ai {
            if let Some(p) = parent {
                let prow: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as("SELECT origin, origin_json, rights FROM assets WHERE id = ?").bind(&p).fetch_optional(&st.pool).await.ok().flatten();
                if let Some((po, pj, pr)) = prow {
                    let prec: Value = pj.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
                    c.ai = crate::provenance::is_ai(po.as_deref(), pr.as_deref(), &prec);
                }
            }
        }
    }
    if c.kind != "social_post" {
        return;
    }
    if let Some(r) = crate::copy_review::latest(&st.site, "asset", &c.id).await {
        let v = crate::api::copy_view(&r, None);
        if v.items.iter().any(|i| i.decision == "open" || i.decision == "note") {
            c.copy = Some(v);
        }
    }
}

/// Remake an asset from its recipe with changed arguments (an accepted copy
/// suggestion). The new version is a tweak of the original, which stays until
/// the owner settles it (replace or keep both).
pub async fn remake(st: &AppState, original: &str, recipe: Value) -> Result<Vec<AssetCard>, String> {
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT conversation_id, title FROM assets WHERE id = ?").bind(original).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
    let (conv, title) = row.ok_or("That post is gone.")?;
    let conv = conv.ok_or("This post can't be remade here; ask in chat instead.")?;
    let tool = recipe["tool"].as_str().unwrap_or_default().to_string();
    if tool != "social_post" {
        return Err("Only social posts are remade from copy suggestions.".into());
    }
    let mut args = recipe["args"].clone();
    // Just this post's size, not the whole set again.
    let low = title.to_lowercase();
    if let Some(size) = ["square", "portrait", "story", "link"].into_iter().find(|s| low.contains(s)) {
        args["sizes"] = json!([size]);
    }
    let ctx = ToolContext { job_dir: st.cfg.data_dir.join("jobs").join(&conv), brand: std::sync::Arc::new(st.brand.read().await.clone()), approved: false };
    std::fs::create_dir_all(&ctx.job_dir).map_err(|e| e.to_string())?;
    st.registry.call(&tool, args, &ctx).await.map_err(|e| e.to_string())?;
    let mut made = sweep(st, &conv, &ctx.job_dir).await;
    for a in &mut made {
        let _ = sqlx::query("UPDATE assets SET tweak_of = ? WHERE id = ? AND id != ?").bind(original).bind(&a.id).bind(original).execute(&st.pool).await;
        if let Some(c) = card(st, &a.id).await {
            *a = c;
        }
    }
    Ok(made)
}

/// A library card. Layouts made before the current logo was adopted say so.
pub fn to_card(brand: &jugg_brand::BrandStandards, (id, kind, title, status, mime, report, preview, created_at, brand_version, tweak_of, tweak_of_title): CardRow) -> AssetCard {
    let report: Value = report.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
    let mut findings: Vec<String> = report["findings"].as_array().map(|a| a.iter().filter_map(|f| f["message"].as_str().map(str::to_string)).collect()).unwrap_or_default();
    let mut summary = report["summary"].as_str().unwrap_or_default().to_string();
    if let Some(old) = jugg_brand::gate::outdated_logo(brand, &kind, brand_version.and_then(|v| u32::try_from(v).ok())) {
        findings.push(old.message);
        summary = "Made with an older logo; make it again so it shows the current one.".into();
    }
    AssetCard {
        url: format!("/files/asset/{id}"),
        preview_url: preview.map(|_| format!("/files/asset/{id}/preview")),
        summary,
        findings,
        id,
        kind,
        title,
        status,
        mime,
        created_at,
        // Only while the original is still around to replace.
        tweak_of: tweak_of.filter(|_| tweak_of_title.is_some()),
        tweak_of_title,
        copy: None,
        origin: String::new(),
        ai: false,
        needs_rights: false,
        formats: vec![],
        score: 0,
        score_note: String::new(),
        style_role: None,
        reference_for: vec![],
        style_check: None,
    }
}

/// Give an asset a new title (the owner's own words; shown in Assets and downloads).
pub async fn rename(st: &AppState, user: &str, id: &str, title: &str) -> Result<AssetCard, String> {
    let title: String = title.trim().chars().filter(|c| !c.is_control()).take(120).collect();
    if title.is_empty() {
        return Err("Give it a name.".into());
    }
    let n = sqlx::query("UPDATE assets SET title = ? WHERE id = ?").bind(&title).bind(id).execute(&st.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if n == 0 {
        return Err("Asset not found.".into());
    }
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "asset.renamed", &json!({ "id": id, "title": title })).await;
    card(st, id).await.ok_or_else(|| "Asset not found.".into())
}

/// After a tweak is approved: either it replaces the original (it takes the
/// original's title and the original is hidden from Assets, which can be undone),
/// or both are kept (the link is dropped, so the question isn't asked again).
pub async fn settle_tweak(st: &AppState, user: &str, id: &str, replace: bool) -> Result<AssetCard, String> {
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT tweak_of, status FROM assets WHERE id = ?").bind(id).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
    let (original, status) = row.ok_or("Asset not found.")?;
    let original = original.ok_or("This isn't a tweak of anything.")?;
    if status != "final" {
        return Err("Approve it first.".into());
    }
    if replace {
        let title: Option<String> = sqlx::query_scalar("SELECT title FROM assets WHERE id = ? AND discarded_at IS NULL").bind(&original).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
        let title = title.ok_or("The original is already gone, so both stay as they are.")?;
        discard(st, user, &original, false).await?;
        sqlx::query("UPDATE assets SET title = ? WHERE id = ?").bind(&title).bind(id).execute(&st.pool).await.map_err(|e| e.to_string())?;
    }
    sqlx::query("UPDATE assets SET tweak_of = NULL WHERE id = ?").bind(id).execute(&st.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, if replace { "asset.tweak_replaced" } else { "asset.tweak_kept" }, &json!({ "id": id, "original": original })).await;
    card(st, id).await.ok_or_else(|| "Asset not found.".into())
}

/// The standards page's detail: logo rules, colour pairs that pass (and fail)
/// WCAG, the type scale, spacing, voice, imagery rules and the exact prompt text
/// added to every image, plus approved work to show the brand in use.
pub async fn brand_manual(st: &AppState, b: &jugg_brand::BrandStandards, logo_files: &[AssetCard]) -> crate::api::BrandManual {
    use jugg_brand::{defaults, Aspect, ImageKind};
    let variant = |needle: &str| logo_files.iter().find(|f| f.title.ends_with(needle)).map(|f| f.preview_url.clone().unwrap_or_else(|| f.url.clone()));
    let mut logo_variants = Vec::new();
    for (label, needle, ground) in [("Primary", "Vector (SVG)", "light"), ("Reversed", "Reversed (dark backgrounds)", "dark"), ("One colour", "One colour", "light"), ("Icon", "Icon", "light")] {
        if let Some(url) = variant(needle) {
            logo_variants.push((label.to_string(), url, ground.to_string()));
        }
    }
    // Every text colour on every background colour, judged for body text (4.5:1),
    // large text and UI (3:1), and AAA (7:1).
    let pairs = |get: &dyn Fn(&str) -> Option<String>| {
        let fgs = ["ink", "ink-soft", "primary", "secondary", "accent", "primary-ink", "surface"];
        let bgs = ["surface", "surface-raised", "primary", "secondary", "accent", "ink"];
        let mut out = Vec::new();
        for bg in bgs {
            let Some(bh) = get(bg) else { continue };
            for fg in fgs {
                let Some(fh) = get(fg) else { continue };
                if fg == bg || fh.eq_ignore_ascii_case(&bh) {
                    continue;
                }
                let Some(r) = jugg_brand::contrast_ratio(&fh, &bh) else { continue };
                let level = if r >= 7.0 { "AAA" } else if r >= 4.5 { "AA" } else if r >= 3.0 { "AA large" } else { "Fail" };
                out.push(crate::api::ContrastPair { fg: fg.into(), fg_hex: fh, bg: bg.into(), bg_hex: bh.clone(), ratio: (r * 100.0).round() as f32 / 100.0, level: level.into() });
            }
        }
        out
    };
    let contrast = pairs(&|s: &str| b.color(s).map(str::to_string));
    let dark_contrast = if b.dark.is_empty() { vec![] } else { pairs(&|s: &str| b.dark_color(s).map(str::to_string)) };
    let t = &b.typography;
    let hw = t.heading.weights.iter().max().copied().unwrap_or(700);
    let bw = t.body.weights.iter().min().copied().unwrap_or(400);
    let step = |n: i32| (t.base_px * t.scale_ratio.powi(n) * 10.0).round() / 10.0;
    let type_scale = vec![
        ("Display".to_string(), step(5), hw, "heading".to_string()),
        ("Heading 1".into(), step(4), hw, "heading".into()),
        ("Heading 2".into(), step(3), hw, "heading".into()),
        ("Heading 3".into(), step(2), hw, "heading".into()),
        ("Lead".into(), step(1), bw, "body".into()),
        ("Body".into(), step(0), bw, "body".into()),
        ("Small".into(), step(-1), bw, "body".into()),
    ];
    let aspect = Aspect::parse("landscape");
    let prompts = vec![
        ("Photos".to_string(), b.image_brief(ImageKind::Photo, aspect)),
        ("Illustrations".into(), b.image_brief(ImageKind::Illustration, aspect)),
        ("Icons".into(), b.image_brief(ImageKind::Icon, Aspect::parse("square"))),
        ("Textures".into(), b.image_brief(ImageKind::Texture, aspect)),
    ];
    // Only work made since this business's brand began (not a previous brand's).
    let since: i64 = sqlx::query_scalar("SELECT COALESCE(MIN(version), 0) FROM brands WHERE json_extract(standards_json, '$.name') = ?")
        .bind(&b.name)
        .fetch_one(&st.pool)
        .await
        .unwrap_or(0);
    let cards = |kinds: &'static str, limit: i64| {
        format!("WHERE status = 'final' AND discarded_at IS NULL AND kind IN ({kinds}) AND preview_path IS NOT NULL AND COALESCE(brand_version, 0) >= {since} ORDER BY created_at DESC LIMIT {limit}")
    };
    let fetch = |sql: String| async move {
        let full = format!(
            "SELECT id, kind, title, status, mime, gate_report_json, preview_path, created_at, brand_version, tweak_of, \
             (SELECT o.title FROM assets o WHERE o.id = assets.tweak_of AND o.discarded_at IS NULL) FROM assets {sql}"
        );
        sqlx::query_as::<_, CardRow>(sqlx::AssertSqlSafe(full)).fetch_all(&st.pool).await.unwrap_or_default()
    };
    let examples: Vec<AssetCard> = fetch(cards("'image','texture','icon_set'", 8)).await.into_iter().map(|r| to_card(b, r)).collect();
    let applications: Vec<AssetCard> = fetch(cards("'business_card','social_post','email_signature','poster','pdf'", 6)).await.into_iter().map(|r| to_card(b, r)).collect();
    let hero_image = examples.iter().find(|c| c.kind == "image").and_then(|c| c.preview_url.clone());
    let icon_url = match &b.logo.mark_asset {
        Some(_) => Some("/brand-mark.svg".to_string()),
        None => variant("Icon"),
    };
    let or = |v: &[String], d: &[&str]| if v.is_empty() { d.iter().map(|s| s.to_string()).collect() } else { v.to_vec() };
    crate::api::BrandManual {
        tagline: b.tagline.clone().unwrap_or_default(),
        logo_variants,
        clearspace: b.logo.clearspace,
        min_px: b.logo.min_px,
        logo_donts: or(&b.logo.dont, &defaults::LOGO_DONTS),
        contrast,
        dark: b.dark.iter().map(|c| (c.slug.clone(), c.hex.clone(), c.usage.clone())).collect(),
        dark_contrast,
        type_scale,
        heading_weights: t.heading.weights.clone(),
        body_weights: t.body.weights.clone(),
        spacing_unit: b.spacing.unit_px,
        spacing: b.spacing.scale.clone(),
        radius: (b.radius.sm, b.radius.md, b.radius.lg),
        motion: format!("{} ms quick, {} ms standard, {} ms slow; easing {}", b.motion.fast_ms, b.motion.base_ms, b.motion.slow_ms, b.motion.easing),
        voice_traits: b.voice.traits_or_default(),
        voice_sample: b.voice.sample.clone(),
        reading_level: b.voice.reading_level_or_default(),
        banned: b.voice.banned_or_default(),
        audience: b.strategy.audience.clone(),
        positioning: b.strategy.positioning.clone(),
        promise: b.strategy.promise.clone(),
        values: b.strategy.values.clone(),
        imagery_lead: if b.imagery.lead.is_empty() { "photo".into() } else { b.imagery.lead.clone() },
        imagery_style: b.imagery.style_or_default(),
        imagery_avoid: b.imagery.avoid_or_default(),
        icon_style: b.imagery.icon_style_or_default(),
        texture_style: b.imagery.texture_style_or_default(),
        illustration: b.imagery.illustration.clone(),
        prompts,
        examples,
        applications,
        hero_image,
        icon_url,
    }
}

/// The asset being tweaked, as a picture the agent can look at (its preview, or
/// the file itself when it's an image or SVG), at most 1600 px.
pub async fn tweak_image(st: &AppState, id: &str) -> Option<jugg_ai::InputImage> {
    let (stored, preview, mime, title): (String, Option<String>, String, String) =
        sqlx::query_as("SELECT storage_path, preview_path, mime, title FROM assets WHERE id = ?").bind(id).fetch_optional(&st.pool).await.ok().flatten()?;
    let file = preview.unwrap_or(stored);
    if file.contains('/') || file.contains("..") {
        return None;
    }
    let bytes = std::fs::read(st.cfg.assets_dir().join(&file)).ok()?;
    let svg = file.ends_with(".svg") && mime.contains("svg");
    let png = tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
        let png = if svg { jugg_print::png_fit(std::str::from_utf8(&bytes).ok()?, 1600).ok()? } else { crate::images::clean_image(&bytes).ok()? };
        let img = image::load_from_memory(&png).ok()?;
        let img = if img.width().max(img.height()) > 1600 { img.thumbnail(1600, 1600) } else { img };
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
        Some(out)
    })
    .await
    .ok()
    .flatten()?;
    Some(jugg_ai::InputImage { name: format!("The asset being tweaked: {title}"), png, previous_turn: false })
}

/// What the agent is told when the owner is tweaking something: what it is, how it
/// was made, and how to make the change without touching the original.
pub async fn tweak_context(st: &AppState, target: &str) -> String {
    if target == "brand" {
        return "TWEAK MODE: brand standards. The owner wants to adjust the brand itself (colours, fonts, voice, imagery, \
                audience or positioning). Read the current standards above, make exactly the change they describe with \
                update_brand (send only what changes), then say in one or two sentences what changed and offer to remake \
                any assets that should pick it up. If what they ask is unclear, ask one short question first."
            .into();
    }
    let row: Option<(String, String, String, Option<String>)> =
        sqlx::query_as("SELECT kind, title, status, recipe_json FROM assets WHERE id = ?").bind(target).fetch_optional(&st.pool).await.ok().flatten();
    let Some((kind, title, status, recipe)) = row else { return String::new() };
    let how = match recipe.as_deref().and_then(|r| serde_json::from_str::<Value>(r).ok()) {
        Some(r) => format!(
            "It was made with the tool `{}` and these settings: {}. Make the change by calling `{}` again with those settings adjusted; \
             keep everything the owner didn't ask to change.",
            r["tool"].as_str().unwrap_or("?"),
            r["args"],
            r["tool"].as_str().unwrap_or("?")
        ),
        None => "There's no record of its settings (it was made before they were kept, or uploaded). Read what you need from the \
                 attached picture (headline, text, colours, layout), remake it with the closest tool, and keep everything the owner \
                 didn't ask to change. Only ask if something important can't be read from the picture."
            .into(),
    };
    format!(
        "TWEAK MODE: the owner wants changes to an existing asset: “{title}” (kind {kind}, status {status}, asset id {target}); \
         a picture of it is attached to their message. {how} \
         Never change or overwrite the original: the new version lands in Assets linked to it, and when the owner approves it they \
         choose whether it replaces the original or is kept as a separate copy. Tell them that in one short sentence when it's done."
    )
}

/// The library, newest first: optionally one kind, optionally matching words.
/// Every word must appear in the title or the kind ("blue card" finds a business
/// card titled "Blue front").
pub async fn list(st: &AppState, kind: Option<String>, query: Option<String>) -> Vec<AssetCard> {
    let kind = kind.filter(|k| !k.is_empty()).unwrap_or_default();
    let words: Vec<String> = query
        .unwrap_or_default()
        .split_whitespace()
        .take(8)
        .map(|w| {
            let w: String = w.chars().filter(|c| !c.is_control()).take(40).collect::<String>().to_lowercase();
            format!("%{}%", w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
        })
        .collect();
    // A logo's file set lives on the logo's own card (see `attach_formats`).
    let mut sql = String::from(
        "WHERE discarded_at IS NULL AND (? = '' OR kind = ? OR (? = 'logo_vector' AND kind = 'logo')) \
         AND (parent_id IS NULL OR parent_id NOT IN (SELECT p.id FROM assets p WHERE p.discarded_at IS NULL))",
    );
    for _ in &words {
        sql.push_str(" AND (lower(title) LIKE ? ESCAPE '\\' OR replace(kind, '_', ' ') LIKE ? ESCAPE '\\')");
    }
    sql.push_str(" ORDER BY created_at DESC LIMIT 200");
    let full = format!(
        "SELECT id, kind, title, status, mime, gate_report_json, preview_path, created_at, brand_version, tweak_of, \
         (SELECT o.title FROM assets o WHERE o.id = assets.tweak_of AND o.discarded_at IS NULL) FROM assets {sql}"
    );
    // Only the fixed per-word clause repeats; the words themselves are bound.
    let mut q = sqlx::query_as::<_, CardRow>(sqlx::AssertSqlSafe(full)).bind(&kind).bind(&kind).bind(&kind);
    for w in &words {
        q = q.bind(w).bind(w);
    }
    let rows: Vec<CardRow> = q.fetch_all(&st.pool).await.unwrap_or_default();
    let brand = st.brand.read().await.clone();
    let mut cards: Vec<AssetCard> = rows.into_iter().map(|r| to_card(&brand, r)).collect();
    for c in cards.iter_mut() {
        attach_copy(st, c).await;
        attach_formats(st, c).await;
        attach_rating(st, c).await;
        attach_style(st, c).await;
    }
    cards
}

/// Hide an asset from the library, or bring it back. The brand's current logo
/// can't be discarded while it's in use.
pub async fn discard(st: &AppState, user: &str, id: &str, undo: bool) -> Result<(), String> {
    if !undo {
        let b = st.brand.read().await;
        let used: Vec<String> = [&b.logo.primary_asset, &b.logo.mark_asset, &b.logo.mono_asset, &b.logo.reversed_asset].iter().filter_map(|a| a.as_ref().cloned()).collect();
        // The logo itself, or the logo its in-use files were made from.
        let children: Vec<String> = sqlx::query_scalar("SELECT id FROM assets WHERE parent_id = ?").bind(id).fetch_all(&st.pool).await.unwrap_or_default();
        let in_use = used.iter().any(|u| u == id || children.contains(u));
        if in_use {
            return Err("That's your current logo. Choose a different logo first, then discard this one.".into());
        }
    }
    let n = sqlx::query("UPDATE assets SET discarded_at = ? WHERE id = ?")
        .bind((!undo).then(jugg_core::now_unix))
        .bind(id)
        .execute(&st.pool)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    if n == 0 {
        return Err("Asset not found.".into());
    }
    // A logo's formats go (and come back) with it.
    let _ = sqlx::query("UPDATE assets SET discarded_at = ? WHERE parent_id = ? AND kind IN ('logo', 'logo_vector')")
        .bind((!undo).then(jugg_core::now_unix))
        .bind(id)
        .execute(&st.pool)
        .await;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, if undo { "asset.restored" } else { "asset.discarded" }, &json!({ "id": id })).await;
    Ok(())
}

/// The files made with a logo (the SVG, PDF, EPS, PNG and WebP set, or a concept's
/// variants): final logo assets made within a minute of it.
pub async fn logo_files(st: &AppState, brand: &str, logo: &AssetCard) -> Vec<AssetCard> {
    let prefix = format!("{brand} logo · %");
    let rows: Vec<CardRow> = sqlx::query_as(card_query!(
        "WHERE kind IN ('logo','logo_vector') AND status = 'final' AND discarded_at IS NULL AND title LIKE ? AND created_at BETWEEN ? AND ?
         ORDER BY rowid"
    ))
    .bind(prefix)
    .bind(logo.created_at - 60)
    .bind(logo.created_at + 60)
    .fetch_all(&st.pool)
    .await
    .unwrap_or_default();
    let brand = st.brand.read().await.clone();
    rows.into_iter().map(|r| to_card(&brand, r)).collect()
}

/// Approve (→ final) or reject an asset. Approving a gate-rejected asset is an
/// owner override: allowed, warned in the UI, and recorded.
pub async fn decide(st: &AppState, user: &str, id: &str, approve: bool, reason: Option<String>) -> Result<AssetCard, String> {
    let status: String = sqlx::query_scalar("SELECT status FROM assets WHERE id = ?").bind(id).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?.ok_or("Asset not found.")?;
    let new = if approve { "final" } else { "rejected" };
    if status == new {
        return Err("That was already decided.".into());
    }
    // Compare-and-set: a second click (or a second tab) deciding the same thing
    // changes nothing and triggers nothing twice.
    let changed = sqlx::query("UPDATE assets SET status = ?, decided_at = ? WHERE id = ? AND status = ?").bind(new).bind(jugg_core::now_unix()).bind(id).bind(&status).execute(&st.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if changed == 0 {
        return Err("That was already decided.".into());
    }
    if approve && status == "rejected" {
        sqlx::query("INSERT INTO standards_overrides (id, rule, target, reason, user_id, created_at) VALUES (?,?,?,?,?,?)")
            .bind(jugg_core::new_id())
            .bind("brand.gate")
            .bind(id)
            .bind(reason.unwrap_or_else(|| "owner approved despite brand gate".into()))
            .bind(user)
            .bind(jugg_core::now_unix())
            .execute(&st.pool)
            .await
            .map_err(|e| e.to_string())?;
    }
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, if approve { "asset.approved" } else { "asset.rejected" }, &json!({ "id": id, "was": status })).await;
    if approve {
        crate::folder::sync_asset(&st.site, id).await;
        // The first approved image of a kind sets that kind's style (and the main one).
        if !crate::style_refs::adopt_first(&st.site, id).await.is_empty() {
            crate::style_check::fill_notes(st);
        }
    }
    card(st, id).await.ok_or_else(|| "Asset not found.".into())
}

/// GET /files/asset/{id}[/preview] — owner only, served inert (sandboxed CSP).
///
/// These open drafts for the owner's review. The deliverable is
/// `/files/asset/{id}/download`: approved, unchanged and export-checked.
pub async fn serve(State(st): State<AppState>, Path(params): Path<Vec<String>>, req: Request) -> Response {
    let Some(user) = crate::server::session_user(&st, req.headers()).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let id = params.first().cloned().unwrap_or_default();
    match params.get(1).map(String::as_str) {
        Some("icons.zip") => return icon_set_zip(&st, &id, &user).await,
        Some("download") => return download(&st, &id, &user).await,
        _ => {}
    }
    let preview = params.get(1).map(|s| s == "preview").unwrap_or(false);
    let row: Option<(String, Option<String>, String, String)> =
        sqlx::query_as("SELECT storage_path, preview_path, mime, title FROM assets WHERE id = ?").bind(&id).fetch_optional(&st.pool).await.ok().flatten();
    let Some((stored, preview_path, mime, title)) = row else { return StatusCode::NOT_FOUND.into_response() };
    let (file, mime) = if preview {
        match preview_path {
            Some(p) => {
                let m = if p.ends_with(".png") { "image/png".to_string() } else { mime };
                (p, m)
            }
            None => return StatusCode::NOT_FOUND.into_response(),
        }
    } else {
        (stored, mime)
    };
    // Paths come from our own DB, but never trust them blindly.
    if file.contains('/') || file.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = st.cfg.assets_dir().join(&file);
    let mut res = match tower_http::services::ServeFile::new(&path).oneshot(req).await {
        Ok(r) => r.map(Body::new),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    // Inert: no scripts, nothing fetched elsewhere, framed only by the app's viewer.
    // PDFs drop `sandbox` because browsers won't open their PDF viewer in a sandboxed
    // document (the viewer frame would stay blank); `default-src 'none'` still holds.
    let csp = if mime == "application/pdf" {
        "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; frame-ancestors 'self'"
    } else {
        "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; media-src 'self'; frame-ancestors 'self'; sandbox"
    };
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(csp));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    let ext = file.rsplit('.').next().unwrap_or("bin");
    let safe: String = title.chars().map(|c| if c.is_ascii_alphanumeric() || c == ' ' || c == '-' { c } else { '-' }).collect();
    if let Ok(v) = HeaderValue::from_str(&format!("inline; filename=\"{}.{ext}\"", safe.trim())) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    res
}

type Outgoing = (String, String, String, String, String, Option<i64>);

/// An asset that is about to leave: its row, its bytes and the state findings.
async fn outgoing(st: &AppState, id: &str) -> Option<(Outgoing, Vec<u8>, Vec<crate::export::Finding>)> {
    let row: Option<(String, String, String, String, String, Option<i64>, Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT storage_path, kind, title, status, sha256, discarded_at, origin, rights, parent_id FROM assets WHERE id = ?").bind(id).fetch_optional(&st.pool).await.ok().flatten();
    let (a, b, c, d, e, f, origin, rights, parent) = row?;
    let row = (a, b, c, d, e, f);
    if row.0.contains('/') || row.0.contains("..") {
        return None;
    }
    let bytes = std::fs::read(st.cfg.assets_dir().join(&row.0)).ok()?;
    let mut findings = crate::export::asset_state(&row.3, row.5.is_some(), &row.4, &bytes);
    findings.extend(crate::export::rights(origin.as_deref(), rights.as_deref()));
    // Something made from an image the owner added carries that image's rights.
    if let Some(p) = parent {
        let pr: Option<(Option<String>, Option<String>)> = sqlx::query_as("SELECT origin, rights FROM assets WHERE id = ?").bind(&p).fetch_optional(&st.pool).await.ok().flatten();
        if let Some((po, prr)) = pr {
            findings.extend(crate::export::rights(po.as_deref(), prr.as_deref()).into_iter().map(|mut f| {
                f.message = format!("the image it was made from: {}", f.message);
                f
            }));
        }
    }
    Some((row, bytes, findings))
}

/// The page shown when an export is refused (a plain page, not a broken download).
fn refused(message: String) -> Response {
    let mut res = (StatusCode::CONFLICT, format!("{message}\n\nOpen Assets to approve it, or ask in chat to remake it.\n")).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    res
}

fn safe_name(title: &str) -> String {
    let s: String = title.chars().map(|c| if c.is_ascii_alphanumeric() || c == ' ' || c == '-' { c } else { '-' }).collect();
    s.trim().to_string()
}

/// GET /files/asset/{id}/download — the final deliverable: approved, the stored
/// file unchanged since, and the bytes export-checked. Recorded either way.
async fn download(st: &AppState, id: &str, user: &str) -> Response {
    let Some(((stored, _, title, _, sha, _), bytes, mut findings)) = outgoing(st, id).await else { return StatusCode::NOT_FOUND.into_response() };
    findings.extend(crate::export::check_bytes(&stored, &bytes));
    crate::export::record(&st.pool, Some(id), "download", &sha, &findings, Some(user)).await;
    if crate::export::blocked(&findings) {
        return refused(crate::export::explain(&format!("“{title}”"), &findings));
    }
    let ext = stored.rsplit('.').next().unwrap_or("bin").to_string();
    let mime = mime_for(&ext);
    let mut res = Response::new(Body::from(bytes));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{}.{ext}\"", safe_name(&title))) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    res
}

/// GET /files/asset/{id}/icons.zip — an icon set as SVG files, PNGs at every size
/// and the sprite, built from the stored sprite. Every file in it is checked as
/// it will be delivered, and the ZIP carries that record (QA.json).
async fn icon_set_zip(st: &AppState, id: &str, user: &str) -> Response {
    let Some(((stored, kind, title, _, _, _), sprite, mut findings)) = outgoing(st, id).await else { return StatusCode::NOT_FOUND.into_response() };
    if kind != "icon_set" || !stored.ends_with(".svg") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(sprite) = String::from_utf8(sprite) else { return StatusCode::NOT_FOUND.into_response() };
    let name = title.clone();
    let built = tokio::task::spawn_blocking(move || crate::icon_sets::download_files(&sprite, &name)).await;
    let Ok(Ok(mut files)) = built else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let mut qa = Vec::new();
    for (path, data) in &files {
        let f = crate::export::check_bytes(path, data);
        qa.push(json!({ "file": path, "sha256": jugg_crypto::sha256_hex(data), "findings": f }));
        findings.extend(f);
    }
    if files.len() < 2 {
        findings.push(crate::export::Finding { blocking: true, message: "the set has no icons in it".into() });
    }
    let manifest = json!({ "set": title, "asset": id, "policy": crate::export::POLICY, "checked_at": jugg_core::now_unix(), "files": qa });
    files.push(("QA.json".into(), serde_json::to_vec_pretty(&manifest).unwrap_or_default()));
    let bytes = crate::icon_sets::zip(&files);
    crate::export::record(&st.pool, Some(id), "icon_zip", &jugg_crypto::sha256_hex(&bytes), &findings, Some(user)).await;
    if crate::export::blocked(&findings) {
        return refused(crate::export::explain(&format!("The icon set “{title}”"), &findings));
    }
    let safe = safe_name(&title);
    let mut res = Response::new(Body::from(bytes));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{safe}.zip\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    res
}

// ------------------------------------------------------------------ background jobs

/// Long tools are queued in SQLite; works from the app and the MCP bridge alike.
pub struct DbJobSink {
    pub pool: jugg_db::sqlx::SqlitePool,
}

#[async_trait::async_trait]
impl JobSink for DbJobSink {
    async fn enqueue(&self, tool: &str, args: Value, ctx: &ToolContext) -> Result<String, ToolError> {
        let conversation = ctx.job_dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        jugg_db::jobs::enqueue(&self.pool, "tool", &json!({ "tool": tool, "args": args, "conversation": conversation }), 40).await.map_err(|e| ToolError::Failed(e.to_string()))
    }
}

/// Runs queued tool jobs one at a time (renders are heavy; the box is small).
pub async fn worker(st: AppState) {
    let direct = st.registry.direct();
    loop {
        let _ = jugg_db::jobs::reap_stale(&st.pool, 15 * 60).await;
        let job = match jugg_db::jobs::claim(&st.pool, "worker-1").await {
            Ok(Some(j)) => j,
            _ => {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                continue;
            }
        };
        let payload: Value = serde_json::from_str(&job.payload_json).unwrap_or_default();
        let conversation = payload["conversation"].as_str().unwrap_or("jobs").to_string();
        if conversation.contains('/') || conversation.contains("..") {
            let _ = jugg_db::jobs::finish(&st.pool, &job.id, Err("bad job payload".into())).await;
            continue;
        }
        let ctx = ToolContext { job_dir: st.cfg.data_dir.join("jobs").join(&conversation), brand: std::sync::Arc::new(st.brand.read().await.clone()), approved: false };
        let tool = payload["tool"].as_str().unwrap_or_default().to_string();
        tracing::info!(job = %job.id, %tool, "job started");
        let pool = st.pool.clone();
        let id = job.id.clone();
        let beat = tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                let _ = jugg_db::jobs::heartbeat(&pool, &id, 0.5).await;
            }
        });
        let result = direct.call(&tool, payload["args"].clone(), &ctx).await;
        beat.abort();
        let assets = sweep(&st, &conversation, &ctx.job_dir).await;
        match result {
            Ok(out) => {
                tracing::info!(job = %job.id, ok = true, "job finished");
                let done = json!({ "summary": out.summary, "assets": assets.iter().map(|a| &a.id).collect::<Vec<_>>() });
                let _ = jugg_db::jobs::finish(&st.pool, &job.id, Ok(done)).await;
            }
            Err(e) if retryable(&tool, &e) => {
                tracing::info!(job = %job.id, ok = false, error = %e, "job failed; will retry");
                let _ = jugg_db::jobs::finish(&st.pool, &job.id, Err(e.to_string())).await;
            }
            Err(e) => {
                tracing::info!(job = %job.id, ok = false, error = %e, "job failed");
                let _ = jugg_db::jobs::fail(&st.pool, &job.id, &e.to_string()).await;
            }
        }
    }
}

/// Worth another go later? Only passing trouble (a timeout, a flaky network) on
/// work that's free to repeat. Bad arguments or missing setup fail the same way
/// every time, and a paid clip would be billed again.
fn retryable(tool: &str, e: &ToolError) -> bool {
    const PAID: &[&str] = &["generate_video"];
    matches!(e, ToolError::Timeout(_) | ToolError::Failed(_)) && !PAID.contains(&tool)
}

pub async fn jobs(st: &AppState) -> Vec<crate::api::JobView> {
    let rows: Vec<(String, String, String, f64, Option<String>, i64)> =
        sqlx::query_as("SELECT id, payload_json, status, progress, error, created_at FROM jobs WHERE status IN ('queued','running') OR (status = 'failed' AND created_at > ?) ORDER BY created_at DESC LIMIT 20")
            .bind(jugg_core::now_unix() - 86_400)
            .fetch_all(&st.pool)
            .await
            .unwrap_or_default();
    rows.into_iter()
        .map(|(id, p, status, progress, error, created_at)| {
            let tool = serde_json::from_str::<Value>(&p).ok().and_then(|v| v["tool"].as_str().map(str::to_string)).unwrap_or_default();
            crate::api::JobView { id, tool, status, progress, error, created_at }
        })
        .collect()
}
