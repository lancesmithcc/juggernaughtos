//! Brand studio: logo concepts → adopt → variants + brand book; social posts.

use crate::api::AssetCard;
use crate::site::SiteEnv;
use async_trait::async_trait;
use jugg_brand::BrandStandards;
use jugg_core::{AssetKind, Risk};
use jugg_db::sqlx;
use jugg_print::logo::{Concept, Variant};
use jugg_print::LogoKit;
use jugg_tools::{job_path, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde_json::{json, Value};
use std::sync::Arc;

fn concept_key(c: Concept) -> String {
    serde_json::to_value(c).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

pub fn parse_concept(s: &str) -> Option<Concept> {
    serde_json::from_value(json!(s.trim().to_lowercase())).ok()
}

/// Store bytes as an asset directly (used for things the owner already chose).
///
/// The same bytes filed again (the same logo from a new adoption, say) are the
/// same asset, but never a shortcut past the gate: the file is checked against
/// today's brand and only stays or becomes `final` when it passes.
pub async fn store(env: &SiteEnv, bytes: &[u8], ext: &str, kind: AssetKind, title: &str, preview_png: Option<&[u8]>, status: &str) -> Result<String, String> {
    store_from(env, bytes, ext, kind, title, preview_png, status, None).await
}

/// [`store`], remembering the asset this one was made from.
#[allow(clippy::too_many_arguments)]
pub async fn store_from(env: &SiteEnv, bytes: &[u8], ext: &str, kind: AssetKind, title: &str, preview_png: Option<&[u8]>, status: &str, parent: Option<&str>) -> Result<String, String> {
    let sha = jugg_crypto::sha256_hex(bytes);
    let store = env.cfg.assets_dir();
    std::fs::create_dir_all(&store).map_err(|e| e.to_string())?;
    let stored = format!("{sha}.{ext}");
    std::fs::write(store.join(&stored), bytes).map_err(|e| e.to_string())?;
    let brand = env.brand.read().await.clone();
    // Typeset here with the brand fonts: cards, posts and the brand book.
    let typeset = matches!(kind, AssetKind::BusinessCard | AssetKind::SocialPost | AssetKind::Poster) || (kind == AssetKind::Pdf && title.ends_with("brand guidelines"));
    let mut ctx = crate::assets::gate_context(&brand, kind, typeset);
    if matches!(kind, AssetKind::Logo | AssetKind::LogoVector) {
        ctx.strictness = jugg_brand::gate::Strictness::Exact;
    }
    let report = jugg_brand::gate::check_file_with(&brand, &store.join(&stored), &ctx);
    // Even something the owner chose isn't filed as final over a serious finding.
    let status = report.status(status);
    let existing: Option<(String, String)> = sqlx::query_as("SELECT id, status FROM assets WHERE sha256 = ?").bind(&sha).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    if let Some((id, was)) = existing {
        // An approval stands (the owner already decided); otherwise today's check decides.
        let now = if was == "final" { "final" } else { status };
        let self_preview = matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "svg").then(|| format!("{sha}.{ext}"));
        sqlx::query("UPDATE assets SET status = ?, gate_report_json = ?, preview_path = COALESCE(preview_path, ?), parent_id = COALESCE(parent_id, ?), decided_at = CASE WHEN ? = 'final' THEN COALESCE(decided_at, ?) ELSE decided_at END WHERE id = ?")
            .bind(now)
            .bind(serde_json::to_string(&report).unwrap_or_default())
            .bind(self_preview)
            .bind(parent)
            .bind(now)
            .bind(jugg_core::now_unix())
            .bind(&id)
            .execute(&env.pool)
            .await
            .map_err(|e| e.to_string())?;
        if now != was {
            let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "system", "asset.refiled", &json!({ "id": id, "was": was, "now": now, "title": title })).await;
        }
        return Ok(id);
    }
    let preview = match preview_png {
        Some(p) => {
            let name = format!("{sha}.preview.png");
            std::fs::write(store.join(&name), p).map_err(|e| e.to_string())?;
            Some(name)
        }
        // Images are their own preview.
        None if matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "svg") => Some(stored.clone()),
        None => None,
    };
    let id = jugg_core::new_id();
    let kind_s = serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    sqlx::query(
        "INSERT INTO assets (id, kind, title, status, storage_path, mime, bytes, sha256, encrypted, brand_version, gate_report_json, preview_path, created_at, decided_at, parent_id, origin, origin_json)
         VALUES (?,?,?,?,?,?,?,?,0,(SELECT COALESCE(MAX(version), 1) FROM brands WHERE is_active = 1),?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(kind_s)
    .bind(title)
    .bind(status)
    .bind(&stored)
    .bind(crate::assets::mime_for(ext))
    .bind(bytes.len() as i64)
    .bind(&sha)
    .bind(serde_json::to_string(&report).unwrap_or_default())
    .bind(preview)
    .bind(jugg_core::now_unix())
    .bind((status == "final").then(jugg_core::now_unix))
    .bind(parent)
    .bind(if parent.is_some() { "derived" } else { "rendered" })
    .bind(json!({ "method": if parent.is_some() { "derived" } else { "rendered" }, "recorded_at": jugg_core::now_unix() }).to_string())
    .execute(&env.pool)
    .await
    .map_err(|e| e.to_string())?;
    crate::folder::sync_asset(env, &id).await;
    Ok(id)
}

pub fn concepts_preview(brand: &BrandStandards) -> Result<Vec<(String, String, String)>, String> {
    use base64::Engine;
    let all = jugg_print::logo::concepts(brand).map_err(|e| e.to_string())?;
    Ok(all.into_iter().map(|l| (concept_key(l.concept), l.concept.label().to_string(), format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(l.svg.as_bytes())))).collect())
}

