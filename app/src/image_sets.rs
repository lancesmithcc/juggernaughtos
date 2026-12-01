//! Brand Image Sets: a short brand-aware brief → an editable list of images (what
//! each is for, what it shows, how many, which format) → the owner approves the
//! list → a queue makes them one at a time.
//!
//! The queue goes through the same engine path as single images (`create_handoff`
//! + `start_auto`), so it shares their pacing: Codex makes one image at a time
//! across the whole app and honours ChatGPT cooldowns; the API engines are paced
//! per backend. Each image is its own hand-off and asset: a restart, a retry or a
//! resume never makes a finished image again.

use crate::api::{ImageSetBrief, ImageSetItemView, ImageSetView};
use crate::server::AppState;
use jugg_db::sqlx;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

const MAX_ITEMS: usize = 16;
const MAX_IMAGES: i64 = 32;
/// Automatic tries per image before it's left for the owner to retry.
const AUTO_TRIES: i64 = 2;
/// How often the queue looks at an image being made.
const POLL: Duration = Duration::from_secs(3);
/// Longest the queue waits on one image before calling it failed.
const ITEM_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Sets with a queue running in this process (one runner per set).
static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn kinds() -> [&'static str; 5] {
    ["photo", "illustration", "character", "graphic", "texture"]
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(n).collect()
}

/// [`clip`] for multi-line text: new lines stay (they separate entries).
fn clip_lines(s: &str, n: usize) -> String {
    s.trim().chars().filter(|c| *c == '\n' || !c.is_control()).take(n).collect()
}

/// One list entry, checked.
pub fn clean_item(i: &ImageSetItemView, position: usize) -> Option<ImageSetItemView> {
    let subject = clip(&i.subject, 300);
    if subject.is_empty() {
        return None;
    }
    // A base kind, or one of the owner's category ids (checked when it's made).
    let slug_like = !i.kind.is_empty() && i.kind.len() <= 48 && i.kind.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let kind = if kinds().contains(&i.kind.as_str()) || slug_like { i.kind.clone() } else { "photo".into() };
    let format = if ["square", "landscape", "portrait"].contains(&i.format.as_str()) { i.format.clone() } else { "square".into() };
    Some(ImageSetItemView {
        id: i.id.clone(),
        position: position as i64,
        kind,
        purpose: clip(&i.purpose, 120),
        subject,
        format,
        quantity: i.quantity.clamp(1, 4),
        ..Default::default()
    })
}

/// The visual direction the brand already sets for imagery, in words.
pub fn direction(b: &jugg_brand::BrandStandards) -> String {
    let lead = if b.imagery.lead == "illustration" { "Custom illustration leads, photos support it" } else { "Photography leads" };
    let style = b.imagery.style_or_default().join("; ");
    let illo = if b.imagery.illustration.trim().is_empty() { String::new() } else { format!(" Illustration style: {}.", b.imagery.illustration.trim().trim_end_matches('.')) };
    format!("{lead}. {style}.{illo} Palette: {}.", ["primary", "secondary", "accent", "surface", "ink"].iter().filter_map(|s| b.color(s)).collect::<Vec<_>>().join(", "))
}

/// A first list from the brief when no AI is connected: one entry per use and subject line.
pub fn fallback_items(brief: &ImageSetBrief) -> Vec<ImageSetItemView> {
    let format_for = |use_: &str| match use_ {
        "website" => "landscape",
        "print" => "portrait",
        _ => "square",
    };
    let first_use = brief.uses.first().map(String::as_str).unwrap_or("website");
    let mut out = Vec::new();
    for line in brief.subjects.split(['\n', ';']).map(str::trim).filter(|l| !l.is_empty()) {
        if out.iter().any(|i: &ImageSetItemView| i.subject == line) {
            continue;
        }
        out.push(ImageSetItemView { kind: "photo".into(), purpose: first_use.to_string(), subject: line.to_string(), format: format_for(first_use).into(), quantity: 1, ..Default::default() });
    }
    for line in brief.graphics.split(['\n', ';']).map(str::trim).filter(|l| !l.is_empty()) {
        if out.iter().any(|i: &ImageSetItemView| i.subject == line) {
            continue;
        }
        out.push(ImageSetItemView { kind: "illustration".into(), purpose: first_use.to_string(), subject: line.to_string(), format: "square".into(), quantity: 1, ..Default::default() });
    }
    out.truncate(MAX_ITEMS);
    out
}

