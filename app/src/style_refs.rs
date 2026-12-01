//! Style references: approved images every new image is drawn to match, so the
//! brand's pictures read as one family.
//!
//! * `main` is the overall look. Each category (stock photos, illustrations,
//!   characters, graphics, textures) has its own reference on top of it.
//! * The first approved image of a category becomes its reference, and the first
//!   approved image of any category becomes the main one. The owner (in Brand, or
//!   by asking in chat) can swap or clear any of them.
//! * Every image request carries main + its category's reference (plus any assets
//!   the agent chose) as reference images, fixed on the request so Codex, the API
//!   and a hand-made ChatGPT image all see the same ones.
//! * Until a category has a reference, nothing makes images of it in bulk: an image
//!   set waits, and only one image of that kind is in flight at a time.

use crate::site::SiteEnv;
use jugg_db::sqlx;

/// Every reference slot: the main look, then the categories.
pub const ROLES: [&str; 6] = ["main", "photo", "illustration", "character", "graphic", "texture"];

/// Most reference images sent with one request (main + category + chosen assets).
pub const MAX_REFS: usize = 6;

/// "Illustrations", "Main style" …
pub fn label(role: &str) -> &'static str {
    match role {
        "main" => "Main style",
        r => jugg_brand::STYLE_ROLES.iter().find(|(k, _)| *k == r).map(|(_, l)| *l).unwrap_or("Images"),
    }
}

/// One reference in place: (role, asset id, asset title, how it was chosen: first | owner).
#[derive(Debug, Clone, PartialEq)]
pub struct Ref {
    pub role: String,
    pub asset_id: String,
    pub title: String,
    pub how: String,
}

/// The references in place, in [`ROLES`] order. A discarded asset stops counting.
pub async fn list(env: &SiteEnv) -> Vec<Ref> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT r.role, r.asset_id, a.title, r.how FROM style_refs r JOIN assets a ON a.id = r.asset_id WHERE a.discarded_at IS NULL",
    )
    .fetch_all(&env.pool)
    .await
    .unwrap_or_default();
    let mut out: Vec<Ref> = rows.into_iter().map(|(role, asset_id, title, how)| Ref { role, asset_id, title, how }).collect();
    out.sort_by_key(|r| ROLES.iter().position(|x| *x == r.role).unwrap_or(99));
    out
}

/// After an image is approved: if it's the first approved image of its category,
/// it becomes that category's reference (and the main one, if there's none yet).
/// Returns the roles it now fills.
pub async fn adopt_first(env: &SiteEnv, asset_id: &str) -> Vec<String> {
    let role: Option<String> = sqlx::query_scalar("SELECT style_role FROM assets WHERE id = ? AND status = 'final' AND discarded_at IS NULL AND mime LIKE 'image/%'")
        .bind(asset_id)
        .fetch_optional(&env.pool)
        .await
        .ok()
        .flatten()
        .flatten();
    let Some(role) = role.filter(|r| ROLES[1..].contains(&r.as_str())) else { return vec![] };
    let mut filled = Vec::new();
    for slot in [role.as_str(), "main"] {
        if !has(env, slot).await {
            let done = sqlx::query("INSERT OR IGNORE INTO style_refs (role, asset_id, how, set_at) VALUES (?, ?, 'first', ?)")
                .bind(slot)
                .bind(asset_id)
                .bind(jugg_core::now_unix())
                .execute(&env.pool)
                .await
                .map(|r| r.rows_affected() == 1)
                .unwrap_or(false);
            if done {
                filled.push(slot.to_string());
            }
        }
    }
    if !filled.is_empty() {
        let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "system", "style.reference_set", &serde_json::json!({ "asset": asset_id, "roles": filled, "how": "first" })).await;
    }
    filled
}

/// Whether a slot has a (not discarded) reference.
async fn has(env: &SiteEnv, role: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM style_refs r JOIN assets a ON a.id = r.asset_id WHERE r.role = ? AND a.discarded_at IS NULL")
        .bind(role)
        .fetch_one(&env.pool)
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
}