/// Adopt a concept: final logo files, brand updated, brand book + launch post made.
pub async fn adopt(env: &SiteEnv, concept: Concept) -> Result<(String, Vec<String>), String> {
    let brand = env.brand.read().await.clone();
    let b2 = brand.clone();
    let logos = tokio::task::spawn_blocking(move || jugg_print::logo::variants(&b2, concept)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let mut ids = Vec::new();
    let mut by_variant = std::collections::HashMap::new();
    for l in &logos {
        let title = format!("{} logo · {}", brand.name, l.variant.label());
        let kind = if l.variant == Variant::Icon { AssetKind::Logo } else { AssetKind::LogoVector };
        let id = store(env, l.svg.as_bytes(), "svg", kind, &title, Some(&l.png), "final").await?;
        by_variant.insert(l.variant, id.clone());
        ids.push(id);
    }
    let mut updated = brand.clone();
    updated.logo.primary_asset = by_variant.get(&Variant::Primary).cloned();
    updated.logo.reversed_asset = by_variant.get(&Variant::Reversed).cloned();
    updated.logo.mono_asset = by_variant.get(&Variant::Mono).cloned();
    updated.logo.mark_asset = by_variant.get(&Variant::Icon).cloned();
    updated.logo.concept = Some(concept_key(concept));
    save_brand(env, &updated).await?;

    // Brand book and a first social post, so the kit is usable on day one.
    let get = |v: Variant| logos.iter().find(|l| l.variant == v).map(|l| l.svg.clone()).unwrap_or_default();
    let kit = LogoKit { primary: get(Variant::Primary), reversed: get(Variant::Reversed), mono: get(Variant::Mono), icon: get(Variant::Icon) };
    let (b3, k3) = (updated.clone(), kit.clone());
    let (book, cover) = tokio::task::spawn_blocking(move || jugg_print::brand_book(&b3, Some(concept.label()), &k3)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    ids.push(store(env, &book, "pdf", AssetKind::Pdf, &format!("{} brand guidelines", updated.name), Some(&cover), "final").await?);
    let b4 = updated.clone();
    let headline = updated.tagline.clone().unwrap_or_else(|| format!("Welcome to {}", updated.name));
    let post = tokio::task::spawn_blocking(move || jugg_print::social_post(&b4, &jugg_print::SocialInput { headline, body: None, cta: Some("Say hello".into()), tone: None, photo: None, logo: Some(kit) }, jugg_print::SocialSize::Square)).await.map_err(|e| e.to_string())?;
    // A tagline too long for a post isn't worth failing the adoption over.
    if let Ok(post) = post {
        ids.push(store(env, &post.1, "png", AssetKind::SocialPost, "Launch post · Square", None, "review").await?);
    }
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "brand.logo_adopted", &json!({ "concept": concept_key(concept), "assets": ids })).await;
    Ok((format!("Logo adopted ({}). Saved four logo files, the brand guidelines PDF and a launch post.", concept.label()), ids))
}

/// Every file a finished logo ships as.
struct LogoPack {
    svg: String,
    /// Reversed, one-colour and icon versions with their previews.
    kit: LogoKit,
    previews: [Vec<u8>; 3],
    pdf: Vec<u8>,
    eps: Vec<u8>,
    png_high: Vec<u8>,
    png_screen: Vec<u8>,
    webp_high: Vec<u8>,
    webp_screen: Vec<u8>,
}

/// Longest side of the high-resolution and screen raster files.
pub const LOGO_HIGH_PX: u32 = 4000;
pub const LOGO_SCREEN_PX: u32 = 1000;

fn webp(png: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(png).map_err(|e| e.to_string())?.into_rgba8();
    let mut out = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut out)
        .encode(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Raster (or SVG) logo → traced, cropped vector plus print and screen files. Blocking.
fn build_logo_pack(brand: &BrandStandards, bytes: &[u8], is_svg: bool, title: &str) -> Result<LogoPack, String> {
    let raw = if is_svg {
        String::from_utf8(bytes.to_vec()).map_err(|_| "That SVG isn't valid text.".to_string())?
    } else {
        let mut settings = vectorverter_core::Preset::Logo.settings();
        // ChatGPT draws logos on a plain background: drop it, letter counters included,
        // so every file is transparent.
        settings.background = vectorverter_core::Background::Knockout;
        let traced = vectorverter_core::trace_bytes(bytes, &settings).map_err(|e| format!("Vectorverter couldn't trace it: {e}"))?;
        jugg_print::trim_to_artwork(&traced.svg, 0.04).map_err(|e| e.to_string())?
    };
    // Exact palette colours, plus the reversed, one-colour and icon versions.
    let kit = LogoKit::from_lockup(brand, &raw).map_err(|e| e.to_string())?;
    let svg = kit.primary.clone();
    let ink = brand.color("ink").unwrap_or("#1b1a17");
    let previews = [
        jugg_print::logo::preview(&kit.reversed, Some(ink), LOGO_SCREEN_PX).map_err(|e| e.to_string())?,
        jugg_print::logo::preview(&kit.mono, None, LOGO_SCREEN_PX).map_err(|e| e.to_string())?,
        jugg_print::logo::preview(&kit.icon, None, 512).map_err(|e| e.to_string())?,
    ];
    let png_high = jugg_print::png_fit(&svg, LOGO_HIGH_PX).map_err(|e| e.to_string())?;
    let png_screen = jugg_print::png_fit(&svg, LOGO_SCREEN_PX).map_err(|e| e.to_string())?;
    Ok(LogoPack {
        kit,
        previews,
        pdf: jugg_print::logo_pdf(&svg, title).map_err(|e| e.to_string())?,
        eps: jugg_print::eps_from_svg(&svg, title).map_err(|e| e.to_string())?,
        webp_high: webp(&png_high)?,
        webp_screen: webp(&png_screen)?,
        png_high,
        png_screen,
        svg,
    })
}

/// The owner approved a logo image: vectorize it with Vectorverter 5000, make the
/// SVG, PDF, EPS, PNG and WebP (high-res and screen) files, and make it the brand's
/// logo (website header, favicon, sidebar). Returns a summary and the new asset ids.
pub async fn finish_logo(env: &SiteEnv, actor: &str, asset_id: &str) -> Result<(String, Vec<String>), String> {
    // One at a time: a double click or a second tab never makes the set twice.
    static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = RUNNING.lock().await;
    let row: Option<(String, String, String)> = sqlx::query_as("SELECT kind, storage_path, status FROM assets WHERE id = ?").bind(asset_id).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let (kind, stored, status) = row.ok_or("That logo is no longer in Assets.")?;
    if kind != "logo" && kind != "logo_vector" {
        return Err("Only logos get the logo file set.".into());
    }
    // Only a logo the owner approved becomes the brand's logo.
    if status != "final" {
        return Err("Approve this logo in Assets first; approving it makes the file set.".into());
    }
    let made: Vec<String> = sqlx::query_scalar("SELECT id FROM assets WHERE parent_id = ? AND discarded_at IS NULL ORDER BY created_at").bind(asset_id).fetch_all(&env.pool).await.map_err(|e| e.to_string())?;
    if made.len() >= 10 {
        // Sets made before one approval covered them all: approve their formats too.
        sqlx::query("UPDATE assets SET status = 'final' WHERE parent_id = ? AND discarded_at IS NULL").bind(asset_id).execute(&env.pool).await.map_err(|e| e.to_string())?;
        return Ok(("The file set for this logo is already made; it's in Assets.".into(), made));
    }
    if stored.contains('/') || stored.contains("..") {
        return Err("That file can't be read.".into());
    }
    let ext = stored.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "svg") {
        return Err("Only PNG, JPEG, WebP or SVG logos can be turned into the file set.".into());
    }
    let bytes = std::fs::read(env.cfg.assets_dir().join(&stored)).map_err(|e| format!("couldn't read the logo: {e}"))?;
    let brand = env.brand.read().await.clone();
    let name = brand.name.clone();
    let title = format!("{name} logo");
    let (t2, b2) = (title.clone(), brand.clone());
    let pack = tokio::task::spawn_blocking(move || build_logo_pack(&b2, &bytes, ext == "svg", &t2)).await.map_err(|e| e.to_string())??;

    let files: [(&[u8], &str, AssetKind, String, Option<&[u8]>); 7] = [
        (pack.svg.as_bytes(), "svg", AssetKind::LogoVector, format!("{title} · Vector (SVG)"), Some(&pack.png_screen)),
        (&pack.pdf, "pdf", AssetKind::LogoVector, format!("{title} · Print (PDF)"), Some(&pack.png_screen)),
        (&pack.eps, "eps", AssetKind::LogoVector, format!("{title} · Print (EPS)"), Some(&pack.png_screen)),
        (&pack.png_high, "png", AssetKind::Logo, format!("{title} · PNG high-res ({LOGO_HIGH_PX} px)"), Some(&pack.png_screen)),
        (&pack.png_screen, "png", AssetKind::Logo, format!("{title} · PNG screen ({LOGO_SCREEN_PX} px)"), None),
        (&pack.webp_high, "webp", AssetKind::Logo, format!("{title} · WebP high-res ({LOGO_HIGH_PX} px)"), Some(&pack.png_screen)),
        (&pack.webp_screen, "webp", AssetKind::Logo, format!("{title} · WebP screen ({LOGO_SCREEN_PX} px)"), None),
    ];
    let mut ids = Vec::new();
    for (bytes, ext, kind, title, preview) in files {
        ids.push(store_from(env, bytes, ext, kind, &title, preview, "final", Some(asset_id)).await?);
    }
    // The versions every other tool uses: reversed for dark grounds, one colour,
    // and the icon (the mark alone, or the monogram if it can't be separated).
    let variants = [
        (&pack.kit.reversed, Variant::Reversed, &pack.previews[0]),
        (&pack.kit.mono, Variant::Mono, &pack.previews[1]),
        (&pack.kit.icon, Variant::Icon, &pack.previews[2]),
    ];
    let mut slots = std::collections::HashMap::new();
    for (svg, variant, preview) in variants {
        let id = store_from(env, svg.as_bytes(), "svg", AssetKind::LogoVector, &format!("{title} · {}", variant.label()), Some(preview), "final", Some(asset_id)).await?;
        slots.insert(variant, id.clone());
        ids.push(id);
    }
    // One approval covers the whole set: every format is the same approved logo,
    // so none of them waits for its own review.
    sqlx::query("UPDATE assets SET status = 'final' WHERE parent_id = ? AND discarded_at IS NULL").bind(asset_id).execute(&env.pool).await.map_err(|e| e.to_string())?;
    for id in std::iter::once(asset_id.to_string()).chain(ids.iter().cloned()) {
        crate::folder::sync_asset(env, &id).await;
    }
    let mut updated = brand.clone();
    updated.logo.primary_asset = ids.first().cloned();
    updated.logo.reversed_asset = slots.get(&Variant::Reversed).cloned();
    updated.logo.mono_asset = slots.get(&Variant::Mono).cloned();
    updated.logo.mark_asset = slots.get(&Variant::Icon).cloned();
    updated.logo.concept = None;
    save_brand(env, &updated).await?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "brand.logo_finished", &json!({ "from": asset_id, "assets": ids })).await;
    Ok((
        format!("Your logo is vectorized and saved as SVG, PDF and EPS (print), plus PNG and WebP at {LOGO_HIGH_PX} px and {LOGO_SCREEN_PX} px, with a reversed version for dark backgrounds, a one-colour version and an icon. It's now your brand logo: business cards, social posts, the brand guidelines and the website header and favicon all use it (the website from the next publish)."),
        ids,
    ))
}

pub async fn save_brand(env: &SiteEnv, b: &BrandStandards) -> Result<(), String> {
    let version: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) + 1 FROM brands").fetch_one(&env.pool).await.map_err(|e| e.to_string())?;
    // Remember when the logo changed, so layouts made with the old one are flagged.
    let mut b = b.clone();
    {
        let old = env.brand.read().await;
        let (o, n) = (&old.logo, &b.logo);
        if (&o.primary_asset, &o.mark_asset, &o.concept) != (&n.primary_asset, &n.mark_asset, &n.concept) {
            b.logo.changed_at_version = u32::try_from(version).ok();
        }
    }
    let b = &b;
    let mut tx = env.pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE brands SET is_active = 0").execute(&mut *tx).await.map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO brands (id, version, standards_json, is_active, created_at) VALUES ('brand', ?, ?, 1, ?)")
        .bind(version)
        .bind(serde_json::to_string(b).map_err(|e| e.to_string())?)
        .bind(jugg_core::now_unix())
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    *env.brand.write().await = b.clone();
    crate::folder::sync_brand(env).await;
    Ok(())
}

pub async fn logo_file(env: &SiteEnv, asset: &Option<String>) -> Option<String> {
    let id = asset.as_ref()?;
    let bytes = checked_source(env, id).await.ok()?.0;
    String::from_utf8(bytes).ok()
}

/// An asset's bytes for making something public from it (a logo in the site
/// header, a photo in a post): approved, not discarded, unchanged since approval,
/// and, for an image the owner added, with a rights answer. Returns (bytes, mime).
/// The photo for a post or print piece: an approved one (`photo: "asset:<id>"`),
/// or a new one made on brand from its category's style references
/// (`photo_generate`, optionally `photo_category`) when nothing approved fits.
async fn photo_for(env: &SiteEnv, args: &Value, ctx: &ToolContext, shape: &str, title: &str) -> Result<Option<(Vec<u8>, String)>, ToolError> {
    let (id, made_here) = match (args["photo"].as_str().map(|p| p.trim().trim_start_matches("asset:")).filter(|p| !p.is_empty()), args["photo_generate"].as_str().map(str::trim).filter(|g| !g.is_empty())) {
        (Some(id), _) => (id.to_string(), false),
        (None, Some(what)) => {
            let need = crate::elements::Need { prompt: what.to_string(), category: args["photo_category"].as_str().map(str::to_string).filter(|c| !c.trim().is_empty()), kind: "photo".into(), shape: shape.into(), title: title.into() };
            (crate::elements::make(env, &crate::elements::conversation(ctx), &need, &[]).await.map_err(ToolError::Failed)?, true)
        }
        (None, None) => return Ok(None),
    };
    match crate::elements::bytes(env, &id, made_here).await {
        Ok((bytes, mime)) if mime.starts_with("image/") && !mime.contains("svg") => Ok(Some((bytes, mime))),
        Ok(_) => Err(ToolError::Args("photo must be a raster image asset".into())),
        Err(why) => Err(ToolError::Args(format!("that photo can't be used: {why}"))),
    }
}