/// The AI's list from the brief (falls back to [`fallback_items`]).
async fn draft_items(st: &AppState, brief: &ImageSetBrief) -> Vec<ImageSetItemView> {
    let b = st.brand.read().await.clone();
    let cats = crate::style_refs::categories(&st.site).await;
    let only = match brief.category.as_deref() {
        Some(c) => crate::style_refs::category(&st.site, c).await,
        None => None,
    };
    let kinds_line = match &only {
        Some(c) => format!("Every entry is kind \"{}\" (the owner's “{}” images{}).", c.id, c.name, if c.notes.is_empty() { String::new() } else { format!(": {}", c.notes) }),
        None => format!(
            "Each entry's kind is one of the owner's image categories, by id: {}.",
            cats.iter().map(|c| if c.notes.is_empty() { format!("{} ({})", c.id, c.name) } else { format!("{} ({}: {})", c.id, c.name, c.notes) }).collect::<Vec<_>>().join("; ")
        ),
    };
    let system = "You are a brand art director planning a set of images for a small business. You reply with JSON only.";
    let prompt = format!(
        "Business: {name} ({what}).\nVisual direction: {dir}\nWhere the images will be used: {uses}\nScenes and subjects they need: {subjects}\n\
         Illustrations or graphic elements they need: {graphics}\n\n\
         Plan the set: at most {MAX_ITEMS} entries, at most {MAX_IMAGES} images in total. {kinds_line} Each entry: kind, \
         purpose (where it's used, a few words), subject (a concrete visual brief, one or two sentences, no text in the image), \
         format (square | landscape | portrait, right for the use: website heroes landscape, social square or portrait, print portrait), \
         quantity (1 to 4 variations). Cover every use they named. No em dashes.\n\
         Reply with JSON only: {{\"items\": [{{\"kind\": \"photo\", \"purpose\": \"\", \"subject\": \"\", \"format\": \"landscape\", \"quantity\": 1}}]}}",
        name = b.name,
        what = b.tagline.clone().unwrap_or_default(),
        dir = brief.direction,
        uses = brief.uses.join(", "),
        subjects = brief.subjects,
        graphics = brief.graphics,
    );
    let parsed = crate::discover::ask_ai(st, "image-set-plan", system, &prompt, 60).await.and_then(|reply| {
        let start = reply.find('{')?;
        let end = reply.rfind('}')?;
        let v: Value = serde_json::from_str(reply.get(start..=end)?).ok()?;
        let items: Vec<ImageSetItemView> = v["items"].as_array()?.iter().filter_map(|x| {
            Some(ImageSetItemView {
                kind: x["kind"].as_str()?.to_string(),
                purpose: x["purpose"].as_str().unwrap_or_default().to_string(),
                subject: x["subject"].as_str()?.to_string(),
                format: x["format"].as_str().unwrap_or("square").to_string(),
                quantity: x["quantity"].as_i64().unwrap_or(1),
                ..Default::default()
            })
        }).collect();
        (!items.is_empty()).then_some(items)
    });
    let mut items = parsed.unwrap_or_else(|| fallback_items(brief));
    // A set made from one category stays in it.
    if let Some(c) = &only {
        for i in items.iter_mut() {
            i.kind = c.id.clone();
        }
    } else {
        let known = |k: &str| cats.iter().any(|c| c.id == k) || kinds().contains(&k);
        for i in items.iter_mut().filter(|i| !known(&i.kind)) {
            i.kind = "photo".into();
        }
    }
    cap(items.iter().enumerate().filter_map(|(i, x)| clean_item(x, i)).collect())
}

/// At most MAX_ITEMS entries and MAX_IMAGES images.
fn cap(mut items: Vec<ImageSetItemView>) -> Vec<ImageSetItemView> {
    items.truncate(MAX_ITEMS);
    let mut total = 0;
    items.retain_mut(|i| {
        if total >= MAX_IMAGES {
            return false;
        }
        i.quantity = i.quantity.min(MAX_IMAGES - total);
        total += i.quantity;
        true
    });
    items
}