/// Make an approved image the reference for `role` (the owner's choice).
pub async fn set(env: &SiteEnv, actor: &str, role: &str, asset_id: &str) -> Result<Ref, String> {
    if !ROLES.contains(&role) {
        return Err(format!("“{role}” isn't a style reference; use one of: {}.", ROLES.join(", ")));
    }
    let row: Option<(String, String, String)> = sqlx::query_as("SELECT title, status, mime FROM assets WHERE id = ? AND discarded_at IS NULL").bind(asset_id).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let (title, status, mime) = row.ok_or("That asset isn't in Assets.")?;
    if !mime.starts_with("image/") || mime.contains("svg") {
        return Err("A style reference has to be a picture (PNG, JPEG or WebP).".into());
    }
    if status != "final" {
        return Err("Approve it in Assets first: only approved images can set the style.".into());
    }
    sqlx::query("INSERT INTO style_refs (role, asset_id, how, set_at) VALUES (?, ?, 'owner', ?) ON CONFLICT(role) DO UPDATE SET asset_id = excluded.asset_id, how = 'owner', set_at = excluded.set_at")
        .bind(role)
        .bind(asset_id)
        .bind(jugg_core::now_unix())
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "style.reference_set", &serde_json::json!({ "asset": asset_id, "roles": [role], "how": "owner" })).await;
    Ok(Ref { role: role.into(), asset_id: asset_id.into(), title, how: "owner".into() })
}

/// Clear a slot: the next approved image of that kind becomes its reference.
pub async fn clear(env: &SiteEnv, actor: &str, role: &str) -> Result<(), String> {
    if !ROLES.contains(&role) {
        return Err(format!("“{role}” isn't a style reference."));
    }
    sqlx::query("DELETE FROM style_refs WHERE role = ?").bind(role).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "style.reference_cleared", &serde_json::json!({ "role": role })).await;
    Ok(())
}

/// The references for one request: main, then the category's own, then any assets
/// the agent chose (pictures only, not discarded), without repeats.
pub async fn for_request(env: &SiteEnv, role: Option<&str>, chosen: &[String]) -> Vec<String> {
    let refs = list(env).await;
    let mut ids: Vec<String> = Vec::new();
    let push = |id: &str, ids: &mut Vec<String>| {
        if !ids.iter().any(|x| x == id) && ids.len() < MAX_REFS {
            ids.push(id.to_string());
        }
    };
    if role.is_some() {
        if let Some(r) = refs.iter().find(|r| r.role == "main") {
            push(&r.asset_id, &mut ids);
        }
    }
    if let Some(r) = role.and_then(|role| refs.iter().find(|r| r.role == role)) {
        push(&r.asset_id, &mut ids);
    }
    for id in chosen {
        let ok: bool = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM assets WHERE id = ? AND discarded_at IS NULL AND mime LIKE 'image/%' AND mime NOT LIKE '%svg%'")
            .bind(id)
            .fetch_one(&env.pool)
            .await
            .map(|n| n > 0)
            .unwrap_or(false);
        if ok {
            push(id, &mut ids);
        }
    }
    ids
}

/// The files behind asset ids (pictures only, still on disk), in the same order,
/// each with its id.
pub async fn files(env: &SiteEnv, ids: &[String]) -> Vec<(String, std::path::PathBuf)> {
    let mut out = Vec::new();
    for id in ids {
        let stored: Option<String> = sqlx::query_scalar("SELECT storage_path FROM assets WHERE id = ? AND mime LIKE 'image/%'").bind(id).fetch_optional(&env.pool).await.ok().flatten();
        if let Some(p) = stored.filter(|p| !p.contains('/') && !p.contains("..")) {
            let path = env.cfg.assets_dir().join(p);
            if path.is_file() {
                out.push((id.clone(), path));
            }
        }
    }
    out
}

