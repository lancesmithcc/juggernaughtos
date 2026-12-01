//! Image categories and their style references: approved images every new image
//! is drawn to match, so the brand's pictures read as one family.
//!
//! * Categories are the owner's own (any number; add, rename, remove). Each has a
//!   base look (photo, illustration, character, graphic or texture: which brand
//!   brief it starts from), optional style notes, and its own reference.
//! * `main` is the overall look, on top of which each category's reference sits.
//! * The first approved image of a category becomes its reference, and the first
//!   approved image of any category the main one. The owner (in Brand, from an
//!   approved image in Assets, or by asking in chat) can swap or clear any of them.
//! * Every image request carries main + its category's reference (plus any assets
//!   the agent chose) as reference images, fixed on the request so Codex, the API
//!   and a hand-made ChatGPT image all see the same ones.
//! * Until a category has a reference nothing makes its images in bulk: an image
//!   set makes one and waits, and only one is in flight at a time.

use crate::site::SiteEnv;
use jugg_db::sqlx;

/// Most reference images sent with one request (main + category + chosen assets).
pub const MAX_REFS: usize = 6;

/// The base looks a category can start from (each has its own brand brief).
pub const BASES: [(&str, &str); 5] = [("photo", "Photo"), ("illustration", "Illustration"), ("character", "Character"), ("graphic", "Graphic"), ("texture", "Texture")];

/// One of the owner's image categories.
#[derive(Debug, Clone, PartialEq)]
pub struct Category {
    pub id: String,
    pub name: String,
    /// photo | illustration | character | graphic | texture
    pub base: String,
    /// What these images are and how they look, in the owner's words (goes in every prompt).
    pub notes: String,
}

impl Category {
    /// The brand brief this category starts from.
    pub fn kind(&self) -> jugg_brand::ImageKind {
        jugg_brand::ImageKind::parse(&self.base)
    }

    /// Added to every prompt in this category.
    pub fn prompt_note(&self) -> String {
        let notes = self.notes.trim().trim_end_matches('.');
        if notes.is_empty() {
            format!("Category: the brand's “{}” images.", self.name)
        } else {
            format!("Category: the brand's “{}” images: {notes}.", self.name)
        }
    }
}

/// The owner's categories, in their order.
pub async fn categories(env: &SiteEnv) -> Vec<Category> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as("SELECT id, name, base, notes FROM image_categories ORDER BY position, created_at")
        .fetch_all(&env.pool)
        .await
        .unwrap_or_default();
    rows.into_iter().map(|(id, name, base, notes)| Category { id, name, base, notes }).collect()
}

/// A category by id or (case-insensitive) name.
pub async fn category(env: &SiteEnv, key: &str) -> Option<Category> {
    let key = key.trim();
    categories(env).await.into_iter().find(|c| c.id == key || c.name.eq_ignore_ascii_case(key))
}

/// The category for a request: the one named, else the one matching the kind
/// (by id, then by base look). `None` for icons and logos, or a kind with no
/// category left.
pub async fn resolve(env: &SiteEnv, named: Option<&str>, kind: &str) -> Option<Category> {
    if let Some(c) = named.filter(|n| !n.trim().is_empty()) {
        return category(env, c).await;
    }
    let base = jugg_brand::ImageKind::parse(kind).style_role()?;
    let all = categories(env).await;
    all.iter().find(|c| c.id == base).or_else(|| all.iter().find(|c| c.base == base)).cloned()
}

fn slug(name: &str) -> String {
    let s: String = name.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let s: String = s.chars().take(40).collect();
    if s.is_empty() || s == "main" { format!("cat-{}", &jugg_core::new_id()[..8]) } else { s }
}

fn clean(s: &str, n: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(n).collect::<String>().trim().to_string()
}

/// Add a category.
pub async fn add_category(env: &SiteEnv, actor: &str, name: &str, base: &str, notes: &str) -> Result<Category, String> {
    let name = clean(name, 60);
    if name.is_empty() {
        return Err("Give the category a name.".into());
    }
    if !BASES.iter().any(|(b, _)| *b == base) {
        return Err("Choose what it starts from: photo, illustration, character, graphic or texture.".into());
    }
    let all = categories(env).await;
    if all.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
        return Err(format!("There's already a category called “{name}”."));
    }
    if all.len() >= 30 {
        return Err("That's a lot of categories: remove one you don't use first.".into());
    }
    let mut id = slug(&name);
    let mut n = 2;
    while all.iter().any(|c| c.id == id) {
        id = format!("{}-{n}", slug(&name));
        n += 1;
    }
    let notes = clean(notes, 400);
    let position: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(position), 0) + 1 FROM image_categories").fetch_one(&env.pool).await.map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO image_categories (id, name, base, notes, position, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&name)
        .bind(base)
        .bind(&notes)
        .bind(position)
        .bind(jugg_core::now_unix())
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "style.category_added", &serde_json::json!({ "id": id, "base": base })).await;
    Ok(Category { id, name, base: base.into(), notes })
}