fn conversation(set: &str) -> String {
    format!("imageset-{set}")
}

/// Start a set from the brief: its list drafted (AI or from the brief), ready to edit.
pub async fn create(st: &AppState, user: &str, mut brief: ImageSetBrief) -> Result<ImageSetView, String> {
    brief.uses = brief.uses.iter().map(|u| clip(u, 40)).filter(|u| !u.is_empty()).take(8).collect();
    brief.subjects = clip_lines(&brief.subjects, 1200);
    brief.graphics = clip_lines(&brief.graphics, 800);
    brief.direction = clip_lines(&brief.direction, 800);
    if brief.uses.is_empty() {
        return Err("Say where the images will be used (website, social, print…).".into());
    }
    if brief.subjects.is_empty() && brief.graphics.is_empty() {
        return Err("Describe the scenes, subjects or graphics you need.".into());
    }
    if brief.direction.is_empty() {
        brief.direction = direction(&st.brand.read().await.clone());
    }
    let items = draft_items(st, &brief).await;
    let id = jugg_core::new_id();
    let now = jugg_core::now_unix();
    let title = format!("Image set · {}", brief.uses.join(", "));
    // The set's chat conversation owns its hand-offs (and who made them).
    let title_enc = jugg_crypto::seal(&st.ring, title.as_bytes(), format!("conversations:title:{}", conversation(&id)).as_bytes()).map_err(|e| e.to_string())?;
    let mut tx = st.pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO conversations (id, title_enc, user_id, created_at, updated_at) VALUES (?,?,?,?,?)")
        .bind(conversation(&id))
        .bind(title_enc)
        .bind(user)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO image_sets (id, user_id, title, brief_json, status, created_at, updated_at) VALUES (?,?,?,?,'draft',?,?)")
        .bind(&id)
        .bind(user)
        .bind(&title)
        .bind(serde_json::to_string(&brief).map_err(|e| e.to_string())?)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    write_items(st, &id, &items).await?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "image_set.created", &json!({ "id": id, "items": items.len() })).await;
    get(st, user, &id).await
}

async fn write_items(st: &AppState, set: &str, items: &[ImageSetItemView]) -> Result<(), String> {
    let mut tx = st.pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM image_set_items WHERE set_id = ? AND status = 'planned'").bind(set).execute(&mut *tx).await.map_err(|e| e.to_string())?;
    for (i, item) in items.iter().enumerate() {
        sqlx::query("INSERT INTO image_set_items (id, set_id, position, kind, purpose, subject, format, quantity, status, updated_at) VALUES (?,?,?,?,?,?,?,?,'planned',?)")
            .bind(jugg_core::new_id())
            .bind(set)
            .bind(i as i64)
            .bind(&item.kind)
            .bind(&item.purpose)
            .bind(&item.subject)
            .bind(&item.format)
            .bind(item.quantity)
            .bind(jugg_core::now_unix())
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())
}

async fn owned(st: &AppState, user: &str, set: &str) -> Result<String, String> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM image_sets WHERE id = ? AND user_id = ?").bind(set).bind(user).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
    status.ok_or_else(|| "That image set no longer exists.".into())
}

/// Replace the list (only before it's approved).
pub async fn save_items(st: &AppState, user: &str, set: &str, items: Vec<ImageSetItemView>) -> Result<ImageSetView, String> {
    if owned(st, user, set).await? != "draft" {
        return Err("This list is approved and being made; retry or add single images instead.".into());
    }
    let items = cap(items.iter().enumerate().filter_map(|(i, x)| clean_item(x, i)).collect());
    if items.is_empty() {
        return Err("Keep at least one image on the list.".into());
    }
    write_items(st, set, &items).await?;
    get(st, user, set).await
}

