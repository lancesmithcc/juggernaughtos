//! New pictures made for another piece of work (a video's scenes, a social post's
//! or a flyer's photo) when nothing already approved fits.
//!
//! Each is made exactly like a `generate_image` request: the brand brief for its
//! category, the category's notes, and its style references (main + the
//! category's, plus pictures made earlier for the same piece, so a set of
//! scenes stays consistent) go to the automatic image engine (ChatGPT through
//! Codex, the OpenAI API or OpenRouter, whichever is set up). The tool waits
//! for it, then for its style check, and remakes it once if the check rejects
//! it. Nothing off-brand comes back: an image that fails twice is an error.

use crate::server::AppState;
use crate::site::SiteEnv;
use jugg_db::sqlx;
use std::time::Duration;

/// Longest wait for one picture to be made.
const MAKE_SECS: u64 = 8 * 60;
/// Longest wait for its style check.
const CHECK_SECS: u64 = 4 * 60;

/// One picture to make.
#[derive(Debug, Clone, Default)]
pub struct Need {
    /// What it shows.
    pub prompt: String,
    /// The owner's image category (id or name); the one matching `kind` if unset.
    pub category: Option<String>,
    /// photo | illustration | character | graphic | texture
    pub kind: String,
    /// square | landscape | portrait
    pub shape: String,
    pub title: String,
}

/// The running app, for tools that need to start the image engine.
fn app() -> Result<&'static AppState, String> {
    crate::server::APP.get().ok_or_else(|| "new images can't be made from here".to_string())
}

/// Make one picture (see the module docs). `earlier` are pictures already made
/// for the same piece of work; they go along as references. Returns the new
/// asset's id.
pub async fn make(env: &SiteEnv, conversation: &str, need: &Need, earlier: &[String]) -> Result<String, String> {
    let st = app()?;
    if crate::images::auto_engine(st).await.is_none() {
        return Err("no automatic image engine is set up (Settings → Image generation: sign Codex in with ChatGPT, or add an OpenAI or OpenRouter key)".into());
    }
    let cat = crate::style_refs::resolve(env, need.category.as_deref(), if need.kind.is_empty() { "photo" } else { &need.kind }).await;
    if let (Some(n), None) = (need.category.as_deref().filter(|n| !n.trim().is_empty()), &cat) {
        return Err(format!("there's no image category “{n}”"));
    }
    let look = cat.as_ref().map(|c| c.kind()).unwrap_or_else(|| jugg_brand::ImageKind::parse(&need.kind));
    let shape = match need.shape.as_str() {
        s @ ("landscape" | "portrait") => s,
        _ => "square",
    };
    let brand = env.brand.read().await.clone();
    let mut prompt = need.prompt.trim().to_string();
    for attempt in 0..2 {
        let mut full = brand.image_prompt(look, jugg_brand::Aspect::parse(shape), &prompt);
        if let Some(c) = &cat {
            full = format!("{full} {}", c.prompt_note());
        }
        let library = if look == jugg_brand::ImageKind::Texture { "texture" } else { "image" };
        let title: String = need.title.chars().take(60).collect();
        let id = crate::images::create_handoff_styled(env, conversation, &full, library, shape, &title, cat.as_ref().map(|c| c.id.as_str()), earlier).await?;
        crate::images::start_auto(st, &id).await?;
        let asset = wait_made(st, &id).await?;
        let check = wait_checked(st, &asset).await;
        match check {
            Some(c) if c.status == "fail" => {
                if attempt == 0 {
                    // Once more, told what was wrong.
                    prompt = format!("{}. Avoid these problems seen in the last attempt: {}", need.prompt.trim().trim_end_matches('.'), c.problems.join("; "));
                    continue;
                }
                return Err(format!("the new picture for “{}” didn't pass the style check twice ({})", need.title, c.summary));
            }
            _ => return Ok(asset),
        }
    }
    Err("the picture couldn't be made".into())
}

async fn wait_made(st: &AppState, handoff: &str) -> Result<String, String> {
    let until = std::time::Instant::now() + Duration::from_secs(MAKE_SECS);
    loop {
        let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as("SELECT status, asset_id, note FROM image_handoffs WHERE id = ?").bind(handoff).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
        match row {
            Some((s, Some(asset), _)) if s == "done" => return Ok(asset),
            Some((s, _, Some(note))) if s == "waiting" => return Err(format!("the image engine couldn't make it: {}", crate::images::plain_note(&note))),
            Some((s, _, _)) if s == "cancelled" => return Err("the picture request was withdrawn".into()),
            None => return Err("the picture request is gone".into()),
            _ => {}
        }
        if std::time::Instant::now() > until {
            return Err("the picture took too long to make".into());
        }
        tokio::time::sleep(Duration::from_secs(4)).await;
    }
}

/// Its style check once it's done (`None` if it timed out).
async fn wait_checked(st: &AppState, asset: &str) -> Option<crate::style_check::Check> {
    let until = std::time::Instant::now() + Duration::from_secs(CHECK_SECS);
    loop {
        let raw: Option<String> = sqlx::query_scalar("SELECT style_check_json FROM assets WHERE id = ?").bind(asset).fetch_optional(&st.pool).await.ok().flatten().flatten();
        if let Some(c) = raw.and_then(|j| serde_json::from_str::<crate::style_check::Check>(&j).ok()) {
            if c.status != "checking" {
                return Some(c);
            }
        }
        if std::time::Instant::now() > until {
            return None;
        }
        tokio::time::sleep(Duration::from_secs(4)).await;
    }
}

/// A picture's bytes and type for building with: an approved one (export-checked
/// like any source), or one just made for this piece (its style check passed).
pub async fn bytes(env: &SiteEnv, id: &str, made_here: bool) -> Result<(Vec<u8>, String), String> {
    if !made_here {
        return crate::studio::checked_source(env, id).await;
    }
    let row: Option<(String, String)> = sqlx::query_as("SELECT storage_path, mime FROM assets WHERE id = ? AND discarded_at IS NULL").bind(id).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let (stored, mime) = row.ok_or("the new picture is gone")?;
    if stored.contains('/') || stored.contains("..") {
        return Err("that file can't be read".into());
    }
    Ok((std::fs::read(env.cfg.assets_dir().join(stored)).map_err(|e| e.to_string())?, mime))
}

/// The conversation a tool call belongs to (its job folder's name).
pub fn conversation(ctx: &jugg_tools::ToolContext) -> String {
    ctx.job_dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "jobs".into())
}