/// Rename a category or change its notes (its base look stays: references were
/// made for it).
pub async fn update_category(env: &SiteEnv, actor: &str, id: &str, name: &str, notes: &str) -> Result<Category, String> {
    let mut c = category(env, id).await.filter(|c| c.id == id).ok_or("That category is gone.")?;
    let name = clean(name, 60);
    if !name.is_empty() && !name.eq_ignore_ascii_case(&c.name) {
        if categories(env).await.iter().any(|o| o.id != id && o.name.eq_ignore_ascii_case(&name)) {
            return Err(format!("There's already a category called “{name}”."));
        }
        c.name = name;
    }
    c.notes = clean(notes, 400);
    sqlx::query("UPDATE image_categories SET name = ?, notes = ? WHERE id = ?").bind(&c.name).bind(&c.notes).bind(id).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "style.category_changed", &serde_json::json!({ "id": id })).await;
    Ok(c)
}

/// Remove a category and its reference. Its images stay in Assets.
pub async fn remove_category(env: &SiteEnv, actor: &str, id: &str) -> Result<(), String> {
    let n = sqlx::query("DELETE FROM image_categories WHERE id = ?").bind(id).execute(&env.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if n == 0 {
        return Err("That category is already gone.".into());
    }
    sqlx::query("DELETE FROM style_refs WHERE role = ?").bind(id).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "style.category_removed", &serde_json::json!({ "id": id })).await;
    Ok(())
}

/// "Main style", or the category's name.
pub async fn label(env: &SiteEnv, role: &str) -> String {
    if role == "main" {
        return "Main style".into();
    }
    category(env, role).await.filter(|c| c.id == role).map(|c| c.name).unwrap_or_else(|| role.replace('-', " "))
}

async fn valid_role(env: &SiteEnv, role: &str) -> bool {
    role == "main" || category(env, role).await.is_some_and(|c| c.id == role)
}

/// One reference in place: (role, asset id, asset title, how it was chosen:
/// first | owner, and notes on how its style applies).
#[derive(Debug, Clone, PartialEq)]
pub struct Ref {
    pub role: String,
    pub asset_id: String,
    pub title: String,
    pub how: String,
    pub notes: String,
}

/// The references in place (main first, then the categories' order). A
/// discarded asset, or a removed category, stops counting.
pub async fn list(env: &SiteEnv) -> Vec<Ref> {
    type Row = (String, String, String, String, Option<i64>, String);
    let mut rows: Vec<Row> = sqlx::query_as(
        "SELECT r.role, r.asset_id, a.title, r.how, c.position, r.notes FROM style_refs r JOIN assets a ON a.id = r.asset_id \
         LEFT JOIN image_categories c ON c.id = r.role WHERE a.discarded_at IS NULL AND (r.role = 'main' OR c.id IS NOT NULL)",
    )
    .fetch_all(&env.pool)
    .await
    .unwrap_or_default();
    rows.sort_by_key(|r| if r.0 == "main" { -1 } else { r.4.unwrap_or(999) });
    rows.into_iter().map(|(role, asset_id, title, how, _, notes)| Ref { role, asset_id, title, how, notes }).collect()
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
    let Some(role) = role else { return vec![] };
    if role == "main" || !valid_role(env, &role).await {
        return vec![];
    }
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
    if !valid_role(env, role).await {
        let names: Vec<String> = categories(env).await.into_iter().map(|c| c.id).collect();
        return Err(format!("“{role}” isn't a category; use main or one of: {}.", names.join(", ")));
    }
    let row: Option<(String, String, String)> = sqlx::query_as("SELECT title, status, mime FROM assets WHERE id = ? AND discarded_at IS NULL").bind(asset_id).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let (title, status, mime) = row.ok_or("That asset isn't in Assets.")?;
    if !mime.starts_with("image/") || mime.contains("svg") {
        return Err("A style reference has to be a picture (PNG, JPEG or WebP).".into());
    }
    if status != "final" {
        return Err("Approve it in Assets first: only approved images can set the style.".into());
    }
    // A new picture: its notes are written afresh (see `crate::style_check::fill_notes`).
    sqlx::query("INSERT INTO style_refs (role, asset_id, how, set_at, notes) VALUES (?, ?, 'owner', ?, '') ON CONFLICT(role) DO UPDATE SET asset_id = excluded.asset_id, how = 'owner', set_at = excluded.set_at, notes = CASE WHEN style_refs.asset_id = excluded.asset_id THEN style_refs.notes ELSE '' END")
        .bind(role)
        .bind(asset_id)
        .bind(jugg_core::now_unix())
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "style.reference_set", &serde_json::json!({ "asset": asset_id, "roles": [role], "how": "owner" })).await;
    Ok(Ref { role: role.into(), asset_id: asset_id.into(), title, how: "owner".into(), notes: String::new() })
}