/// The owner approved the list: queue everything and start making.
pub async fn approve(st: &AppState, user: &str, set: &str) -> Result<ImageSetView, String> {
    if owned(st, user, set).await? != "draft" {
        return Err("This list was already approved.".into());
    }
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM image_set_items WHERE set_id = ?").bind(set).fetch_one(&st.pool).await.map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("The list is empty.".into());
    }
    let now = jugg_core::now_unix();
    sqlx::query("UPDATE image_set_items SET status = 'queued', updated_at = ? WHERE set_id = ? AND status = 'planned'").bind(now).bind(set).execute(&st.pool).await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE image_sets SET status = 'running', note = NULL, updated_at = ? WHERE id = ?").bind(now).bind(set).execute(&st.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "image_set.approved", &json!({ "id": set, "items": n })).await;
    spawn_runner(st, set);
    get(st, user, set).await
}

/// Make (or remake) one entry on its own: the images it already has are kept and
/// only the missing ones are made; a finished entry gets one more variation.
pub async fn generate_item(st: &AppState, user: &str, item: &str) -> Result<ImageSetView, String> {
    let row: Option<(String, String, i64, String)> = sqlx::query_as("SELECT i.set_id, i.status, i.quantity, i.made_json FROM image_set_items i JOIN image_sets s ON s.id = i.set_id WHERE i.id = ? AND s.user_id = ?")
        .bind(item)
        .bind(user)
        .fetch_optional(&st.pool)
        .await
        .map_err(|e| e.to_string())?;
    let (set, status, quantity, made) = row.ok_or("That image is no longer on the list.")?;
    if status == "making" || status == "queued" {
        return Err("That one is already on its way.".into());
    }
    let done = done_count(&made);
    // A finished entry: one more variation (up to 4); otherwise make the missing ones.
    let quantity = if status == "done" { (done + 1).min(4).max(quantity) } else { quantity };
    if status == "done" && done >= 4 {
        return Err("That entry already has four images.".into());
    }
    let now = jugg_core::now_unix();
    sqlx::query("UPDATE image_set_items SET status = 'queued', quantity = ?, attempts = 0, note = NULL, updated_at = ? WHERE id = ?").bind(quantity).bind(now).bind(item).execute(&st.pool).await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE image_sets SET status = 'running', note = NULL, resume_at = NULL, updated_at = ? WHERE id = ? AND status != 'draft'").bind(now).bind(&set).execute(&st.pool).await.map_err(|e| e.to_string())?;
    spawn_runner(st, &set);
    get(st, user, &set).await
}

/// Pause (the image being made finishes) or resume the queue.
pub async fn set_paused(st: &AppState, user: &str, set: &str, pause: bool) -> Result<ImageSetView, String> {
    let status = owned(st, user, set).await?;
    let now = jugg_core::now_unix();
    if pause && status == "running" {
        sqlx::query("UPDATE image_sets SET status = 'paused', note = 'Paused by you. The image being made finishes; the rest wait.', updated_at = ? WHERE id = ?").bind(now).bind(set).execute(&st.pool).await.map_err(|e| e.to_string())?;
    } else if !pause && status == "paused" {
        sqlx::query("UPDATE image_sets SET status = 'running', note = NULL, resume_at = NULL, updated_at = ? WHERE id = ?").bind(now).bind(set).execute(&st.pool).await.map_err(|e| e.to_string())?;
        spawn_runner(st, set);
    }
    get(st, user, set).await
}

fn done_count(made: &str) -> i64 {
    serde_json::from_str::<Vec<Value>>(made).unwrap_or_default().iter().filter(|m| m["asset"].is_string()).count() as i64
}

/// After a restart: images that were being made are checked (finished ones are
/// kept, unfinished ones queued again) and running sets carry on.
pub async fn resume_all(st: &AppState) {
    let making: Vec<(String, String)> = sqlx::query_as("SELECT id, made_json FROM image_set_items WHERE status = 'making'").fetch_all(&st.pool).await.unwrap_or_default();
    for (id, made) in making {
        let made = refresh_made(st, &made).await;
        let _ = sqlx::query("UPDATE image_set_items SET status = 'queued', made_json = ?, updated_at = ? WHERE id = ?").bind(made).bind(jugg_core::now_unix()).bind(&id).execute(&st.pool).await;
    }
    // Hand-offs the old process was making will never finish: back to waiting.
    let _ = sqlx::query("UPDATE image_handoffs SET status = 'waiting', note = 'Interrupted by a restart' WHERE status = 'making' AND conversation_id LIKE 'imageset-%'").execute(&st.pool).await;
    let sets: Vec<String> = sqlx::query_scalar("SELECT id FROM image_sets WHERE status = 'running' OR (status = 'paused' AND resume_at IS NOT NULL)").fetch_all(&st.pool).await.unwrap_or_default();
    for set in sets {
        spawn_runner(st, &set);
    }
}

