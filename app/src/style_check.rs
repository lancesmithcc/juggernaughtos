//! The connected AI looks at pictures so the style holds:
//!
//! * **Reference notes.** When an image becomes a style reference, the AI writes a
//!   few lines on how its style applies (medium, colour, light, composition,
//!   texture, mood). They go with the reference into every prompt and every check;
//!   the owner can edit them.
//! * **Style check.** Every newly made picture is compared with its references and
//!   the brand's imagery rules. One that's off-brand or off-style is rejected with
//!   the reasons on its card (the owner can still choose Use anyway). If the AI
//!   can't look (none connected, timed out), the image is left for the owner and
//!   says it wasn't checked.

use crate::server::AppState;
use jugg_db::sqlx;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A style check result, as stored on the asset (`style_check_json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Check {
    /// checking | pass | fail | skipped
    pub status: String,
    #[serde(default)]
    pub score: u8,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// Lowest score (out of 10) that passes.
pub const PASS: u8 = 6;
/// How long one look may take.
const SECS: u64 = 150;

/// Roles whose notes are being written now (one at a time each).
static WRITING: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);

/// Write notes for every reference that has none yet (in the background).
pub fn fill_notes(st: &AppState) {
    let st = st.clone();
    tokio::spawn(async move {
        for r in crate::style_refs::list(&st.site).await.into_iter().filter(|r| r.notes.trim().is_empty()) {
            let fresh = WRITING.lock().map(|mut g| g.get_or_insert_with(Default::default).insert(r.role.clone())).unwrap_or(false);
            if !fresh {
                continue;
            }
            write_notes(&st, &r.role, &r.asset_id).await;
            if let Ok(mut g) = WRITING.lock() {
                if let Some(s) = g.as_mut() {
                    s.remove(&r.role);
                }
            }
        }
    });
}

async fn write_notes(st: &AppState, role: &str, asset: &str) {
    let files: Vec<_> = crate::style_refs::files(&st.site, &[asset.to_string()]).await.into_iter().map(|(_, p)| p).collect();
    if files.is_empty() {
        return;
    }
    let label = crate::style_refs::label(&st.site, role).await;
    let what = if role == "main" { "the brand's main style reference, the overall look every image shares".to_string() } else { format!("the style reference for the brand's “{label}” images") };
    let system = "You are a brand art director. You describe visual style precisely and briefly, in plain words.";
    let prompt = format!(
        "Image 1 is {what}. Write 3 to 6 short lines on how its style should carry into new images: medium and rendering, colour and grading, \
         light, composition and framing, texture and finish, mood. Describe the style, not the subject, so it applies to any new subject. \
         Each line under 20 words. Plain lines only: no headings, bullets, numbering or quotes."
    );
    let Some(reply) = crate::discover::ask_ai_seeing(st, "style-notes", system, &prompt, &files, SECS).await else { return };
    let notes: String = reply
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim())
        .filter(|l| !l.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");
    // Only if it's still the same picture and nobody wrote notes meanwhile.
    let still: Option<(String, String)> = sqlx::query_as("SELECT asset_id, notes FROM style_refs WHERE role = ?").bind(role).fetch_optional(&st.pool).await.ok().flatten();
    if still.is_some_and(|(a, n)| a == asset && n.trim().is_empty()) && !notes.is_empty() {
        let _ = crate::style_refs::set_notes(&st.site, "system", role, &notes).await;
    }
}

/// Read the model's verdict: `{"on_style": bool, "score": 0-10, "summary": "", "problems": []}`.
pub fn parse(reply: &str) -> Option<Check> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    let v: Value = serde_json::from_str(reply.get(start..=end)?).ok()?;
    let score = v["score"].as_u64().or_else(|| v["score"].as_f64().map(|f| f.round() as u64))?.min(10) as u8;
    let on = v["on_style"].as_bool().unwrap_or(score >= PASS);
    let problems: Vec<String> = v["problems"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(|p| p.trim().chars().take(200).collect::<String>()).filter(|p| !p.is_empty()).take(5).collect();
    let summary: String = v["summary"].as_str().unwrap_or_default().trim().chars().take(240).collect();
    Some(Check { status: if on && score >= PASS { "pass" } else { "fail" }.into(), score, summary, problems })
}

async fn store(st: &AppState, asset: &str, c: &Check) {
    let _ = sqlx::query("UPDATE assets SET style_check_json = ? WHERE id = ?").bind(serde_json::to_string(c).unwrap_or_default()).bind(asset).execute(&st.pool).await;
}

/// Check a newly made picture in the background (see the module docs).
pub fn check_new(st: &AppState, asset: &str) {
    let (st, asset) = (st.clone(), asset.to_string());
    tokio::spawn(async move { check(&st, &asset).await });
}

/// Check one picture now. Returns what was stored (`None` if it isn't one to check).
pub async fn check(st: &AppState, asset: &str) -> Option<Check> {
    type Row = (String, String, String, Option<String>, String);
    let (kind, mime, status, role, title): Row =
        sqlx::query_as("SELECT kind, mime, status, style_role, title FROM assets WHERE id = ? AND discarded_at IS NULL").bind(asset).fetch_optional(&st.pool).await.ok().flatten()?;
    // Pictures only; logos and icon sets have their own checks.
    if !mime.starts_with("image/") || mime.contains("svg") || !(role.is_some() || ["image", "texture"].contains(&kind.as_str())) {
        return None;
    }
    store(st, asset, &Check { status: "checking".into(), ..Default::default() }).await;
    // References get their notes before they're used to judge.
    fill_notes(st);
    let cat = match role.as_deref() {
        Some(r) => crate::style_refs::category(&st.site, r).await.filter(|c| c.id == r),
        None => None,
    };
    // The references it was made with (fixed on its request), else today's for its category.
    let fixed: Option<String> = sqlx::query_scalar::<_, Option<String>>("SELECT refs_json FROM image_handoffs WHERE asset_id = ? ORDER BY created_at DESC LIMIT 1").bind(asset).fetch_optional(&st.pool).await.ok().flatten().flatten();
    let mut refs: Vec<String> = fixed.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
    if refs.is_empty() {
        refs = crate::style_refs::for_request(&st.site, role.as_deref(), &[]).await;
    }
    refs.retain(|r| r != asset);
    let mut files: Vec<std::path::PathBuf> = crate::style_refs::files(&st.site, &[asset.to_string()]).await.into_iter().map(|(_, p)| p).collect();
    if files.is_empty() {
        return None;
    }
    let (kept, ref_files): (Vec<String>, Vec<std::path::PathBuf>) = crate::style_refs::files(&st.site, &refs).await.into_iter().unzip();
    files.extend(ref_files);
    let brand = st.brand.read().await.clone();
    let look = cat.as_ref().map(|c| c.kind()).unwrap_or_else(|| jugg_brand::ImageKind::parse(&kind));
    // The shape isn't style: leave the brief's aspect-ratio sentence out.
    let rules = brand.image_brief(look, jugg_brand::Aspect::Square);
    let rules = rules.trim_end_matches(jugg_brand::Aspect::Square.sentence()).trim();
    let category = cat.as_ref().map(|c| c.prompt_note()).unwrap_or_default();
    let refs_text = if kept.is_empty() {
        "There is no style reference yet: judge it against the brand rules alone.".to_string()
    } else {
        // Same words the image model was given, shifted by one (image 1 is the new picture).
        crate::style_refs::note(&st.site, role.as_deref(), &kept).await.replace("Image ", "Reference image ").replace("Reference images are attached.", "")
    };
    let system = "You are a strict brand art director reviewing a newly generated image before the owner sees it. You reply with JSON only.";
    let prompt = format!(
        "Image 1 is the new picture, “{title}”. The images after it are its style references, in order (reference image 1 is image 2, and so on).\n\
         {refs_text}\n\
         Brand rules for this kind of image: {rules} {category}\n\n\
         Decide whether the new picture is on brand and in the same style as its references: medium and rendering, colour and grading, light, \
         line and texture, composition, mood; for a character, the same character. A different subject is fine; a different look is not. Also flag \
         broken anatomy, garbled text or lettering, watermarks, and anything the brand rules forbid. Don't judge its shape, size or aspect ratio.\n\
         Reply with JSON only: {{\"on_style\": true or false, \"score\": 0 to 10 (10 = indistinguishable from the references' style and fully on brand), \
         \"summary\": \"one plain sentence for the owner\", \"problems\": [\"short, specific problems; empty if none\"]}}"
    );
    let reply = crate::discover::ask_ai_seeing(st, "style-check", system, &prompt, &files, SECS).await;
    let result = match reply.as_deref().and_then(parse) {
        Some(c) => c,
        None => Check { status: "skipped".into(), summary: "The style wasn't checked: no AI was available to look at it.".into(), ..Default::default() },
    };
    store(st, asset, &result).await;
    if result.status == "fail" {
        // Off-style: rejected with the reasons (the owner can still Use anyway).
        let changed = sqlx::query("UPDATE assets SET status = 'rejected' WHERE id = ? AND status IN ('review', 'draft')").bind(asset).execute(&st.pool).await.map(|r| r.rows_affected()).unwrap_or(0);
        if changed > 0 {
            let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), "system", "asset.style_rejected", &json!({ "id": asset, "score": result.score, "was": status })).await;
        }
    }
    tracing::info!(asset, status = %result.status, score = result.score, "style check");
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts_parse_and_threshold() {
        let ok = parse("Sure: {\"on_style\": true, \"score\": 8, \"summary\": \"Matches.\", \"problems\": []} done").unwrap();
        assert_eq!((ok.status.as_str(), ok.score), ("pass", 8));
        let low = parse(r#"{"on_style": true, "score": 4, "summary": "Too glossy.", "problems": ["3D render look"]}"#).unwrap();
        assert_eq!(low.status, "fail", "a low score fails even if the model says on style");
        let no = parse(r#"{"on_style": false, "score": 9, "summary": "", "problems": ["different character"]}"#).unwrap();
        assert_eq!((no.status.as_str(), no.problems.len()), ("fail", 1));
        assert_eq!(parse(r#"{"on_style": true, "score": 7.6}"#).unwrap().score, 8);
        assert!(parse("no json here").is_none());
        assert!(parse(r#"{"summary": "no score"}"#).is_none());
    }

    #[tokio::test]
    async fn without_an_ai_nothing_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = jugg_core::Config::dev();
        cfg.data_dir = dir.path().join("data");
        cfg.keys_dir = dir.path().join("keys");
        cfg.tools_dir = dir.path().join("tools");
        cfg.steward_socket = dir.path().join("steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        let st = AppState::init(cfg, opts).await.expect("state");
        std::fs::create_dir_all(st.cfg.assets_dir()).unwrap();
        std::fs::write(st.cfg.assets_dir().join("new.png"), b"png").unwrap();
        for (id, mime, file) in [("new", "image/png", "new.png"), ("doc", "application/pdf", "new.png")] {
            sqlx::query("INSERT INTO assets (id, kind, title, status, storage_path, mime, bytes, sha256, created_at, style_role) VALUES (?, 'image', 'New', 'review', ?, ?, 3, ?, 1, 'illustration')")
                .bind(id).bind(file).bind(mime).bind(id).execute(&st.pool).await.unwrap();
        }
        assert!(check(&st, "doc").await.is_none(), "only pictures are checked");
        let c = check(&st, "new").await.expect("a picture is checked");
        assert_eq!(c.status, "skipped", "no AI connected: left for the owner, not rejected");
        let status: String = sqlx::query_scalar("SELECT status FROM assets WHERE id = 'new'").fetch_one(&st.pool).await.unwrap();
        assert_eq!(status, "review");
    }
}