pub async fn checked_source(env: &SiteEnv, id: &str) -> Result<(Vec<u8>, String), String> {
    let row: Option<(String, String, String, String, Option<i64>, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT storage_path, mime, status, sha256, discarded_at, origin, rights FROM assets WHERE id = ?").bind(id).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let (stored, mime, status, sha, discarded, origin, rights) = row.ok_or("that asset is gone")?;
    if stored.contains('/') || stored.contains("..") {
        return Err("that file can't be read".into());
    }
    let bytes = std::fs::read(env.cfg.assets_dir().join(&stored)).map_err(|e| e.to_string())?;
    let mut f = crate::export::asset_state(&status, discarded.is_some(), &sha, &bytes);
    f.extend(crate::export::rights(origin.as_deref(), rights.as_deref()));
    if crate::export::blocked(&f) {
        return Err(f.iter().filter(|x| x.blocking).map(|x| x.message.as_str()).collect::<Vec<_>>().join("; "));
    }
    Ok((bytes, mime))
}

/// The brand's one logo kit, used by every tool (brand book, social posts,
/// business cards, email signature, website header and favicon). Adopted logo
/// files first; any slot without its own file is derived from the adopted
/// primary; with no adopted logo, the generated concept kit. `true` when the
/// owner adopted a logo.
pub async fn logo_kit(env: &SiteEnv) -> (LogoKit, bool) {
    let brand = env.brand.read().await.clone();
    let l = &brand.logo;
    if let Some(primary) = logo_file(env, &l.primary_asset).await {
        let reversed = logo_file(env, &l.reversed_asset).await;
        let mono = logo_file(env, &l.mono_asset).await;
        // Older brands stored the full lockup as the mark: derive a real icon.
        let icon = if l.mark_asset.is_some() && l.mark_asset != l.primary_asset { logo_file(env, &l.mark_asset).await } else { None };
        let b2 = brand.clone();
        let kit = tokio::task::spawn_blocking(move || {
            let mut kit = LogoKit::from_lockup(&b2, &primary).ok()?;
            if let Some(r) = reversed {
                kit.reversed = r;
            }
            if let Some(m) = mono {
                kit.mono = m;
            }
            if let Some(i) = icon {
                kit.icon = i;
            }
            Some(kit)
        })
        .await
        .ok()
        .flatten();
        if let Some(kit) = kit {
            return (kit, true);
        }
    }
    let b2 = brand.clone();
    let kit = tokio::task::spawn_blocking(move || LogoKit::generated(&b2).unwrap_or_default()).await.unwrap_or_default();
    (kit, false)
}

/// The icon as a 112 px PNG for email signatures (email apps don't show SVG),
/// with its published file name.
pub fn email_icon(kit: &LogoKit) -> Option<(String, Vec<u8>)> {
    let png = jugg_print::png_fit(&kit.icon, 112).ok()?;
    Some((format!("media/logo-icon-{}.png", &jugg_crypto::sha256_hex(&png)[..10]), png))
}

pub async fn cards(st: &crate::server::AppState, ids: &[String]) -> Vec<AssetCard> {
    let mut out = Vec::new();
    for id in ids {
        if let Some(c) = crate::assets::card(st, id).await {
            out.push(c);
        }
    }
    out
}

// ------------------------------------------------------------------ agent tools

pub struct LogoConcepts(pub Arc<SiteEnv>);
pub struct AdoptLogo(pub Arc<SiteEnv>);
pub struct SocialPost(pub Arc<SiteEnv>);
pub struct BrandBook(pub Arc<SiteEnv>);

fn spec(name: &str, d: &str, schema: Value, risk: Risk) -> ToolSpec {
    ToolSpec { name: name.into(), description: d.into(), input_schema: schema, risk, long_running: false }
}

#[async_trait]
impl Tool for LogoConcepts {
    fn spec(&self) -> ToolSpec {
        spec("logo_concepts", "Draw five logo concepts (monogram, wordmark, badge, initials, symbol: a simple mark drawn from the business's trade) as clean vector files in the brand's colours and fonts. Show them to the owner and ask which one to adopt.", json!({"type":"object","properties":{}}), Risk::Create)
    }
    async fn run(&self, _args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let b = self.0.brand.read().await.clone();
        let all = tokio::task::spawn_blocking(move || jugg_print::logo::concepts(&b)).await.map_err(|e| ToolError::Failed(e.to_string()))?.map_err(|e| ToolError::Failed(e.to_string()))?;
        let mut files = Vec::new();
        for l in all {
            let base = format!("logo-concept-{}", concept_key(l.concept));
            std::fs::write(job_path(ctx, &format!("{base}.svg"))?, &l.svg).map_err(|e| ToolError::Failed(e.to_string()))?;
            std::fs::write(job_path(ctx, &format!("{base}.png"))?, &l.png).map_err(|e| ToolError::Failed(e.to_string()))?;
            jugg_tools::write_meta(&job_path(ctx, &format!("{base}.svg"))?, AssetKind::Logo, &format!("Logo concept · {}", l.concept.label()), Some(&format!("{base}.png")))?;
            files.push(format!("{base}.svg").into());
        }
        Ok(ToolOutput { summary: "Five logo concepts are ready: monogram, wordmark, badge, initials and symbol. Ask the owner which one they like; adopt it with adopt_logo.".into(), files, data: Value::Null })
    }
}

#[async_trait]
impl Tool for AdoptLogo {
    fn spec(&self) -> ToolSpec {
        spec("adopt_logo", "Make one of the concepts the official logo (after the owner chose it). Creates primary, reversed, one-colour and icon versions, updates the brand, and produces the brand guidelines PDF.",
            json!({"type":"object","required":["concept"],"properties":{"concept":{"type":"string","enum":["monogram","wordmark","badge","initials","symbol"]}}}), Risk::Modify)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let c = parse_concept(args["concept"].as_str().unwrap_or_default()).ok_or_else(|| ToolError::Args("concept must be monogram, wordmark, badge, initials or symbol".into()))?;
        let (summary, ids) = adopt(&self.0, c).await.map_err(ToolError::Failed)?;
        Ok(ToolOutput { summary: format!("{summary} They're in Assets. The website header and favicon will use the new logo next time it's published."), files: vec![], data: json!({ "assets": ids }) })
    }
}

pub struct LogoFiles(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for LogoFiles {
    fn spec(&self) -> ToolSpec {
        spec("finish_logo", "The owner chose a logo image (for example one made in ChatGPT): vectorize it with Vectorverter 5000 and make the complete logo file set (SVG, print PDF, EPS, PNG and WebP in high-res and screen sizes), then make it the brand's logo. Pass the asset id from the message that named it. Approving a logo in Assets does this by itself, so only call it when the owner asks in chat.",
            json!({"type":"object","required":["asset"],"properties":{"asset":{"type":"string","description":"asset id of the chosen logo image"}}}), Risk::Publish)
    }
    fn approval_summary(&self, _args: &Value) -> String {
        "Make this image the brand's logo (website, cards, posts) and create the full logo file set".into()
    }
    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let asset = args["asset"].as_str().map(str::trim).filter(|a| !a.is_empty()).ok_or_else(|| ToolError::Args("asset is required".into()))?;
        let status: Option<String> = sqlx::query_scalar("SELECT status FROM assets WHERE id = ?").bind(asset).fetch_optional(&self.0.pool).await.map_err(|e| ToolError::Failed(e.to_string()))?;
        match status.as_deref() {
            None => return Err(ToolError::Failed("That logo is no longer in Assets.".into())),
            // The brand check failed: only the owner can override that, in Assets.
            Some("rejected") => return Err(ToolError::Failed("This logo didn't pass the brand check. The owner can choose Use anyway on it in Assets (that's recorded), which makes the file set too.".into())),
            Some("final") => {}
            // The owner approved this call in chat: that is their decision.
            Some(was) if ctx.approved => {
                let _ = sqlx::query("UPDATE assets SET status = 'final', decided_at = ? WHERE id = ? AND status = ?").bind(jugg_core::now_unix()).bind(asset).bind(was).execute(&self.0.pool).await;
                let _ = jugg_db::audit::append(&self.0.pool, Some(&self.0.signer), "owner", "asset.approved", &json!({ "id": asset, "was": was, "via": "chat approval" })).await;
            }
            Some(_) => return Err(ToolError::Failed("The owner needs to approve this first.".into())),
        }
        let (summary, ids) = finish_logo(&self.0, "agent", asset).await.map_err(ToolError::Failed)?;
        Ok(ToolOutput { summary: format!("{summary} The files are in Assets."), files: vec![], data: json!({ "assets": ids }) })
    }
}

#[async_trait]
impl Tool for SocialPost {
    fn spec(&self) -> ToolSpec {
        spec("social_post", "Make an on-brand social post image at every platform size (square, portrait, story, link preview). Keep the headline short (under 60 characters). Photo: check list_assets and use an approved picture that truly fits (\"asset:<id>\"); if none fits, give photo_generate (what the photo shows) and a new one is made on brand from the category's style references, style-checked and used (a minute or two).",
            json!({"type":"object","required":["headline"],"properties":{
                "headline":{"type":"string"},"body":{"type":"string"},"cta":{"type":"string"},
                "tone":{"type":"string","enum":["dark","accent"]},"photo":{"type":"string","description":"asset:<id> of an approved picture"},
                "photo_generate":{"type":"string","description":"when nothing approved fits: what a new photo shows"},
                "photo_category":{"type":"string","description":"image category for the new photo (defaults to stock photos)"},
                "sizes":{"type":"array","items":{"type":"string","enum":["square","portrait","story","link"]}}}}), Risk::Create)
    }
    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let mut input: jugg_print::SocialInput = serde_json::from_value(args.clone()).map_err(|e| ToolError::Args(e.to_string()))?;
        if input.headline.trim().is_empty() || input.headline.chars().count() > 120 {
            return Err(ToolError::Args("headline is required (keep it short)".into()));
        }
        let b = self.0.brand.read().await.clone();
        input.logo = Some(logo_kit(&self.0).await.0);
        input.photo = photo_for(&self.0, &args, ctx, "square", "Post photo").await?;
        let wanted: Vec<String> = args["sizes"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_else(|| vec!["square".into(), "portrait".into(), "story".into(), "link".into()]);
        let slug: String = input.headline.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().split('-').filter(|s| !s.is_empty()).take(6).collect::<Vec<_>>().join("-");
        let mut files = Vec::new();
        for (size, label, w, h) in jugg_print::SOCIAL_SIZES {
            let key = serde_json::to_value(size).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            if !wanted.contains(&key) {
                continue;
            }
            let (b2, i2) = (b.clone(), input.clone());
            let (_, png) = tokio::task::spawn_blocking(move || jugg_print::social_post(&b2, &i2, size)).await.map_err(|e| ToolError::Failed(e.to_string()))?.map_err(print_err)?;
            let name = format!("social-{slug}-{key}.png");
            std::fs::write(job_path(ctx, &name)?, png).map_err(|e| ToolError::Failed(e.to_string()))?;
            jugg_tools::write_meta(&job_path(ctx, &name)?, AssetKind::SocialPost, &format!("{} · {label} {w}×{h}", input.headline), None)?;
            files.push(name.into());
        }
        let mut summary = format!("Made {} social image(s) for “{}”.", files.len(), input.headline);
        if let Some(note) = jugg_print::font_finding(&b) {
            summary.push(' ');
            summary.push_str(&note);
        }
        Ok(ToolOutput { summary, files, data: Value::Null })
    }
}

/// A card or signature for a saved person: `person` (their name) fills the details,
/// and `name` is no longer required when it's given.
fn with_person(mut spec: ToolSpec) -> ToolSpec {
    spec.input_schema["properties"]["person"] = json!({"type": "string", "description": "a saved person's name (Brand page → People): their role, email, phone, website and address fill in; fields you pass win"});
    spec.input_schema["required"] = json!([]);
    spec.description.push_str(" For a saved person, pass person with their name instead of retyping their details.");
    spec
}

/// Save (or update) one of the business's people for signatures and cards.
pub struct SavePerson(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for SavePerson {
    fn spec(&self) -> ToolSpec {
        spec("save_person", "Save one of the business's people (the owner or staff) with their role and contact details, so every email signature and business card uses them. Saving a name that exists updates that person. They show on the Brand page under People.",
            json!({"type":"object","required":["name"],"properties":{
                "name":{"type":"string"},"role":{"type":"string"},"email":{"type":"string"},"phone":{"type":"string"},
                "website":{"type":"string"},"address":{"type":"string"}}}), Risk::Modify)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let mut p: crate::api::PersonView = serde_json::from_value(args).map_err(|e| ToolError::Args(e.to_string()))?;
        p.id.clear();
        let saved = crate::people::save(&self.0.pool, Some(&self.0.signer), "agent", &p).await.map_err(ToolError::Args)?;
        Ok(ToolOutput { summary: format!("Saved {} to People. Their signature and card can be made now.", saved.name), files: vec![], data: json!({ "id": saved.id }) })
    }
}

/// One-page printed documents (flyer, poster, notice, menu, postcard) at the size
/// the owner names, with bleed for the printer.
pub struct PrintDocument(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for PrintDocument {
    fn spec(&self) -> ToolSpec {
        let sizes: Vec<&str> = jugg_print::PAPER.iter().map(|p| p.0).chain(["custom"]).collect();
        spec("print_document", "Make a printed one-page document in the brand: flyer, poster, window notice, menu, rack card, postcard, handout. It's a print-ready PDF (3 mm bleed, brand fonts and colours) with a preview. BEFORE calling this, ask the owner two things unless they already said: what it's for (where it will be put up or handed out, who reads it) and what size (A4, A5, US Letter, DL, postcard, an 18×24 poster, or exact width × height). Never guess the size. Keep the headline short; put contact details (address, phone, website, hours) in details. Photo: check list_assets and use an approved picture that truly fits (\"asset:<id>\"); if none fits, give photo_generate (what the photo shows) and a new one is made on brand from the category's style references, style-checked and used (a minute or two).",
            json!({"type":"object","required":["purpose","size","headline"],"properties":{
                "purpose":{"type":"string","description":"what it's for and where it's used, in the owner's words"},
                "size":{"type":"string","enum":sizes,"description":"named paper size, or custom with width and height"},
                "orientation":{"type":"string","enum":["portrait","landscape"]},
                "width":{"type":"number","description":"custom only"},"height":{"type":"number","description":"custom only"},
                "unit":{"type":"string","enum":["mm","in"],"description":"custom only; mm if left out"},
                "headline":{"type":"string"},"body":{"type":"string","description":"paragraphs separated by new lines"},"cta":{"type":"string"},
                "details":{"type":"array","items":{"type":"string"},"maxItems":6},
                "tone":{"type":"string","enum":["light","dark","accent"]},"photo":{"type":"string","description":"asset:<id> of an approved picture"},
                "photo_generate":{"type":"string","description":"when nothing approved fits: what a new photo shows"},
                "photo_category":{"type":"string","description":"image category for the new photo (defaults to stock photos)"}}}), Risk::Create)
    }
    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let text = |k: &str| args[k].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let purpose = text("purpose").ok_or_else(|| ToolError::Args("ask the owner what it's for, then pass purpose".into()))?;
        let headline = text("headline").filter(|h| h.chars().count() <= 140).ok_or_else(|| ToolError::Args("headline is required (keep it short)".into()))?;
        let landscape = args["orientation"].as_str() == Some("landscape");
        let size = text("size").ok_or_else(|| ToolError::Args("ask the owner what size, then pass size".into()))?;
        let (label, w, h) = if size == "custom" {
            let k = if args["unit"].as_str() == Some("in") { 25.4 } else { 1.0 };
            let (w, h) = (args["width"].as_f64().unwrap_or(0.0) as f32 * k, args["height"].as_f64().unwrap_or(0.0) as f32 * k);
            let (w, h) = if landscape && h > w { (h, w) } else { (w, h) };
            (format!("{w:.0} × {h:.0} mm"), w, h)
        } else {
            jugg_print::paper(&size, landscape).ok_or_else(|| ToolError::Args(format!("unknown size {size}")))?
        };
        let mut input = jugg_print::DocumentInput {
            purpose: purpose.clone(),
            headline: headline.clone(),
            body: text("body"),
            cta: text("cta"),
            details: args["details"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect(),
            tone: text("tone"),
            photo: None,
            logo: Some(logo_kit(&self.0).await.0),
        };
        input.photo = photo_for(&self.0, &args, ctx, "portrait", "Print photo").await?;
        let b = self.0.brand.read().await.clone();
        let doc = tokio::task::spawn_blocking(move || jugg_print::document(&b, &input, w, h)).await.map_err(|e| ToolError::Failed(e.to_string()))?.map_err(print_err)?;
        let slug: String = headline.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().split('-').filter(|s| !s.is_empty()).take(6).collect::<Vec<_>>().join("-");
        let (pdf, png) = (format!("print-{slug}.pdf"), format!("print-{slug}.png"));
        std::fs::write(job_path(ctx, &pdf)?, &doc.pdf).map_err(|e| ToolError::Failed(e.to_string()))?;
        std::fs::write(job_path(ctx, &png)?, &doc.preview_png).map_err(|e| ToolError::Failed(e.to_string()))?;
        jugg_tools::write_meta(&job_path(ctx, &pdf)?, AssetKind::Poster, &format!("{headline} · {label}"), Some(&png))?;
        Ok(ToolOutput {
            summary: format!("Made a print-ready {label} PDF for “{purpose}” (3 mm bleed on every side; the printer trims it). It's in Assets for review."),
            files: vec![pdf.into()],
            data: Value::Null,
        })
    }
}

/// Text that can't fit goes back to the agent as an argument problem (what to
/// shorten), not a crash.
fn print_err(e: jugg_print::PrintError) -> ToolError {
    match e {
        jugg_print::PrintError::Fit(m) => ToolError::Args(m),
        other => ToolError::Failed(other.to_string()),
    }
}

/// `business_card` with the brand's adopted logo kit (replaces the built-in,
/// which only knows the generated kit).
pub struct BusinessCardTool(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for BusinessCardTool {
    fn spec(&self) -> ToolSpec {
        with_person(jugg_tools::builtin::business_card_spec())
    }
    async fn run(&self, mut args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        crate::people::fill(&self.0.pool, &mut args).await.map_err(ToolError::Args)?;
        let kit = logo_kit(&self.0).await.0;
        jugg_tools::builtin::make_business_card(args, ctx, Some(kit)).await
    }
}

/// `email_signature` that uses the brand icon from the published website
/// when no logo URL is given.
pub struct EmailSignatureTool(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for EmailSignatureTool {
    fn spec(&self) -> ToolSpec {
        with_person(jugg_tools::builtin::EmailSignature.spec())
    }
    async fn run(&self, mut args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        crate::people::fill(&self.0.pool, &mut args).await.map_err(ToolError::Args)?;
        let mut note = None;
        if args["logo_url"].as_str().map(str::trim).unwrap_or_default().is_empty() {
            let domain = self.0.cfg.domain.as_ref().filter(|_| !self.0.cfg.dev).cloned();
            let (kit, _) = logo_kit(&self.0).await;
            match (domain, email_icon(&kit)) {
                (Some(d), Some((path, _))) => {
                    args["logo_url"] = json!(format!("https://{d}/{path}"));
                    note = Some("The logo in it is the brand icon from the website; it shows once the site has been published with the current logo.");
                }
                _ => note = Some("It has no logo yet: the logo image is served from the business's website, which isn't online yet."),
            }
        }
        let mut out = jugg_tools::builtin::EmailSignature.run(args, ctx).await?;
        if let Some(n) = note {
            out.summary.push(' ');
            out.summary.push_str(n);
        }
        Ok(out)
    }
}

#[async_trait]
impl Tool for BrandBook {
    fn spec(&self) -> ToolSpec {
        spec("brand_book", "Regenerate the brand guidelines PDF from the current brand (after colours, fonts or the logo change).", json!({"type":"object","properties":{}}), Risk::Create)
    }
    async fn run(&self, _args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let b = self.0.brand.read().await.clone();
        let (kit, adopted) = logo_kit(&self.0).await;
        // A logo style label only for generated concepts; an owner's own logo is just "Logo".
        let style = match (adopted, b.logo.concept.as_deref().and_then(parse_concept)) {
            (true, Some(c)) => Some(c.label()),
            (true, None) => None,
            (false, c) => Some(c.unwrap_or(Concept::Monogram).label()),
        };
        let b2 = b.clone();
        let (pdf, cover) = tokio::task::spawn_blocking(move || jugg_print::brand_book(&b2, style, &kit))
        .await
        .map_err(|e| ToolError::Failed(e.to_string()))?
        .map_err(|e| ToolError::Failed(e.to_string()))?;
        std::fs::write(job_path(ctx, "brand-guidelines.pdf")?, pdf).map_err(|e| ToolError::Failed(e.to_string()))?;
        std::fs::write(job_path(ctx, "brand-guidelines-cover.png")?, cover).map_err(|e| ToolError::Failed(e.to_string()))?;
        jugg_tools::write_meta(&job_path(ctx, "brand-guidelines.pdf")?, AssetKind::Pdf, &format!("{} brand guidelines", b.name), Some("brand-guidelines-cover.png"))?;
        let summary = format!("Brand guidelines PDF ready (6 pages: cover, logo, don'ts, colour, type, voice & imagery).{}", jugg_print::font_finding(&b).map(|n| format!(" {n}")).unwrap_or_default());
        Ok(ToolOutput { summary, files: vec!["brand-guidelines.pdf".into()], data: Value::Null })
    }
}

// ------------------------------------------------------------------ brand edits

pub struct UpdateBrand(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for UpdateBrand {
    fn spec(&self) -> ToolSpec {
        spec("update_brand", "Change the brand standards when the owner asks (\"make the green a bit darker\", \"use Fraunces for headings\", \"never say solutions\", \"our audience is really retirees\", \"add a dark mode\"). Send only what changes. Colours are #rrggbb by slug (ink, surface, primary, secondary, accent, ink-soft, line, primary-ink); fonts are Google Fonts family names. The change is checked (readable text, valid colours) and saved as a new brand version, so it can be undone with undo_brand_change. Everything made from now on uses it; existing assets stay as they were, so offer to remake the ones that matter. Tell the owner in a sentence what changed. Voice changes (traits, words to use or avoid, sample, examples) are different: they become a proposal the owner approves on the Brand page, and writing keeps the current voice until then.",
            json!({"type":"object","properties":{
                "name":{"type":"string"},
                "tagline":{"type":"string","description":"empty string removes it"},
                "colors":{"type":"object","additionalProperties":{"type":"string"},"description":"slug → #rrggbb"},
                "remove_colors":{"type":"array","items":{"type":"string"},"description":"optional colours only: secondary, accent, ink-soft, surface-raised, line, primary-ink"},
                "heading_font":{"type":"string"},
                "body_font":{"type":"string"},
                "heading_weight":{"type":"integer","minimum":100,"maximum":900},
                "corners":{"type":"string","enum":["rounded","sharp","default"]},
                "dark_mode":{"type":"string","enum":["make","remove"],"description":"make: add a dark mode version derived from the light colours (readable by construction); remove: light only"},
                "dark_colors":{"type":"object","additionalProperties":{"type":"string"},"description":"adjust dark mode colours by slug → #rrggbb (makes a dark version first if there isn't one)"},
                "voice":{"type":"object","description":"proposed to the owner for approval, not applied at once","properties":{"traits":{"type":"array","items":{"type":"string"}},"sample":{"type":"string"},"reading_level":{"type":"string"},"add_banned":{"type":"array","items":{"type":"string"}},"remove_banned":{"type":"array","items":{"type":"string"}},"prefer":{"type":"array","items":{"type":"string"},"description":"words they like to use (replaces the list)"},"examples":{"type":"array","items":{"type":"object","properties":{"channel":{"type":"string","enum":["website","social","email","other"]},"text":{"type":"string"}}},"description":"short examples of the voice per channel (replaces the list)"}}},
                "imagery":{"type":"object","properties":{"style":{"type":"array","items":{"type":"string"}},"avoid":{"type":"array","items":{"type":"string"}},"icon_style":{"type":"string"},"texture_style":{"type":"string"},"illustration":{"type":"string"},"lead":{"type":"string","enum":["photo","illustration"]}}},
                "strategy":{"type":"object","properties":{"audience":{"type":"string"},"need":{"type":"string"},"alternative":{"type":"string"},"edge":{"type":"string"},"positioning":{"type":"string"},"promise":{"type":"string"},"values":{"type":"array","items":{"type":"string"}}}}}}), Risk::Modify)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let mut args = args;
        // Voice changes wait for the owner: they become a proposal they approve in
        // Brand → Voice. Everything else applies now.
        let voice_patch = args.as_object_mut().and_then(|o| o.remove("voice")).filter(|v| v.as_object().is_some_and(|o| !o.is_empty()));
        let has_rest = args.as_object().is_some_and(|o| !o.is_empty());
        if voice_patch.is_none() && !has_rest {
            return Err(ToolError::Args("nothing to change: send only what changes".into()));
        }
        let mut parts = Vec::new();
        let mut data = json!({});
        if has_rest {
            let mut b = self.0.brand.read().await.clone();
            let (changes, warnings) = jugg_brand::edit::apply_edit(&mut b, &args).map_err(ToolError::Args)?;
            save_brand(&self.0, &b).await.map_err(ToolError::Failed)?;
            // New fonts are fetched now, so the next card or post uses them.
            let _ = self.0.fonts(&b).await;
            let version: i64 = sqlx::query_scalar("SELECT MAX(version) FROM brands").fetch_one(&self.0.pool).await.unwrap_or(0);
            let _ = jugg_db::audit::append(&self.0.pool, Some(&self.0.signer), "agent", "brand.edited", &json!({ "version": version, "changes": changes })).await;
            let warn = if warnings.is_empty() { String::new() } else { format!(" Worth knowing: {}.", warnings.join("; ")) };
            parts.push(format!("Brand updated (version {version}): {}.{warn} Existing assets keep the old look until remade; undo_brand_change goes back.", changes.join("; ")));
            data["version"] = json!(version);
            data["changes"] = json!(changes);
        }
        if let Some(vp) = voice_patch {
            let mut next = self.0.brand.read().await.clone();
            let (changes, warnings) = jugg_brand::edit::apply_edit(&mut next, &json!({ "voice": vp })).map_err(ToolError::Args)?;
            let draft = crate::voice::propose(&self.0, &next, changes.clone(), warnings.clone(), "chat", "agent").await.map_err(ToolError::Args)?;
            let warn = if warnings.is_empty() { String::new() } else { format!(" Worth knowing: {}.", warnings.join("; ")) };
            parts.push(format!("Voice change proposed, not applied yet: {}.{warn} The owner reviews and approves it on the Brand page under Voice; until then you keep writing in the current voice. Tell them that in a sentence.", changes.join("; ")));
            data["voice_proposal"] = json!(draft.id);
        }
        Ok(ToolOutput { summary: parts.join(" "), files: vec![], data })
    }
}

pub struct UndoBrandChange(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for UndoBrandChange {
    fn spec(&self) -> ToolSpec {
        spec("undo_brand_change", "Put the brand standards back the way they were before the last change (saved as a new version, so it can itself be undone). Use when the owner says undo, go back, or they preferred it before.", json!({"type":"object","properties":{}}), Risk::Modify)
    }
    async fn run(&self, _args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let rows: Vec<(i64, String)> = sqlx::query_as("SELECT version, standards_json FROM brands ORDER BY version DESC LIMIT 2").fetch_all(&self.0.pool).await.map_err(|e| ToolError::Failed(e.to_string()))?;
        let [(now, _), (prev, json)] = rows.as_slice() else { return Err(ToolError::Args("there's no earlier version of the brand to go back to".into())) };
        let b: BrandStandards = serde_json::from_str(json).map_err(|e| ToolError::Failed(e.to_string()))?;
        save_brand(&self.0, &b).await.map_err(ToolError::Failed)?;
        let _ = self.0.fonts(&b).await;
        let _ = jugg_db::audit::append(&self.0.pool, Some(&self.0.signer), "agent", "brand.reverted", &json!({ "from": now, "to": prev })).await;
        Ok(ToolOutput { summary: format!("Brand put back to how it was in version {prev} (saved as a new version)."), files: vec![], data: Value::Null })
    }
}

// ------------------------------------------------------------------ video and voice

pub struct GenerateVideo(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for GenerateVideo {
    fn spec(&self) -> ToolSpec {
        let mut s = spec("generate_video", "AI-generated footage: a few seconds of new motion made by an AI video model (OpenRouter) from an approved brand image. Only when the owner explicitly asks for AI-generated footage or an AI clip, and only when video generation is on in Settings; it costs the owner money per clip. For every other video request use make_video, which builds the video from the brand's own approved images at no cost. Runs in the background and lands in Assets.",
            json!({"type":"object","required":["prompt"],"properties":{
                "prompt":{"type":"string","description":"what happens in the clip: motion, camera, mood"},
                "image":{"type":"string","description":"asset id of an APPROVED image to start from"},
                "category":{"type":"string","description":"or one of the owner's image categories (name or id): starts from its style reference, else its newest approved image. With neither, the newest approved brand image"},
                "seconds":{"type":"integer","minimum":2,"maximum":15},
                "aspect":{"type":"string","enum":["16:9","9:16","1:1","4:5"]},
                "title":{"type":"string"}}}), Risk::Create);
        s.long_running = true;
        s
    }
    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let st = crate::media::settings(&self.0).await;
        if !st.video_enabled {
            return Err(ToolError::Failed("Video generation is off. The owner can turn it on in Settings → Video generation.".into()));
        }
        let prompt = args["prompt"].as_str().unwrap_or_default().trim().to_string();
        if prompt.is_empty() || prompt.len() > 1500 {
            return Err(ToolError::Args("describe the clip in a sentence or two".into()));
        }
        // The first frame: the image asked for, a category's reference (or its newest
        // approved image), or the newest approved brand image.
        let cat = match args["category"].as_str().filter(|c| !c.trim().is_empty()) {
            Some(c) => Some(crate::style_refs::category(&self.0, c).await.ok_or_else(|| ToolError::Args(format!("there's no image category “{c}”")))?),
            None => None,
        };
        let from_cat = match &cat {
            Some(c) => {
                let reference = crate::style_refs::list(&self.0).await.into_iter().find(|r| r.role == c.id).map(|r| r.asset_id);
                match reference {
                    Some(r) => Some(r),
                    None => sqlx::query_scalar("SELECT id FROM assets WHERE status = 'final' AND discarded_at IS NULL AND style_role = ? AND mime LIKE 'image/%' ORDER BY created_at DESC LIMIT 1")
                        .bind(&c.id)
                        .fetch_optional(&self.0.pool)
                        .await
                        .ok()
                        .flatten(),
                }
            }
            None => None,
        };
        let image = match args["image"].as_str().map(|i| i.trim().trim_start_matches("asset:")).filter(|i| !i.is_empty()) {
            Some(id) => Some(id.to_string()),
            None if cat.is_some() => from_cat,
            None => sqlx::query_scalar("SELECT id FROM assets WHERE status = 'final' AND discarded_at IS NULL AND kind IN ('image','texture') AND mime LIKE 'image/%' ORDER BY created_at DESC LIMIT 1")
                .fetch_optional(&self.0.pool)
                .await
                .ok()
                .flatten(),
        }
        .ok_or_else(|| ToolError::Args("there's no approved brand image to start from yet; make and approve one first (generate_image)".into()))?;
        let row: Option<(String, String, String)> = sqlx::query_as("SELECT storage_path, status, title FROM assets WHERE id = ? AND discarded_at IS NULL").bind(&image).fetch_optional(&self.0.pool).await.map_err(|e| ToolError::Failed(e.to_string()))?;
        let (stored, status, image_title) = row.ok_or_else(|| ToolError::Args(format!("no asset {image}")))?;
        if status != "final" {
            return Err(ToolError::Args("that image isn't approved yet; clips only start from approved brand images".into()));
        }
        let raw = std::fs::read(self.0.cfg.assets_dir().join(&stored)).map_err(|e| ToolError::Failed(e.to_string()))?;
        let png = crate::images::clean_image(&raw).map_err(ToolError::Args)?;
        let brand = self.0.brand.read().await.clone();
        let full = crate::media::video_brief(&brand, &prompt);
        let aspect = args["aspect"].as_str().filter(|a| ["16:9", "9:16", "1:1", "4:5"].contains(a)).unwrap_or("16:9");
        let seconds = args["seconds"].as_u64().map(|s| s.clamp(2, 15) as u32);
        let mp4 = crate::media::openrouter_video(&self.0, &full, &png, seconds, aspect).await.map_err(ToolError::Failed)?;
        let title: String = args["title"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_string).unwrap_or_else(|| format!("Clip · {}", prompt.chars().take(40).collect::<String>())).chars().take(80).collect();
        let name = format!("clip-{}.mp4", &jugg_crypto::sha256_hex(&mp4)[..10]);
        std::fs::write(job_path(ctx, &name)?, &mp4).map_err(|e| ToolError::Failed(e.to_string()))?;
        jugg_tools::write_meta(&job_path(ctx, &name)?, AssetKind::Video, &title, None)?;
        Ok(ToolOutput {
            summary: format!("Clip “{title}” made from “{image_title}” ({} model). It's in Assets for review.", st.video_model),
            files: vec![name.into()],
            data: json!({ "from_image": image }),
        })
    }
}

pub struct Voiceover(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for Voiceover {
    fn spec(&self) -> ToolSpec {
        spec("voiceover", "Read a script aloud as an audio file for videos, ads or the website, in the voice chosen in Settings → Voice: ElevenLabs (the owner's account) or Kokoro on this machine. Write the script in the brand's voice first. Lands in Assets.",
            json!({"type":"object","required":["text"],"properties":{
                "text":{"type":"string","description":"the script, up to about 5000 characters"},
                "voice":{"type":"string","description":"ElevenLabs voice id, or a Kokoro voice like af_heart; the Settings choice if left out"},
                "title":{"type":"string"}}}), Risk::Create)
    }
    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let text = args["text"].as_str().unwrap_or_default().trim().to_string();
        if text.is_empty() || text.chars().count() > 5000 {
            return Err(ToolError::Args("the script should be 1 to 5000 characters".into()));
        }
        let st = crate::media::settings(&self.0).await;
        let title: String = args["title"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_string).unwrap_or_else(|| format!("Voiceover · {}", text.chars().take(40).collect::<String>())).chars().take(80).collect();
        if st.voice_engine != "elevenlabs" {
            // Kokoro, on this machine.
            let haru = Some(crate::haru::dir(&self.0.cfg));
            let voice = args["voice"].as_str();
            let wav = crate::local_voice::speak(haru, &text, voice).await.map_err(ToolError::Failed)?;
            let name = format!("voiceover-{}.wav", &jugg_crypto::sha256_hex(&wav)[..10]);
            std::fs::write(job_path(ctx, &name)?, &wav).map_err(|e| ToolError::Failed(e.to_string()))?;
            jugg_tools::write_meta(&job_path(ctx, &name)?, AssetKind::Audio, &title, None)?;
            return Ok(ToolOutput { summary: format!("Voiceover “{title}” made with Kokoro on this Mac. It's in Assets."), files: vec![name.into()], data: Value::Null });
        }
        let mp3 = crate::media::elevenlabs_speech(&self.0, &text, args["voice"].as_str()).await.map_err(ToolError::Failed)?;
        let name = format!("voiceover-{}.mp3", &jugg_crypto::sha256_hex(&mp3)[..10]);
        std::fs::write(job_path(ctx, &name)?, &mp3).map_err(|e| ToolError::Failed(e.to_string()))?;
        jugg_tools::write_meta(&job_path(ctx, &name)?, AssetKind::Audio, &title, None)?;
        Ok(ToolOutput { summary: format!("Voiceover “{title}” made with ElevenLabs. It's in Assets."), files: vec![name.into()], data: Value::Null })
    }
}

// ------------------------------------------------------------------ icon sets

/// Logo tweaks always go through the swipe deck: five GPT Image takes on the current
/// logo, steered by the owner's words. The tool hands back the link that starts them.
pub struct TweakLogo(pub Arc<SiteEnv>);

/// `text` percent-encoded for a URL query value.
fn query_value(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[async_trait]
impl Tool for TweakLogo {
    fn spec(&self) -> ToolSpec {
        spec("tweak_logo", "The owner wants to change or tweak their logo (\"make the logo bolder\", \"try it without the jar\", \"different lettering\", \"I don't love the logo\"). Always use this instead of drawing a logo yourself: it opens five new GPT Image takes on the current logo, steered by their words, in a swipe deck where they like or pass each one and make one theirs. Pass their request in their own words. Then reply in one sentence with the link from the result, as a markdown link.",
            json!({"type":"object","required":["request"],"properties":{"request":{"type":"string","description":"what to change, in the owner's words"}}}), Risk::Create)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let request: String = args["request"].as_str().unwrap_or_default().trim().chars().filter(|c| !c.is_control()).take(300).collect();
        let url = format!("/discover?tweak={}", query_value(&request));
        Ok(ToolOutput {
            summary: format!("Ready: [Open five new takes on the logo]({url}). They draw in about a minute; the owner swipes through and keeps one (or keeps the current logo)."),
            files: vec![],
            data: json!({ "url": url }),
        })
    }
}

/// Everything in Assets, so the agent can use the brand's own files (photos on the
/// website, the logo in a post): ids, titles, kinds and whether they're approved.
pub struct ListAssets(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for ListAssets {
    fn spec(&self) -> ToolSpec {
        spec("list_assets", "List the owner's files in Assets (photos, illustrations, characters, graphics, logos, icon sets, videos, audio, documents), newest first, with each one's id, title, kind, what it was made as, status, and whether it is a style reference. Use it whenever the owner refers to existing images or files, and to find assets to pass to other tools: \"asset:<id>\" on website pages, social posts and print; asset ids in generate_image references and generate_video image. Only approved ones can be published; ask the owner to approve a draft in Assets first.",
            json!({"type":"object","properties":{
                "kind":{"type":"string","description":"optional: image, logo, icon_set, video, audio, social_post, poster, pdf, or one of the owner's image category ids"},
                "search":{"type":"string","description":"optional words in the title"}}}), Risk::Read)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let kind = args["kind"].as_str().unwrap_or_default().to_string();
        let search = format!("%{}%", args["search"].as_str().unwrap_or_default().to_lowercase().replace(['%', '_'], ""));
        let rows: Vec<(String, String, String, String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT id, title, kind, status, style_role, style_check_json FROM assets WHERE discarded_at IS NULL AND parent_id IS NULL AND (? = '' OR kind = ? OR style_role = ?) AND lower(title) LIKE ? ORDER BY created_at DESC LIMIT 60",
        )
        .bind(&kind)
        .bind(&kind)
        .bind(&kind)
        .bind(&search)
        .fetch_all(&self.0.pool)
        .await
        .map_err(|e| ToolError::Failed(e.to_string()))?;
        if rows.is_empty() {
            return Ok(ToolOutput { summary: "No matching files in Assets.".into(), files: vec![], data: json!([]) });
        }
        let refs = crate::style_refs::list(&self.0).await;
        let cats = crate::style_refs::categories(&self.0).await;
        let name_of = |role: &str| if role == "main" { "main style".to_string() } else { cats.iter().find(|c| c.id == role).map(|c| c.name.clone()).unwrap_or_else(|| role.to_string()) };
        let ref_of = |id: &str| refs.iter().filter(|r| r.asset_id == id).map(|r| name_of(&r.role)).collect::<Vec<_>>();
        let lines: Vec<String> = rows
            .iter()
            .map(|(id, t, k, s, role, check)| {
                let made_as = role.as_deref().map(|r| format!(" (category: {})", name_of(r))).unwrap_or_default();
                let marks = ref_of(id);
                let mark = if marks.is_empty() { String::new() } else { format!(" · style reference: {}", marks.join(", ")) };
                let check: Option<crate::style_check::Check> = check.as_deref().and_then(|j| serde_json::from_str(j).ok());
                let checked = match check {
                    Some(c) if c.status == "pass" || c.status == "fail" => {
                        let problems = if c.problems.is_empty() { String::new() } else { format!(": {}", c.problems.join("; ")) };
                        format!(" · style check {} ({}/10){problems}", c.status, c.score)
                    }
                    Some(c) if c.status == "checking" => " · style check running".to_string(),
                    _ => String::new(),
                };
                format!("asset:{id} · {t} · {k}{made_as} · {}{mark}{checked}", if s == "final" { "approved" } else { s })
            })
            .collect();
        let data: Vec<Value> = rows.iter().map(|(id, t, k, s, role, check)| json!({"id": id, "title": t, "kind": k, "made_as": role, "status": s, "style_reference_for": ref_of(id), "style_check": check.as_deref().and_then(|j| serde_json::from_str::<Value>(j).ok())})).collect();
        Ok(ToolOutput { summary: lines.join("\n"), files: vec![], data: json!(data) })
    }
}

/// A whole set of brand images: hands the owner the planner (brief → list they
/// approve → made one at a time).
pub struct PlanImageSet(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for PlanImageSet {
    fn spec(&self) -> ToolSpec {
        spec("plan_image_set", "The owner wants several brand images at once (\"photos for the new website\", \"a set of images for our social posts this month\"). Open the image set planner: they say where the images go and what they show, check and edit the list, approve it, and the images are made one at a time (paced, resumable), each matched to the brand's style references. A kind of image with no style reference yet starts with a single image; the set waits until the owner approves it (it becomes the reference), then carries on by itself. Reply with the link from the result as a markdown link. For one single image use generate_image instead.",
            json!({"type":"object","properties":{}}), Risk::Read)
    }
    async fn run(&self, _args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput { summary: "Ready: [Plan the image set](/image-sets). The owner fills in where they're used and what they show, checks the list and approves it.".into(), files: vec![], data: json!({ "url": "/image-sets" }) })
    }
}

pub struct MakeIconSet(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for MakeIconSet {
    fn spec(&self) -> ToolSpec {
        spec("make_icon_set", "Make a custom icon set for the brand: up to 12 matching icons drawn by GPT Image as one sprite sheet in the brand's icon style and colours, then cut, cleaned, recoloured exactly to the brand and traced to vector. It lands in Assets as one icon set (preview of every icon light and dark; downloads as SVG, PNG at 24/48/96/512 px and a sprite). Drawn automatically when Codex is signed in, otherwise the owner gets an Open in ChatGPT button and drops the sheet back here. Use for service icons, contact icons, feature icons, anything the website, social posts or print need as a family. Each icon is a concrete object (\"a spanner\", not \"quality\"). Name icons in a word or two. More than 12: call again for the rest, after the first set is in. Then tell the owner in one short sentence the set is on its way.",
            json!({"type":"object","required":["icons"],"properties":{
                "icons":{"type":"array","minItems":2,"maxItems":12,"items":{"type":"object","required":["name","depicts"],"properties":{
                    "name":{"type":"string","description":"short name, e.g. 'phone'"},
                    "depicts":{"type":"string","description":"the concrete thing drawn, e.g. 'a phone handset'"}}}},
                "title":{"type":"string","description":"name for the set, e.g. 'Service icons'"}}}), Risk::Create)
    }
    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let text: Vec<String> = args["icons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                let name = i["name"].as_str()?.replace([':', ';', '\n'], " ");
                let depicts = i["depicts"].as_str().unwrap_or(&name).replace([';', '\n'], " ");
                Some(format!("{name}: {depicts}"))
            })
            .collect();
        let icons = crate::icon_sets::parse_icons(&text.join(";"));
        if icons.len() < 2 {
            return Err(ToolError::Args("give at least two icons, each with a name and what it depicts".into()));
        }
        if icons.len() > crate::icon_sets::MAX_PER_SHEET {
            return Err(ToolError::Args(format!("at most {} icons per set; make the rest as a second set", crate::icon_sets::MAX_PER_SHEET)));
        }
        let title: String = args["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or("Icon set").trim().chars().take(60).collect();
        let conversation = ctx.job_dir.file_name().map(|n| n.to_string_lossy().to_string()).ok_or_else(|| ToolError::Failed("no conversation".into()))?;
        let brand = self.0.brand.read().await.clone();
        let plan = crate::icon_sets::plan(&brand, icons);
        let prompt = crate::icon_sets::sheet_prompt(&brand, &plan);
        let id = crate::images::create_handoff(&self.0, &conversation, &prompt, "icon_sheet", &plan.shape, &title).await.map_err(ToolError::Failed)?;
        sqlx::query("UPDATE image_handoffs SET plan_json = ? WHERE id = ?")
            .bind(serde_json::to_string(&plan).unwrap_or_default())
            .bind(&id)
            .execute(&self.0.pool)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))?;
        let n = plan.icons.len();
        Ok(ToolOutput {
            summary: if crate::images::codex_ready(&self.0.cfg).await {
                format!("Icon set “{title}” ({n} icons) is being drawn automatically in the owner's ChatGPT (a minute or two). It's cut, recoloured and traced by itself and lands in Assets; the owner has nothing to do.")
            } else {
                format!("Icon set “{title}” ({n} icons) is ready for the owner to make: they get an Open in ChatGPT button with the prompt filled in, then drop the sheet back here. It's then cut into separate icons and lands in Assets.")
            },
            files: vec![],
            data: json!({ "handoff": id, "icons": plan.icons.iter().map(|i| &i.name).collect::<Vec<_>>() }),
        })
    }
}

// ------------------------------------------------------------------ image generation (owner's key)

/// The owner's image categories and their style references: list them, and when
/// the owner asks, set or clear a reference or add, change or remove a category.
pub struct StyleReferences(pub Arc<SiteEnv>);

#[async_trait]
impl Tool for StyleReferences {
    fn spec(&self) -> ToolSpec {
        spec("style_references", "The owner's image categories and style references. Each category (e.g. Stock photos, Illustrations, a mascot, \"Menu dishes\") has a base look, notes, and its own style reference: an approved image every new image in it is drawn to match; 'main' is the overall look on top. generate_image (category) sends main plus the category's reference automatically, and the first approved image of a category becomes its reference by itself. Actions: list; and only when the owner asks: set (role = main or a category id, asset = an approved image) / clear (role); add_category (name, base, notes); update_category (category, name, notes); remove_category (category: its images stay in Assets).",
            json!({"type":"object","required":["action"],"properties":{
                "action":{"type":"string","enum":["list","set","clear","add_category","update_category","remove_category"]},
                "role":{"type":"string","description":"for set/clear: main or a category id"},
                "asset":{"type":"string","description":"for set: the approved image's asset id"},
                "category":{"type":"string","description":"for update/remove: the category's id or name"},
                "name":{"type":"string"},
                "base":{"type":"string","enum":["photo","illustration","character","graphic","texture"],"description":"for add: which brand brief it starts from"},
                "notes":{"type":"string","description":"what these images are and how they look, in the owner's words"}}}), Risk::Create)
    }
    async fn run(&self, args: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let env = &self.0;
        let s = |k: &str| args[k].as_str().unwrap_or_default().trim().to_string();
        let find = |key: String| async move { crate::style_refs::category(env, &key).await.ok_or_else(|| ToolError::Args(format!("there's no image category “{key}”"))) };
        match args["action"].as_str().unwrap_or("list") {
            "set" => {
                let asset = s("asset");
                let asset = asset.trim_start_matches("asset:");
                if asset.is_empty() {
                    return Err(ToolError::Args("asset is required".into()));
                }
                let role = match s("role").as_str() {
                    "main" => "main".to_string(),
                    r => find(r.to_string()).await?.id,
                };
                let r = crate::style_refs::set(env, "owner", &role, asset).await.map_err(ToolError::Args)?;
                let label = crate::style_refs::label(env, &role).await;
                Ok(ToolOutput { summary: format!("“{}” is now the reference for {label}. New images there follow it.", r.title), files: vec![], data: json!({ "role": role, "asset": r.asset_id }) })
            }
            "clear" => {
                let role = match s("role").as_str() {
                    "main" => "main".to_string(),
                    r => find(r.to_string()).await?.id,
                };
                crate::style_refs::clear(env, "owner", &role).await.map_err(ToolError::Args)?;
                let label = crate::style_refs::label(env, &role).await;
                Ok(ToolOutput { summary: format!("Cleared the reference for {label}; the next approved image there takes its place."), files: vec![], data: json!({ "role": role }) })
            }
            "add_category" => {
                let c = crate::style_refs::add_category(env, "owner", &s("name"), &s("base"), &s("notes")).await.map_err(ToolError::Args)?;
                Ok(ToolOutput { summary: format!("Added the category “{}” (id {}). Its first approved image will set its style.", c.name, c.id), files: vec![], data: json!({ "id": c.id }) })
            }
            "update_category" => {
                let c = find(s("category")).await?;
                let notes = if args["notes"].is_string() { s("notes") } else { c.notes.clone() };
                let c = crate::style_refs::update_category(env, "owner", &c.id, &s("name"), &notes).await.map_err(ToolError::Args)?;
                Ok(ToolOutput { summary: format!("Updated “{}”.", c.name), files: vec![], data: json!({ "id": c.id }) })
            }
            "remove_category" => {
                let c = find(s("category")).await?;
                crate::style_refs::remove_category(env, "owner", &c.id).await.map_err(ToolError::Args)?;
                Ok(ToolOutput { summary: format!("Removed the category “{}”. Its images stay in Assets.", c.name), files: vec![], data: json!({ "id": c.id }) })
            }
            _ => {
                let refs = crate::style_refs::list(env).await;
                let line = |label: String, role: &str, extra: String| match refs.iter().find(|r| r.role == role) {
                    Some(r) => format!("{label}{extra}: reference asset:{} · {} ({})", r.asset_id, r.title, if r.how == "first" { "first approved" } else { "chosen by the owner" }),
                    None => format!("{label}{extra}: no reference yet (the first approved image sets it)"),
                };
                let mut lines = vec![line("Main style".into(), "main", String::new())];
                let cats = crate::style_refs::categories(env).await;
                for c in &cats {
                    let notes = if c.notes.is_empty() { String::new() } else { format!(" · {}", c.notes) };
                    lines.push(line(format!("{} (id {}, base {})", c.name, c.id, c.base), &c.id, notes));
                }
                Ok(ToolOutput {
                    summary: lines.join("\n"),
                    files: vec![],
                    data: json!({
                        "categories": cats.iter().map(|c| json!({"id": c.id, "name": c.name, "base": c.base, "notes": c.notes})).collect::<Vec<_>>(),
                        "references": refs.iter().map(|r| json!({"role": r.role, "asset": r.asset_id, "title": r.title, "how": r.how})).collect::<Vec<_>>(),
                    }),
                })
            }
        }
    }
}

pub struct GenerateImage(pub Arc<SiteEnv>);

pub async fn image_key(env: &SiteEnv) -> Option<(String, String)> {
    let row: Option<(String, Option<Vec<u8>>)> = sqlx::query_as("SELECT config_json, secret_enc FROM providers WHERE id = 'images'").fetch_optional(&env.pool).await.ok().flatten();
    let (cfg, enc) = row?;
    let key = String::from_utf8(jugg_crypto::open(&env.ring, &enc?, b"providers:secret:images").ok()?).ok()?;
    let model = serde_json::from_str::<Value>(&cfg).ok().and_then(|v| v["model"].as_str().map(str::to_string)).unwrap_or_else(|| "gpt-image-1".into());
    Some((key, model))
}

pub async fn save_image_key(env: &SiteEnv, key: Option<String>, model: Option<String>) -> Result<(), String> {
    let model = model.filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "gpt-image-1".into());
    let enc = match key.filter(|k| !k.trim().is_empty()) {
        Some(k) => Some(jugg_crypto::seal(&env.ring, k.trim().as_bytes(), b"providers:secret:images").map_err(|e| e.to_string())?),
        None => sqlx::query_scalar::<_, Option<Vec<u8>>>("SELECT secret_enc FROM providers WHERE id = 'images'").fetch_optional(&env.pool).await.map_err(|e| e.to_string())?.flatten(),
    };
    sqlx::query("INSERT INTO providers (id, kind, label, config_json, secret_enc, priority, enabled, created_at) VALUES ('images','openai_api','Image generation',?,?,50,1,?)
                 ON CONFLICT(id) DO UPDATE SET config_json = excluded.config_json, secret_enc = excluded.secret_enc")
        .bind(json!({ "model": model }).to_string())
        .bind(enc)
        .bind(jugg_core::now_unix())
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[async_trait]
impl Tool for GenerateImage {
    fn spec(&self) -> ToolSpec {
        spec("generate_image", "Make ONE image (stock-style photo, illustration, character, brand graphic, texture, icon, logo exploration) with GPT Image in the owner's own ChatGPT plan. The brand's palette and imagery rules are written into the prompt for you, and the brand's style references go with it as reference images automatically: the main style reference plus the one for its category. The owner keeps their own image categories (see style_references: e.g. Team portraits, Menu illustrations, Mascot); pass category to make one of them. The first approved image of a category becomes its reference, so until a category has one, make a single image of it and let the owner approve it before making more. Every new image is then style-checked automatically against its references and the brand; one that's off is rejected with the reasons (list_assets shows the style check), so make it again fixing those problems rather than asking the owner to accept it. To work from existing files (an approved photo to restyle, a character to keep, a layout to follow), pass their asset ids in references. When Codex is signed in on this box the image is made automatically in the background (about a minute); otherwise the owner gets an Open in ChatGPT button and drops the result back here. Either way it lands in Assets for review and you get a message naming it. For a logo (kind logo): don't vectorize it yourself. When the owner approves it in Assets, Vectorverter makes the full logo file set (SVG, PDF, EPS, PNG, WebP) automatically; if they approve it in chat instead, call finish_logo with its asset id. Call once per image the owner needs (at most 3 per reply), then stop and tell the owner in one short sentence that the image is on its way. Never call again for the same image.",
            json!({"type":"object","required":["prompt"],"properties":{
                "prompt":{"type":"string","description":"what to show; the brand rules are added automatically"},
                "title":{"type":"string","description":"short name for the asset, e.g. 'Homepage hero'"},
                "kind":{"type":"string","enum":["image","illustration","character","graphic","texture","icon_set","logo"],"description":"image = a realistic stock-style photo; illustration = flat brand-palette artwork; character = the brand's recurring character or mascot (kept the same every time); graphic = a brand shape, badge, divider or motif; texture = a quiet background; icon_set = one single pictogram (for a family of icons use make_icon_set instead); logo = a logo exploration. Each gets its own brand brief and its own style reference."},
                "shape":{"type":"string","enum":["square","landscape","portrait"]},
                "category":{"type":"string","description":"the owner's image category (name or id, see style_references list). It picks the brief, the style reference and the category's notes; overrides kind for the look"},
                "references":{"type":"array","items":{"type":"string"},"maxItems":4,"description":"optional asset ids (from list_assets) of pictures to work from, sent with the style references"}}}), Risk::Create)
    }
    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let prompt = args["prompt"].as_str().unwrap_or_default().trim().to_string();
        if prompt.is_empty() || prompt.len() > 2000 {
            return Err(ToolError::Args("prompt is required".into()));
        }
        let requested = args["kind"].as_str().unwrap_or("image");
        // The owner's category (named, or the one matching the kind) sets the brief,
        // the style reference and its notes.
        let named = args["category"].as_str().filter(|c| !c.trim().is_empty());
        let cat = crate::style_refs::resolve(&self.0, named, requested).await;
        if let (Some(n), None) = (named, &cat) {
            let have: Vec<String> = crate::style_refs::categories(&self.0).await.into_iter().map(|c| c.name).collect();
            return Err(ToolError::Args(format!("there's no image category “{n}”; the categories are: {}. Ask the owner before adding one (style_references add_category).", have.join(", "))));
        }
        let brief = match (&cat, requested) {
            (_, "icon_set" | "icon" | "logo") => jugg_brand::ImageKind::parse(requested),
            (Some(c), _) => c.kind(),
            (None, _) => jugg_brand::ImageKind::parse(requested),
        };
        // Library kind (illustrations, characters, graphics are filed as images;
        // their category is their style role).
        let kind = match (requested, brief) {
            (k @ ("icon_set" | "logo"), _) => k,
            (_, jugg_brand::ImageKind::Texture) => "texture",
            _ => "image",
        };
        let cat = cat.filter(|_| brief.style_role().is_some());
        let role = cat.as_ref().map(|c| c.id.as_str());
        let what = cat.as_ref().map(|c| format!("“{}” images", c.name)).unwrap_or_default();
        let chosen: Vec<String> = args["references"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).map(|s| s.trim().trim_start_matches("asset:").to_string()).filter(|s| !s.is_empty()).take(4).collect();
        // No batches before the style is set: while this kind has no reference, the
        // one image already on its way (or waiting for approval) sets it.
        let first = match role {
            Some(r) => crate::style_refs::missing(&self.0, &[r]).await.iter().any(|m| m == r),
            None => false,
        };
        if let (true, Some(r)) = (first, role) {
            if let Some(t) = crate::style_refs::pending_first(&self.0, r).await {
                return Err(ToolError::Args(format!(
                    "“{t}” will set the style for the {what} once the owner approves it. Make no more of them until then; tell the owner to approve it in Assets (or pick a reference in Brand → Style references)."
                )));
            }
        }
        let shape = match args["shape"].as_str() {
            Some(s @ ("landscape" | "portrait")) => s,
            _ => "square",
        };
        let title: String = args["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(&prompt).trim().chars().take(60).collect();
        let conversation = ctx.job_dir.file_name().map(|n| n.to_string_lossy().to_string()).ok_or_else(|| ToolError::Failed("no conversation".into()))?;
        let brand = self.0.brand.read().await.clone();
        let mut full = brand.image_prompt(brief, jugg_brand::Aspect::parse(shape), &prompt);
        if let Some(c) = &cat {
            full = format!("{full} {}", c.prompt_note());
        }
        let id = crate::images::create_handoff_styled(&self.0, &conversation, &full, kind, shape, &title, role, &chosen).await.map_err(ToolError::Failed)?;
        let sets = if first {
            format!(" It's the first of the {what}: once the owner approves it, it becomes their style reference, so make no more of them until then.")
        } else {
            String::new()
        };
        let how = if crate::images::codex_ready(&self.0.cfg).await {
            format!("Image “{title}” is being made automatically in the owner's ChatGPT (about a minute). It appears in this chat and in Assets by itself; the owner has nothing to do.")
        } else {
            format!("Image “{title}” is ready for the owner to make: they get an Open in ChatGPT button with the prompt filled in, then drop the image back here. It then lands in Assets.")
        };
        Ok(ToolOutput {
            summary: format!("{how}{sets}"),
            files: vec![],
            data: json!({ "handoff": id }),
        })
    }
}