/// Each made entry's assets, read from its hand-offs.
async fn refresh_made(st: &AppState, made: &str) -> String {
    let mut list: Vec<Value> = serde_json::from_str(made).unwrap_or_default();
    for m in list.iter_mut() {
        if m["asset"].is_string() {
            continue;
        }
        let Some(h) = m["handoff"].as_str() else { continue };
        let asset: Option<String> = sqlx::query_scalar("SELECT asset_id FROM image_handoffs WHERE id = ? AND status = 'done'").bind(h).fetch_optional(&st.pool).await.ok().flatten().flatten();
        if let Some(a) = asset {
            m["asset"] = json!(a);
        }
    }
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
}

pub fn spawn_runner(st: &AppState, set: &str) {
    {
        let Ok(mut g) = RUNNING.lock() else { return };
        let running = g.get_or_insert_with(HashSet::new);
        if !running.insert(set.to_string()) {
            return;
        }
    }
    let (st, set) = (st.clone(), set.to_string());
    tokio::spawn(async move {
        run(&st, &set).await;
        if let Ok(mut g) = RUNNING.lock() {
            if let Some(r) = g.as_mut() {
                r.remove(&set);
            }
        }
    });
}

/// The queue: one image at a time until nothing is queued, the owner pauses, or
/// the engine asks to wait.
async fn run(st: &AppState, set: &str) {
    loop {
        let (status, resume_at): (String, Option<i64>) = match sqlx::query_as("SELECT status, resume_at FROM image_sets WHERE id = ?").bind(set).fetch_optional(&st.pool).await {
            Ok(Some(r)) => r,
            _ => return,
        };
        let now = jugg_core::now_unix();
        match (status.as_str(), resume_at) {
            ("paused", Some(at)) if at <= now => {
                let _ = sqlx::query("UPDATE image_sets SET status = 'running', note = NULL, resume_at = NULL, updated_at = ? WHERE id = ?").bind(now).bind(set).execute(&st.pool).await;
            }
            ("paused", Some(at)) => {
                // The engine said when: wait for it (re-checking, so a manual resume isn't missed).
                tokio::time::sleep(Duration::from_secs((at - now).clamp(5, 300) as u64)).await;
                continue;
            }
            ("running", _) => {}
            _ => return,
        }
        let next: Option<(String, String, String, String, String, i64, i64, String)> = sqlx::query_as(
            "SELECT id, kind, purpose, subject, format, quantity, attempts, made_json FROM image_set_items WHERE set_id = ? AND status = 'queued' ORDER BY position LIMIT 1",
        )
        .bind(set)
        .fetch_optional(&st.pool)
        .await
        .ok()
        .flatten();
        let Some((item, kind, purpose, subject, format, quantity, attempts, made)) = next else {
            let _ = sqlx::query("UPDATE image_sets SET status = 'done', note = NULL, updated_at = ? WHERE id = ? AND status = 'running'").bind(jugg_core::now_unix()).bind(set).execute(&st.pool).await;
            return;
        };
        let made = refresh_made(st, &made).await;
        if done_count(&made) >= quantity {
            let _ = sqlx::query("UPDATE image_set_items SET status = 'done', made_json = ?, updated_at = ? WHERE id = ?").bind(&made).bind(jugg_core::now_unix()).bind(&item).execute(&st.pool).await;
            continue;
        }
        // The item's category (an owner's category id, or a base kind for older sets).
        let cat = match crate::style_refs::resolve(&st.site, Some(&kind), &kind).await {
            Some(c) => Some(c),
            None => crate::style_refs::resolve(&st.site, None, &kind).await,
        };
        let role = cat.as_ref().map(|c| c.id.clone());
        // No batches before the style is set: the first image of a category with no
        // style reference is made alone, and the set waits until the owner approves
        // it (it then becomes the reference and the rest follow it). The wait
        // re-checks every minute, so the set carries on by itself.
        if let Some(c) = &cat {
            if crate::style_refs::missing(&st.site, &[c.id.as_str()]).await.contains(&c.id) {
                if let Some(t) = crate::style_refs::pending_first(&st.site, &c.id).await {
                    pause(st, set, &format!("Approve “{t}” in Assets: it sets the style for the “{}” images. This set carries on by itself after that.", c.name), Some(jugg_core::now_unix() + 60)).await;
                    continue;
                }
            }
        }
        // The engine and its wait signals: never push past a cooldown.
        let Some(engine) = crate::images::auto_engine(st).await else {
            pause(st, set, "Connect image generation in Settings (Codex or an API key), then resume.", None).await;
            return;
        };
        if let Some((until, reason)) = crate::images::cooldown_for(&st.site, engine).await {
            pause(st, set, &format!("Waiting for the image engine: {reason}. It resumes by itself."), Some(until)).await;
            continue;
        }
        let b = st.brand.read().await.clone();
        let brief = format!("{subject} (for {purpose})");
        let look = cat.as_ref().map(|c| c.kind()).unwrap_or_else(|| jugg_brand::ImageKind::parse(&kind));
        let mut prompt = b.image_prompt(look, jugg_brand::Aspect::parse(&format), &brief);
        if let Some(c) = &cat {
            prompt = format!("{prompt} {}", c.prompt_note());
        }
        let library = if look == jugg_brand::ImageKind::Texture { "texture" } else { "image" };
        let title: String = subject.chars().take(60).collect();
        let handoff = match crate::images::create_handoff_styled(&st.site, &conversation(set), &prompt, library, &format, &title, role.as_deref(), &[]).await {
            Ok(h) => h,
            Err(e) => {
                fail_item(st, &item, attempts, &e).await;
                continue;
            }
        };
        let mut list: Vec<Value> = serde_json::from_str(&made).unwrap_or_default();
        list.push(json!({ "handoff": handoff, "asset": null }));
        let _ = sqlx::query("UPDATE image_set_items SET status = 'making', made_json = ?, updated_at = ? WHERE id = ?")
            .bind(serde_json::to_string(&list).unwrap_or_default())
            .bind(jugg_core::now_unix())
            .bind(&item)
            .execute(&st.pool)
            .await;
        if let Err(e) = crate::images::start_auto(st, &handoff).await {
            fail_item(st, &item, attempts, &e).await;
            continue;
        }
        // Wait for this one image (serial by default: the next isn't submitted until it's done).
        let started = std::time::Instant::now();
        let outcome = loop {
            tokio::time::sleep(POLL).await;
            let row: Option<(String, Option<String>, Option<String>)> =
                sqlx::query_as("SELECT status, asset_id, note FROM image_handoffs WHERE id = ?").bind(&handoff).fetch_optional(&st.pool).await.ok().flatten();
            match row {
                Some((s, Some(_), _)) if s == "done" => break Ok(()),
                Some((s, _, note)) if s == "waiting" => break Err(note.unwrap_or_else(|| "the engine didn't make it".into())),
                None => break Err("the request disappeared".into()),
                _ if started.elapsed() > ITEM_TIMEOUT => break Err("it took too long".into()),
                _ => {}
            }
        };
        let made = refresh_made(st, &serde_json::to_string(&list).unwrap_or_default()).await;
        let _ = sqlx::query("UPDATE image_set_items SET made_json = ?, updated_at = ? WHERE id = ?").bind(&made).bind(jugg_core::now_unix()).bind(&item).execute(&st.pool).await;
        match outcome {
            Ok(()) => {
                let status = if done_count(&made) >= quantity { "done" } else { "queued" };
                let _ = sqlx::query("UPDATE image_set_items SET status = ?, attempts = 0, note = NULL, updated_at = ? WHERE id = ?").bind(status).bind(jugg_core::now_unix()).bind(&item).execute(&st.pool).await;
            }
            Err(e) => {
                // An unmade request isn't left waiting in the owner's list.
                let _ = sqlx::query("UPDATE image_handoffs SET status = 'cancelled' WHERE id = ? AND status = 'waiting'").bind(&handoff).execute(&st.pool).await;
                fail_item(st, &item, attempts, &e).await;
            }
        }
    }
}