/// What the image model is told about the attached references, in their order.
pub async fn note(env: &SiteEnv, role: Option<&str>, ids: &[String]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let refs = list(env).await;
    let lines: Vec<String> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let n = i + 1;
            let is = |slot: &str| refs.iter().any(|r| r.role == slot && r.asset_id == *id);
            if role == Some("character") && is("character") {
                format!("Image {n} is the brand's character: draw this same character (face, proportions, outfit, colours, line style); only pose, expression and setting change.")
            } else if role.is_some_and(is) {
                format!("Image {n} is the style reference for {}: match it closely (rendering, colour, light, line, finish).", label(role.unwrap_or_default()).to_lowercase())
            } else if is("main") {
                format!("Image {n} is the brand's main style reference: keep its overall look and mood.")
            } else {
                format!("Image {n} is an asset the owner chose to work from: use it as the request says.")
            }
        })
        .collect();
    format!(
        "Reference images are attached. {} Make a new image for this request in that style; never copy their exact composition, text or logos unless the request asks to.",
        lines.join(" ")
    )
}

/// Categories among `roles` that have no reference yet (and "main" if there's none).
pub async fn missing(env: &SiteEnv, roles: &[&str]) -> Vec<String> {
    let refs = list(env).await;
    let mut out: Vec<String> = Vec::new();
    if !refs.iter().any(|r| r.role == "main") {
        out.push("main".into());
    }
    for r in roles {
        if !refs.iter().any(|x| x.role == *r) && !out.iter().any(|o| o == r) {
            out.push((*r).to_string());
        }
    }
    out
}