/// The owner's (or the AI's first draft of) notes on how a reference's style applies.
pub async fn set_notes(env: &SiteEnv, actor: &str, role: &str, notes: &str) -> Result<(), String> {
    let notes = clean(notes, 1200);
    let n = sqlx::query("UPDATE style_refs SET notes = ? WHERE role = ?").bind(&notes).bind(role).execute(&env.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if n == 0 {
        return Err("That style reference is gone.".into());
    }
    if actor != "system" {
        let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), actor, "style.notes_changed", &serde_json::json!({ "role": role })).await;
    }
    Ok(())
}

/// Clear a slot: the next approved image of that kind becomes its reference.
pub async fn clear(env: &SiteEnv, actor: &str, role: &str) -> Result<(), String> {
    if !valid_role(env, role).await {
        return Err(format!("“{role}” isn't a category."));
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
    let cat = match role {
        Some(r) => category(env, r).await.filter(|c| c.id == r),
        None => None,
    };
    let lines: Vec<String> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let n = i + 1;
            let is = |slot: &str| refs.iter().any(|r| r.role == slot && r.asset_id == *id);
            let own = cat.as_ref().filter(|c| is(&c.id));
            let how = |slot: &str| {
                refs.iter().find(|r| r.role == slot && r.asset_id == *id).map(|r| r.notes.trim().replace('\n', "; ")).filter(|n| !n.is_empty()).map(|n| format!(" How the style applies: {n}.")).unwrap_or_default()
            };
            if let Some(c) = own.filter(|c| c.base == "character") {
                format!("Image {n} is the brand's “{}” character: draw this same character (face, proportions, outfit, colours, line style); only pose, expression and setting change.{}", c.name, how(&c.id))
            } else if let Some(c) = own {
                format!("Image {n} is the style reference for the “{}” images: match it closely (rendering, colour, light, line, finish).{}", c.name, how(&c.id))
            } else if is("main") {
                format!("Image {n} is the brand's main style reference: keep its overall look and mood.{}", how("main"))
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

/// The prompt seed for a category (or "main"): what every image prompt there
/// carries besides its subject. The brand brief for its base look (the shape is
/// added per request), the category's notes, and what its attached reference
/// images are for, with their style notes.
pub async fn seed(env: &SiteEnv, brand: &jugg_brand::BrandStandards, role: &str) -> String {
    let refs = list(env).await;
    if role == "main" {
        let main = refs.iter().find(|r| r.role == "main").map(|r| vec![r.asset_id.clone()]).unwrap_or_default();
        let note = note(env, Some("main"), &main).await;
        return if note.is_empty() {
            "Every image prompt carries the main style reference once there is one: the first approved image sets it.".into()
        } else {
            format!("Every image prompt, in every category, carries this:\n{note}")
        };
    }
    let Some(c) = category(env, role).await.filter(|c| c.id == role) else { return String::new() };
    let brief = brand.image_brief(c.kind(), jugg_brand::Aspect::Square);
    let brief = brief.trim_end_matches(jugg_brand::Aspect::Square.sentence()).trim();
    let ids = for_request(env, Some(&c.id), &[]).await;
    let refs_note = note(env, Some(&c.id), &ids).await;
    let refs_line = if refs_note.is_empty() { "No reference images yet: the first approved image here sets them.".to_string() } else { refs_note };
    format!("Subject: (what you ask for). {brief} {}\n\n{refs_line}", c.prompt_note())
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
        assert!(n.contains("Image 1 is the style reference for the “Illustrations” images") && n.contains("Image 2 is an asset the owner chose"), "{n}");
        assert_eq!(files(env, &["illo1".into(), "nope".into()]).await.len(), 1);
        // The prompt seed: brief for its base look, its category note, what its references are for.
        let brand = st.brand.read().await.clone();
        let seed = seed(env, &brand, "illustration").await;
        assert!(seed.contains("flat editorial illustration") && seed.contains("Category: the brand's “Illustrations” images") && seed.contains("style reference for the “Illustrations” images"), "{seed}");
        assert!(!seed.contains("aspect ratio"), "the shape is per request");
        assert!(super::seed(env, &brand, "main").await.contains("main style reference"));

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
        assert!(first.summary.contains("first of the “Characters” images"), "{}", first.summary);
        let role: Option<String> = sqlx::query_scalar("SELECT style_role FROM image_handoffs").fetch_one(&st.pool).await.unwrap();
        assert_eq!(role.as_deref(), Some("character"));
        match tool.run(ask("character"), &ctx).await {
            Err(ToolError::Args(m)) => assert!(m.contains("will set the style for the “Characters” images"), "{m}"),
            other => panic!("a second character before the first is approved: {other:?}"),
        }
        assert!(tool.run(ask("texture"), &ctx).await.is_ok(), "other kinds aren't held up");

        // Once a character is approved, characters flow (and carry the reference).
        picture(&st, "hero", Some("character"), "review").await;
        approve(&st, "hero").await;
        sqlx::query("UPDATE image_handoffs SET status = 'done'").execute(&st.pool).await.unwrap();
        let more = tool.run(serde_json::json!({ "prompt": "the baker waving", "kind": "character", "references": ["asset:hero"] }), &ctx).await.expect("after approval");
        assert!(!more.summary.contains("first of the"));
        let refs: Option<String> = sqlx::query_scalar("SELECT refs_json FROM image_handoffs WHERE status = 'waiting' AND style_role = 'character'").fetch_one(&st.pool).await.unwrap();
        assert_eq!(refs.as_deref(), Some(r#"["hero"]"#), "main and character are the same image: sent once");
    }

    #[tokio::test]
    async fn owners_categories_come_and_go_with_their_references() {
        let dir = tempfile::tempdir().unwrap();
        let st = fresh_state(dir.path()).await;
        let env = &st.site;
        assert_eq!(categories(env).await.len(), 5, "the built-in kinds are the starting categories");

        let menu = add_category(env, "owner", "Menu dishes", "photo", "Overhead shots on our marble counter").await.unwrap();
        assert_eq!(menu.id, "menu-dishes");
        assert!(add_category(env, "owner", "menu DISHES", "photo", "").await.is_err(), "names are unique");
        assert!(add_category(env, "owner", "Hologram", "hologram", "").await.is_err(), "base must be a known look");
        assert_eq!(category(env, "Menu Dishes").await.map(|c| c.id), Some("menu-dishes".into()), "found by name too");
        assert!(menu.prompt_note().contains("marble counter"));

        // generate_image in the category: photo brief, category notes, its own gate and role.
        let tool = crate::studio::GenerateImage(st.site.clone());
        let ctx = ToolContext { job_dir: st.cfg.data_dir.join("jobs").join("conv2"), brand: std::sync::Arc::new(st.brand.read().await.clone()), approved: false };
        tool.run(serde_json::json!({ "prompt": "the pickle plate", "category": "Menu dishes" }), &ctx).await.expect("first menu dish");
        let (role, prompt): (Option<String>, String) = sqlx::query_as("SELECT style_role, prompt FROM image_handoffs").fetch_one(&st.pool).await.unwrap();
        assert_eq!(role.as_deref(), Some("menu-dishes"));
        assert!(prompt.contains("realistic photograph") && prompt.contains("marble counter"), "{prompt}");
        assert!(tool.run(serde_json::json!({ "prompt": "the soup", "category": "menu-dishes" }), &ctx).await.is_err(), "no second before the first is approved");
        assert!(tool.run(serde_json::json!({ "prompt": "x", "category": "Nope" }), &ctx).await.is_err(), "unknown category");

        picture(&st, "dish", Some("menu-dishes"), "review").await;
        assert_eq!(approve(&st, "dish").await, ["menu-dishes", "main"]);
        update_category(env, "owner", "menu-dishes", "Plates", "").await.unwrap();
        assert_eq!(label(env, "menu-dishes").await, "Plates");

        // Removing it drops its reference (main stays) and the slot can't be set again.
        remove_category(env, "owner", "menu-dishes").await.unwrap();
        assert_eq!(list(env).await.iter().map(|r| r.role.as_str()).collect::<Vec<_>>(), ["main"]);
        assert!(set(env, "owner", "menu-dishes", "dish").await.is_err());
        assert!(remove_category(env, "owner", "menu-dishes").await.is_err());
        // A kind with no category of its own falls back to one with the same base.
        remove_category(env, "owner", "photo").await.unwrap();
        let team = add_category(env, "owner", "Team", "photo", "").await.unwrap();
        assert_eq!(resolve(env, None, "image").await.map(|c| c.id), Some(team.id));
        assert!(resolve(env, None, "icon_set").await.is_none());
    }
}