async fn pause(st: &AppState, set: &str, why: &str, until: Option<i64>) {
    let _ = sqlx::query("UPDATE image_sets SET status = 'paused', note = ?, resume_at = ?, updated_at = ? WHERE id = ? AND status = 'running'")
        .bind(why)
        .bind(until)
        .bind(jugg_core::now_unix())
        .bind(set)
        .execute(&st.pool)
        .await;
}

/// One more automatic try, or leave it failed for the owner to retry.
async fn fail_item(st: &AppState, item: &str, attempts: i64, why: &str) {
    let tries = attempts + 1;
    let status = if tries < AUTO_TRIES { "queued" } else { "failed" };
    let note: String = format!("Not made: {why}").chars().take(300).collect();
    let _ = sqlx::query("UPDATE image_set_items SET status = ?, attempts = ?, note = ?, updated_at = ? WHERE id = ?")
        .bind(status)
        .bind(tries)
        .bind(note)
        .bind(jugg_core::now_unix())
        .bind(item)
        .execute(&st.pool)
        .await;
}

pub async fn get(st: &AppState, user: &str, set: &str) -> Result<ImageSetView, String> {
    let row: Option<(String, String, String, Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT title, brief_json, status, note, resume_at FROM image_sets WHERE id = ? AND user_id = ?").bind(set).bind(user).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
    let (title, brief, status, note, resume_at) = row.ok_or("That image set no longer exists.")?;
    let rows: Vec<(String, i64, String, String, String, String, i64, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, position, kind, purpose, subject, format, quantity, status, note, made_json FROM image_set_items WHERE set_id = ? ORDER BY position",
    )
    .bind(set)
    .fetch_all(&st.pool)
    .await
    .map_err(|e| e.to_string())?;
    let items = rows
        .into_iter()
        .map(|(id, position, kind, purpose, subject, format, quantity, status, note, made)| {
            let assets: Vec<String> = serde_json::from_str::<Vec<Value>>(&made).unwrap_or_default().iter().filter_map(|m| m["asset"].as_str().map(str::to_string)).collect();
            ImageSetItemView { id, position, kind, purpose, subject, format, quantity, status, note: note.unwrap_or_default(), assets }
        })
        .collect();
    Ok(ImageSetView { id: set.to_string(), title, status, note: note.unwrap_or_default(), resume_at, brief: serde_json::from_str(&brief).unwrap_or_default(), items })
}

pub async fn list(st: &AppState, user: &str) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT id, title, status FROM image_sets WHERE user_id = ? ORDER BY created_at DESC LIMIT 30").bind(user).fetch_all(&st.pool).await.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_cleaned_and_capped() {
        let brief = ImageSetBrief { uses: vec!["website".into()], subjects: "the crock on a counter\nhands packing jars; the market stall".into(), graphics: "a dill sprig pattern".into(), direction: String::new(), category: None };
        let items = fallback_items(&brief);
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].format, "landscape");
        assert_eq!(items[3].kind, "illustration");
        let bad = ImageSetItemView { kind: "Holo gram!".into(), format: "round".into(), subject: "  x ".into(), quantity: 9, ..Default::default() };
        let c = clean_item(&bad, 0).unwrap();
        assert_eq!((c.kind.as_str(), c.format.as_str(), c.quantity, c.subject.as_str()), ("photo", "square", 4, "x"));
        let custom = ImageSetItemView { kind: "menu-dishes".into(), subject: "soup".into(), ..Default::default() };
        assert_eq!(clean_item(&custom, 0).unwrap().kind, "menu-dishes", "an owner's category id is kept");
        assert!(clean_item(&ImageSetItemView::default(), 0).is_none(), "an entry needs a subject");
        let many: Vec<ImageSetItemView> = (0..30).map(|i| ImageSetItemView { subject: format!("s{i}"), quantity: 4, ..Default::default() }).collect();
        let capped = cap(many);
        assert!(capped.len() <= MAX_ITEMS && capped.iter().map(|i| i.quantity).sum::<i64>() <= MAX_IMAGES);
        assert_eq!(done_count(r#"[{"handoff":"a","asset":"x"},{"handoff":"b","asset":null}]"#), 1);
    }
}