/// An image of `role` already waiting to be made or approved (while the category
/// has no reference, that one sets the style: no second one in parallel).
pub async fn pending_first(env: &SiteEnv, role: &str) -> Option<String> {
    let waiting: Option<String> = sqlx::query_scalar("SELECT title FROM image_handoffs WHERE style_role = ? AND status IN ('waiting','making') ORDER BY created_at LIMIT 1")
        .bind(role)
        .fetch_optional(&env.pool)
        .await
        .ok()
        .flatten();
    if waiting.is_some() {
        return waiting;
    }
    sqlx::query_scalar("SELECT title FROM assets WHERE style_role = ? AND status IN ('review','draft') AND discarded_at IS NULL ORDER BY created_at DESC LIMIT 1")
        .bind(role)
        .fetch_optional(&env.pool)
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::AppState;
    use jugg_tools::{Tool, ToolContext, ToolError};

    async fn fresh_state(dir: &std::path::Path) -> AppState {
        let mut cfg = jugg_core::Config::dev();
        cfg.data_dir = dir.join("data");
        cfg.keys_dir = dir.join("keys");
        cfg.tools_dir = dir.join("tools");
        cfg.steward_socket = dir.join("steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        AppState::init(cfg, opts).await.expect("state")
    }

    /// A picture in Assets with a file on disk.
    async fn picture(st: &AppState, id: &str, role: Option<&str>, status: &str) {
        let file = format!("{id}.png");
        std::fs::create_dir_all(st.cfg.assets_dir()).unwrap();
        std::fs::write(st.cfg.assets_dir().join(&file), b"png").unwrap();
        sqlx::query("INSERT INTO assets (id, kind, title, status, storage_path, mime, bytes, sha256, created_at, style_role) VALUES (?, 'image', ?, ?, ?, 'image/png', 3, ?, 1, ?)")
            .bind(id)
            .bind(format!("Picture {id}"))
            .bind(status)
            .bind(&file)
            .bind(id)
            .bind(role)
            .execute(&st.pool)
            .await
            .unwrap();
    }

    async fn approve(st: &AppState, id: &str) -> Vec<String> {
        sqlx::query("UPDATE assets SET status = 'final' WHERE id = ?").bind(id).execute(&st.pool).await.unwrap();
        adopt_first(&st.site, id).await
    }

    #[tokio::test]
    async fn first_approved_sets_the_style_and_requests_carry_it() {
        let dir = tempfile::tempdir().unwrap();
        let st = fresh_state(dir.path()).await;
        let env = &st.site;
        picture(&st, "illo1", Some("illustration"), "review").await;
        picture(&st, "illo2", Some("illustration"), "review").await;
        picture(&st, "photo1", Some("photo"), "final").await;

        assert!(adopt_first(env, "illo1").await.is_empty(), "a draft sets nothing");
        assert_eq!(missing(env, &["photo", "illustration"]).await, ["main", "photo", "illustration"]);
        assert_eq!(approve(&st, "illo1").await, ["illustration", "main"], "first approved: its kind and the main look");
        assert!(approve(&st, "illo2").await.is_empty(), "the second one doesn't replace it");
        assert_eq!(missing(env, &["photo", "illustration"]).await, ["photo"]);

        // main, the kind's own, then the agent's chosen assets, without repeats.
        assert_eq!(for_request(env, Some("illustration"), &["photo1".into(), "illo1".into(), "nope".into()]).await, ["illo1", "photo1"]);
        assert_eq!(for_request(env, Some("photo"), &[]).await, ["illo1"], "no photo reference yet: the main look still applies");
        assert!(for_request(env, None, &[]).await.is_empty(), "icons and logos keep their own systems");
        let n = note(env, Some("illustration"), &["illo1".into(), "photo1".into()]).await;
        assert!(n.contains("Image 1 is the style reference for illustrations") && n.contains("Image 2 is an asset the owner chose"), "{n}");
        assert_eq!(files(env, &["illo1".into(), "nope".into()]).await.len(), 1);

        // The owner's choice: approved pictures only; clearing frees the slot.
        assert!(set(env, "owner", "main", "illo2").await.is_ok());
        assert!(set(env, "owner", "photo", "nope").await.is_err());
        picture(&st, "draft", Some("photo"), "review").await;
        assert!(set(env, "owner", "photo", "draft").await.unwrap_err().contains("Approve it"));
        assert!(set(env, "owner", "logo", "photo1").await.is_err());
        clear(env, "owner", "illustration").await.unwrap();
        assert_eq!(list(env).await.iter().map(|r| r.role.as_str()).collect::<Vec<_>>(), ["main"]);
        // A discarded reference stops counting.
        sqlx::query("UPDATE assets SET discarded_at = 2 WHERE id = 'illo2'").execute(&st.pool).await.unwrap();
        assert!(list(env).await.is_empty());
    }

    #[tokio::test]
    async fn no_batches_before_a_kind_has_a_reference() {
        let dir = tempfile::tempdir().unwrap();
        let st = fresh_state(dir.path()).await;
        let tool = crate::studio::GenerateImage(st.site.clone());
        let ctx = ToolContext { job_dir: st.cfg.data_dir.join("jobs").join("conv1"), brand: std::sync::Arc::new(st.brand.read().await.clone()), approved: false };
        let ask = |kind: &str| serde_json::json!({ "prompt": "a baker at dawn", "kind": kind, "title": "Baker" });

        let first = tool.run(ask("character"), &ctx).await.expect("the first character is made");
        assert!(first.summary.contains("first character"), "{}", first.summary);
        let role: Option<String> = sqlx::query_scalar("SELECT style_role FROM image_handoffs").fetch_one(&st.pool).await.unwrap();
        assert_eq!(role.as_deref(), Some("character"));
        match tool.run(ask("character"), &ctx).await {
            Err(ToolError::Args(m)) => assert!(m.contains("will set the style for characters"), "{m}"),
            other => panic!("a second character before the first is approved: {other:?}"),
        }
        assert!(tool.run(ask("texture"), &ctx).await.is_ok(), "other kinds aren't held up");

        // Once a character is approved, characters flow (and carry the reference).
        picture(&st, "hero", Some("character"), "review").await;
        approve(&st, "hero").await;
        sqlx::query("UPDATE image_handoffs SET status = 'done'").execute(&st.pool).await.unwrap();
        let more = tool.run(serde_json::json!({ "prompt": "the baker waving", "kind": "character", "references": ["asset:hero"] }), &ctx).await.expect("after approval");
        assert!(!more.summary.contains("first character"));
        let refs: Option<String> = sqlx::query_scalar("SELECT refs_json FROM image_handoffs WHERE status = 'waiting' AND style_role = 'character'").fetch_one(&st.pool).await.unwrap();
        assert_eq!(refs.as_deref(), Some(r#"["hero"]"#), "main and character are the same image: sent once");
    }
}
