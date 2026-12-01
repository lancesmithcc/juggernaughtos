//! Brand discovery, server side: write the tailored interview questions, store the
//! answers, write the strategy brief, render the five directions (vector logos
//! straight away, AI-drawn marks on request), take feedback for the next round, and
//! turn the chosen direction into the brand and its logo kit.

use crate::api::{BriefView, DirectionView, DiscoveryView, MarkView, RefView, StepView, SwatchView};
use crate::server::AppState;
use jugg_brand::discovery::{self, Answers, Direction, Feedback, Nudge, Step};
use jugg_brand::BrandStandards;
use jugg_core::AssetKind;
use jugg_print::logo::{Concept, LogoKit};
use jugg_db::sqlx;
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Row = (String, String, i64, String, String, String, Option<String>);

/// How long the owner waits for the AI before we carry on without it.
const QUESTIONS_SECS: u64 = 45;
const BRIEF_SECS: u64 = 50;
/// Competitor research runs while the owner answers the interview.
const RESEARCH_SECS: u64 = 150;
/// How long the directions wait for research that's still running.
const RESEARCH_WAIT_SECS: u64 = 45;

/// Which kind of AI mark the owner is looking at: "icon" or "full".
async fn mark_mode(st: &AppState, id: &str) -> String {
    sqlx::query_scalar("SELECT mark_mode FROM brand_discoveries WHERE id = ?").bind(id).fetch_optional(&st.pool).await.ok().flatten().unwrap_or_else(|| "icon".into())
}

/// One tool-free question to the connected AI. `None` when there's no AI, it
/// fails, or it's too slow: discovery always has a way forward without it.
pub(crate) async fn ask_ai(st: &AppState, job: &str, system: &str, prompt: &str, secs: u64) -> Option<String> {
    ask(st, job, system, prompt, secs, false, &[]).await
}

/// [`ask_ai`] with pictures for the model to look at (image 1, image 2, … in order).
pub(crate) async fn ask_ai_seeing(st: &AppState, job: &str, system: &str, prompt: &str, images: &[std::path::PathBuf], secs: u64) -> Option<String> {
    ask(st, job, system, prompt, secs, false, images).await
}

/// [`ask_ai`], optionally letting the model search the web (research only).
async fn ask(st: &AppState, job: &str, system: &str, prompt: &str, secs: u64, web: bool, images: &[std::path::PathBuf]) -> Option<String> {
    let provider = st.provider().await;
    if provider.kind() == jugg_ai::ProviderKind::Offline {
        return None;
    }
    let dir = st.cfg.data_dir.join("jobs").join(job);
    std::fs::create_dir_all(&dir).ok()?;
    let sandbox = match crate::server::cli_sandbox(&st.cfg, &dir) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(job, error = %e, "AI call refused");
            return None;
        }
    };
    let req = jugg_ai::Completion { system, prompt, cwd: &dir, sandbox: sandbox.as_ref(), web, images };
    let started = std::time::Instant::now();
    let out = match tokio::time::timeout(std::time::Duration::from_secs(secs), provider.complete(req)).await {
        Ok(Ok(t)) => Some(t),
        Ok(Err(e)) => {
            tracing::warn!(job, error = %e, "discovery: AI call failed");
            None
        }
        Err(_) => {
            tracing::warn!(job, secs, "discovery: AI call timed out");
            None
        }
    };
    tracing::info!(job, ms = started.elapsed().as_millis() as u64, ok = out.is_some(), "discovery: AI call");
    out
}

/// A question, as the browser shows it.
pub fn step_view(s: Step) -> StepView {
    match s {
        Step::Lever { id, ask, left, left_hint, right, right_hint, left_icon, right_icon, why, .. } => {
            StepView { kind: "lever".into(), id, ask, left, left_hint, right, right_hint, left_icon, right_icon, why, ..Default::default() }
        }
        Step::Pick { id, ask, options, why } => {
            StepView { kind: "pick".into(), id, ask, why, options: options.into_iter().map(|o| (o.key, o.label, o.hint, o.icon)).collect(), ..Default::default() }
        }
        Step::Text { id, ask, hint, placeholder, chips, why } => StepView { kind: "text".into(), id, ask, hint, placeholder, chips, why, ..Default::default() },
    }
}

/// After the opening questions: write the rest of the interview for this business.
/// Returns (discovery id, the remaining questions, "ai" | "standard").
pub async fn questions(st: &AppState, user: &str, seed: Answers) -> Result<(String, Vec<StepView>, String), String> {
    let ans = seed.sanitized_for(&discovery::seed_steps());
    if ans.name.is_empty() {
        return Err("Tell us the business name first.".into());
    }
    let id = jugg_core::new_id();
    let (system, prompt) = discovery::questions_prompt(&ans);
    let tailored = match ask_ai(st, &format!("discovery-{id}"), &system, &prompt, QUESTIONS_SECS).await {
        Some(reply) => discovery::parse_questions(&reply),
        None => vec![],
    };
    let source = if tailored.is_empty() { "standard" } else { "ai" };
    let rest = if tailored.is_empty() { discovery::standard_steps() } else { tailored };
    let mut all = discovery::seed_steps();
    all.extend(rest.iter().cloned());
    let now = jugg_core::now_unix();
    // One unfinished interview per owner: a restart replaces the last one.
    let _ = sqlx::query("DELETE FROM brand_discoveries WHERE user_id = ? AND status = 'interview'").bind(user).execute(&st.pool).await;
    sqlx::query(
        "INSERT INTO brand_discoveries (id, user_id, answers_json, round, directions_json, steps_json, questions_source, status, research_json, created_at, updated_at) \
         VALUES (?,?,?,0,'[]',?,?,'interview',?,?,?)",
    )
    .bind(&id)
    .bind(user)
    .bind(serde_json::to_string(&ans).map_err(|e| e.to_string())?)
    .bind(serde_json::to_string(&all).map_err(|e| e.to_string())?)
    .bind(source)
    .bind(if source == "ai" { "running" } else { "none" })
    .bind(now)
    .bind(now)
    .execute(&st.pool)
    .await
    .map_err(|e| e.to_string())?;
    // While the owner answers, look into the competition (the same AI, allowed to search).
    if source == "ai" {
        let (st2, id2) = (st.clone(), id.clone());
        tokio::spawn(async move { research(&st2, &id2, &ans).await });
    }
    Ok((id, rest.into_iter().map(step_view).collect(), source.into()))
}

/// Research the competition and store what was found ('none' when nothing was).
async fn research(st: &AppState, id: &str, ans: &Answers) {
    let (system, prompt) = discovery::research_prompt(ans);
    let found = ask(st, &format!("discovery-{id}-research"), &system, &prompt, RESEARCH_SECS, true, &[]).await.and_then(|r| discovery::parse_research(&r));
    let json = found.as_ref().and_then(|r| serde_json::to_string(r).ok()).unwrap_or_else(|| "none".into());
    tracing::info!(discovery = %id, competitors = found.as_ref().map(|r| r.competitors.len()).unwrap_or(0), "discovery: research done");
    let _ = sqlx::query("UPDATE brand_discoveries SET research_json = ? WHERE id = ?").bind(json).bind(id).execute(&st.pool).await;
}

/// The research for an interview, waiting a little if it's still running.
async fn research_for(st: &AppState, id: &str) -> Option<discovery::Research> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(RESEARCH_WAIT_SECS);
    loop {
        let v: Option<String> = sqlx::query_scalar("SELECT research_json FROM brand_discoveries WHERE id = ?").bind(id).fetch_optional(&st.pool).await.ok().flatten().flatten();
        match v.as_deref() {
            Some("running") if std::time::Instant::now() < deadline => tokio::time::sleep(std::time::Duration::from_millis(800)).await,
            Some(j) => return serde_json::from_str(j).ok(),
            None => return None,
        }
    }
}

fn data_url(svg: &str) -> String {
    use base64::Engine;
    format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg.as_bytes()))
}

/// The brand as this direction would make it (for previews and for adoption).
fn brand_for(base: &BrandStandards, d: &Direction, ans: &Answers) -> BrandStandards {
    let mut b = base.clone();
    discovery::apply(d, ans, &mut b);
    b
}

/// Primary lockup, reversed lockup, icon and type sample for each direction. Blocking.
fn render(base: &BrandStandards, ans: &Answers, ds: &[Direction]) -> BTreeMap<String, Value> {
    ds.iter()
        .map(|d| {
            let b = brand_for(base, d, ans);
            let concept = crate::studio::parse_concept(&d.concept).unwrap_or(Concept::Monogram);
            let kit = LogoKit::from_concept(&b, concept);
            let sample = jugg_print::logo::type_sample(&b, &b.name).ok();
            let v = match kit {
                Ok(k) => json!({ "logo": data_url(&k.primary), "reversed": data_url(&k.reversed), "icon": data_url(&k.icon), "sample": sample.as_deref().map(data_url) }),
                Err(e) => {
                    tracing::warn!(direction = %d.id, error = %e, "direction preview failed");
                    json!({ "sample": sample.as_deref().map(data_url) })
                }
            };
            (d.id.clone(), v)
        })
        .collect()
}

/// Make sure every direction's fonts are on disk (downloaded once, cached).
async fn fetch_fonts(st: &AppState, base: &BrandStandards, ans: &Answers, ds: &[Direction]) {
    for d in ds {
        let _ = st.site.fonts(&brand_for(base, d, ans)).await;
    }
}

// ------------------------------------------------------------------ design references

/// The discovery's references, oldest first, with each file's path.
pub async fn refs(st: &AppState, discovery: &str) -> Vec<(RefView, std::path::PathBuf)> {
    let rows: Vec<(String, String, String, String)> =
        sqlx::query_as("SELECT id, file, note, colours_json FROM discovery_refs WHERE discovery_id = ? ORDER BY created_at, id").bind(discovery).fetch_all(&st.pool).await.unwrap_or_default();
    rows.into_iter()
        .filter(|(_, file, _, _)| !file.contains('/') && !file.contains(".."))
        .map(|(id, file, note, colours)| {
            let path = refs_dir(st).join(&file);
            (RefView { url: format!("/files/discovery-ref/{id}"), id, note, colours: serde_json::from_str(&colours).unwrap_or_default() }, path)
        })
        .collect()
}

fn refs_dir(st: &AppState) -> std::path::PathBuf {
    st.cfg.data_dir.join("discovery-refs")
}

/// The reference images to show a drawing engine, for an image request made for a
/// discovery ("discovery-<id>-r<round>").
pub async fn ref_files_for(st: &AppState, conversation: &str) -> Vec<std::path::PathBuf> {
    let Some(id) = conversation.strip_prefix("discovery-").and_then(|r| r.rsplit_once("-r")).map(|(id, _)| id.to_string()) else { return vec![] };
    refs(st, &id).await.into_iter().map(|(_, p)| p).filter(|p| p.exists()).collect()
}

/// Main colours of an image: up to three saturated colours that cover a real share
/// of it, most prominent first (neutrals don't steer a palette, so they're skipped).
pub fn main_colours(png: &[u8]) -> Vec<String> {
    let Ok(img) = image::load_from_memory(png) else { return vec![] };
    let small = img.thumbnail(64, 64).to_rgb8();
    let total = (small.width() * small.height()) as f32;
    // Buckets: 24 hues x 3 lightness bands; each keeps a running sum to average.
    let mut buckets: BTreeMap<(u32, u32), (f32, [f32; 3])> = BTreeMap::new();
    for px in small.pixels() {
        let [r, g, b] = px.0.map(|c| c as f32 / 255.0);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let l = (mx + mn) / 2.0;
        let d = mx - mn;
        let s = if d < 1e-6 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6) };
        if s < 0.25 || !(0.12..=0.9).contains(&l) {
            continue;
        }
        let h = if mx == r { 60.0 * ((g - b) / d).rem_euclid(6.0) } else if mx == g { 60.0 * ((b - r) / d + 2.0) } else { 60.0 * ((r - g) / d + 4.0) };
        let e = buckets.entry(((h / 15.0) as u32 % 24, ((l * 3.0) as u32).min(2))).or_insert((0.0, [0.0; 3]));
        e.0 += 1.0;
        e.1[0] += px.0[0] as f32;
        e.1[1] += px.0[1] as f32;
        e.1[2] += px.0[2] as f32;
    }
    let mut ranked: Vec<(f32, [f32; 3], u32)> = buckets.into_iter().filter(|(_, (n, _))| *n / total >= 0.03).map(|((h, _), (n, sum))| (n, sum.map(|v| v / n), h)).collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<(u32, String)> = Vec::new();
    for (_, avg, h) in ranked {
        // One colour per neighbourhood of the wheel (buckets are 15° wide).
        if out.iter().any(|(h2, _)| (h as i32 - *h2 as i32).rem_euclid(24).min((*h2 as i32 - h as i32).rem_euclid(24)) < 2) {
            continue;
        }
        out.push((h, format!("#{:02x}{:02x}{:02x}", avg[0] as u8, avg[1] as u8, avg[2] as u8)));
        if out.len() == 3 {
            break;
        }
    }
    out.into_iter().map(|(_, c)| c).collect()
}

/// Store a reference image for a discovery the owner is in the middle of.
pub async fn add_ref(st: &AppState, user: &str, discovery: &str, bytes: &[u8]) -> Result<RefView, String> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM brand_discoveries WHERE id = ? AND user_id = ?").bind(discovery).bind(user).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
    match status.as_deref() {
        Some("interview") | Some("open") => {}
        Some(_) => return Err("This brand discovery is already finished.".into()),
        None => return Err("This brand discovery no longer exists.".into()),
    }
    let have: i64 = sqlx::query_scalar("SELECT count(*) FROM discovery_refs WHERE discovery_id = ?").bind(discovery).fetch_one(&st.pool).await.map_err(|e| e.to_string())?;
    if have as usize >= discovery::MAX_REFS {
        return Err(format!("Up to {} references; remove one to add another.", discovery::MAX_REFS));
    }
    if bytes.len() > crate::images::MAX_UPLOAD_BYTES {
        return Err("That file is too big (25 MB at most).".into());
    }
    let raw = bytes.to_vec();
    let (png, colours) = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, Vec<String>), String> {
        // Re-encoded (drops metadata) and kept at a sensible size.
        let clean = crate::images::clean_image(&raw)?;
        let img = image::load_from_memory(&clean).map_err(|e| e.to_string())?;
        let img = if img.width().max(img.height()) > 1600 { img.thumbnail(1600, 1600) } else { img };
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        let colours = main_colours(&out);
        Ok((out, colours))
    })
    .await
    .map_err(|e| e.to_string())??;
    let id = jugg_core::new_id();
    let dir = refs_dir(st);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = format!("{id}.png");
    std::fs::write(dir.join(&file), &png).map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO discovery_refs (id, discovery_id, user_id, file, colours_json, created_at) VALUES (?,?,?,?,?,?)")
        .bind(&id)
        .bind(discovery)
        .bind(user)
        .bind(&file)
        .bind(serde_json::to_string(&colours).unwrap_or_else(|_| "[]".into()))
        .bind(jugg_core::now_unix())
        .execute(&st.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "brand.discovery_reference_added", &json!({ "discovery": discovery, "reference": id })).await;
    Ok(RefView { url: format!("/files/discovery-ref/{id}"), id, note: String::new(), colours })
}

pub async fn remove_ref(st: &AppState, user: &str, id: &str) -> Result<(), String> {
    let file: Option<String> = sqlx::query_scalar("SELECT file FROM discovery_refs WHERE id = ? AND user_id = ?").bind(id).bind(user).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?;
    let file = file.ok_or("That reference is already gone.")?;
    sqlx::query("DELETE FROM discovery_refs WHERE id = ? AND user_id = ?").bind(id).bind(user).execute(&st.pool).await.map_err(|e| e.to_string())?;
    if !file.contains('/') && !file.contains("..") {
        let _ = std::fs::remove_file(refs_dir(st).join(file));
    }
    Ok(())
}

/// POST /files/discovery-ref/{discovery id}: one reference image (raw body).
pub async fn upload_ref(
    axum::extract::State(st): axum::extract::State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(user) = crate::server::session_user(&st, &headers).await else {
        return (axum::http::StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": "Sign in first." }))).into_response();
    };
    match add_ref(&st, &user, &id, &body).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(json!({ "error": e }))).into_response(),
    }
}

/// GET /files/discovery-ref/{id}: the owner's own reference image.
pub async fn serve_ref(axum::extract::State(st): axum::extract::State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, headers: axum::http::HeaderMap) -> axum::response::Response {
    use axum::http::{header, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    let Some(user) = crate::server::session_user(&st, &headers).await else { return StatusCode::UNAUTHORIZED.into_response() };
    let file: Option<String> = sqlx::query_scalar("SELECT file FROM discovery_refs WHERE id = ? AND user_id = ?").bind(&id).bind(&user).fetch_optional(&st.pool).await.ok().flatten();
    let Some(file) = file.filter(|f| !f.contains('/') && !f.contains("..")) else { return StatusCode::NOT_FOUND.into_response() };
    let Ok(bytes) = std::fs::read(refs_dir(&st).join(file)) else { return StatusCode::NOT_FOUND.into_response() };
    let mut res = bytes.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    res
}

async fn load(st: &AppState, user: &str, id: &str) -> Result<Row, String> {
    sqlx::query_as("SELECT id, answers_json, round, directions_json, previews_json, status, chosen FROM brand_discoveries WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user)
        .fetch_optional(&st.pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "This brand discovery no longer exists.".to_string())
}

/// Finish the interview: write the brief, then the first five directions.
/// `interview` is the id from [`questions`]; without one, the standard questions apply.
pub async fn start(st: &AppState, user: &str, interview: Option<String>, answers: Answers) -> Result<DiscoveryView, String> {
    let asked: Option<(String, String)> = match &interview {
        Some(iid) => Some(
            sqlx::query_as("SELECT steps_json, questions_source FROM brand_discoveries WHERE id = ? AND user_id = ? AND status = 'interview'")
                .bind(iid)
                .bind(user)
                .fetch_optional(&st.pool)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("This interview has expired. Start again from the top.")?,
        ),
        None => None,
    };
    let (steps, source) = match &asked {
        Some((json, src)) => (serde_json::from_str::<Vec<Step>>(json).map_err(|e| e.to_string())?, src.as_str()),
        None => (discovery::steps(), "standard"),
    };
    let mut ans = answers.sanitized_for(&steps);
    if ans.name.is_empty() {
        return Err("Tell us the business name first.".into());
    }
    let id = interview.unwrap_or_else(jugg_core::new_id);
    // References: only the ones stored for this discovery, colours from the images.
    let stored = refs(st, &id).await;
    let notes: BTreeMap<String, String> = ans.refs.iter().map(|r| (r.id.clone(), r.note.clone())).collect();
    ans.refs = stored
        .iter()
        .map(|(r, _)| discovery::Reference { id: r.id.clone(), note: notes.get(&r.id).cloned().unwrap_or_default(), colours: r.colours.clone() })
        .collect();
    for r in &ans.refs {
        let _ = sqlx::query("UPDATE discovery_refs SET note = ? WHERE id = ? AND user_id = ?").bind(&r.note).bind(&r.id).bind(user).execute(&st.pool).await;
    }
    ans.research = research_for(st, &id).await;
    // The brief: written by the AI when it wrote the questions, else from their own words.
    let brief = if source == "ai" {
        let (system, prompt) = discovery::brief_prompt(&ans, &steps);
        match ask_ai(st, &format!("discovery-{id}"), &system, &prompt, BRIEF_SECS).await {
            Some(reply) => discovery::parse_brief(&reply, &ans),
            None => None,
        }
    } else {
        None
    };
    ans.brief = Some(brief.unwrap_or_else(|| discovery::answers_brief(&ans)));
    let ans = discovery::resolve(&ans, &steps);
    let ds = discovery::directions(&ans, 0, None, &[]);
    let base = st.brand.read().await.clone();
    fetch_fonts(st, &base, &ans, &ds).await;
    let (b2, a2, d2) = (base.clone(), ans.clone(), ds.clone());
    let previews = tokio::task::spawn_blocking(move || render(&b2, &a2, &d2)).await.map_err(|e| e.to_string())?;
    let now = jugg_core::now_unix();
    sqlx::query(
        "INSERT INTO brand_discoveries (id, user_id, answers_json, round, directions_json, previews_json, steps_json, mark_mode, status, created_at, updated_at) \
         VALUES (?,?,?,0,?,?,?,?,'open',?,?) \
         ON CONFLICT(id) DO UPDATE SET answers_json = excluded.answers_json, directions_json = excluded.directions_json, \
         previews_json = excluded.previews_json, mark_mode = excluded.mark_mode, status = 'open', updated_at = excluded.updated_at",
    )
    .bind(&id)
    .bind(user)
    .bind(serde_json::to_string(&ans).map_err(|e| e.to_string())?)
    .bind(serde_json::to_string(&ds).map_err(|e| e.to_string())?)
    .bind(serde_json::to_string(&previews).map_err(|e| e.to_string())?)
    .bind(serde_json::to_string(&steps).map_err(|e| e.to_string())?)
    // GPT Image always draws the complete logo (lettering too): every option is a
    // real drawing, never a vector stand-in.
    .bind("full")
    .bind(now)
    .bind(now)
    .execute(&st.pool)
    .await
    .map_err(|e| e.to_string())?;
    let brief_source = ans.brief.as_ref().map(|b| b.source.clone()).unwrap_or_default();
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "brand.discovery_started", &json!({ "id": id, "questions": source, "brief": brief_source })).await;
    auto_draw(st, user, &id).await;
    get(st, user, &id).await
}

/// A logo tweak: five new options built on the current brand and logo, steered by
/// what the owner asked for, drawn by GPT Image with the current logo as the
/// reference, and shown in the same swipe deck. Choosing one works like discovery.
pub async fn tweak(st: &AppState, user: &str, request: &str) -> Result<DiscoveryView, String> {
    let request: String = request.trim().chars().filter(|c| !c.is_control()).take(300).collect();
    // Build on the last accepted discovery (its answers and the chosen direction).
    let last: Option<(String, String, i64, String, Option<String>)> = sqlx::query_as(
        "SELECT answers_json, directions_json, round, steps_json, chosen FROM brand_discoveries WHERE user_id = ? AND status = 'accepted' ORDER BY updated_at DESC LIMIT 1",
    )
    .bind(user)
    .fetch_optional(&st.pool)
    .await
    .map_err(|e| e.to_string())?
    .map(|(a, d, r, s, c): (String, String, i64, Option<String>, Option<String>)| (a, d, r, s.unwrap_or_else(|| "[]".into()), c));
    let brand = st.brand.read().await.clone();
    let (mut ans, prev, round, steps) = match &last {
        Some((a, d, r, s, _)) => (
            serde_json::from_str::<Answers>(a).map_err(|e| e.to_string())?,
            serde_json::from_str::<Vec<Direction>>(d).unwrap_or_default(),
            *r as u32 + 1,
            s.clone(),
        ),
        None => (Answers { name: brand.name.clone(), what: brand.tagline.clone().unwrap_or_default(), ..Default::default() }, vec![], 0, "[]".to_string()),
    };
    if ans.name.trim().is_empty() {
        ans.name = brand.name.clone();
    }
    let favourite = last.as_ref().and_then(|l| l.4.clone()).filter(|c| prev.iter().any(|d| &d.id == c));
    let fb = Feedback { favourite, nudges: vec![], note: request.clone() };
    let ds = discovery::directions(&ans, round, Some(&fb), &prev);
    let id = jugg_core::new_id();
    let now = jugg_core::now_unix();
    sqlx::query(
        "INSERT INTO brand_discoveries (id, user_id, answers_json, round, directions_json, previews_json, steps_json, questions_source, mark_mode, status, research_json, created_at, updated_at) \
         VALUES (?,?,?,?,?,'{}',?,'tweak','full','open','none',?,?)",
    )
    .bind(&id)
    .bind(user)
    .bind(serde_json::to_string(&ans).map_err(|e| e.to_string())?)
    .bind(round as i64)
    .bind(serde_json::to_string(&ds).map_err(|e| e.to_string())?)
    .bind(&steps)
    .bind(now)
    .bind(now)
    .execute(&st.pool)
    .await
    .map_err(|e| e.to_string())?;
    // The current logo is the reference GPT Image works from.
    if let Some(svg) = crate::studio::logo_file(&st.site, &brand.logo.primary_asset).await {
        if let Ok(png) = jugg_print::png_fit(&svg, 1024) {
            if let Ok(r) = add_ref(st, user, &id, &png).await {
                ans.refs = vec![discovery::Reference { id: r.id, note: "our current logo".into(), colours: r.colours }];
            }
        }
    }
    ans.refs_note = if request.is_empty() {
        "Keep the spirit and style of our current logo; show five fresh takes on it.".into()
    } else {
        format!("Keep the spirit of our current logo, and change this: {request}")
    };
    // Directions again, now with the reference in the answers (its colours and the drawing brief).
    let ds = discovery::directions(&ans, round, Some(&fb), &prev);
    let base = brand.clone();
    fetch_fonts(st, &base, &ans, &ds).await;
    let (b2, a2, d2) = (base.clone(), ans.clone(), ds.clone());
    let previews = tokio::task::spawn_blocking(move || render(&b2, &a2, &d2)).await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE brand_discoveries SET answers_json = ?, directions_json = ?, previews_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&ans).map_err(|e| e.to_string())?)
        .bind(serde_json::to_string(&ds).map_err(|e| e.to_string())?)
        .bind(serde_json::to_string(&previews).map_err(|e| e.to_string())?)
        .bind(&id)
        .execute(&st.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "brand.logo_tweak_started", &json!({ "id": id })).await;
    auto_draw(st, user, &id).await;
    get(st, user, &id).await
}

/// The latest open discovery for this user, if any (so a reload resumes it).
pub async fn latest(st: &AppState, user: &str) -> Option<String> {
    sqlx::query_scalar("SELECT id FROM brand_discoveries WHERE user_id = ? AND status = 'open' ORDER BY updated_at DESC LIMIT 1").bind(user).fetch_optional(&st.pool).await.ok().flatten()
}

pub async fn get(st: &AppState, user: &str, id: &str) -> Result<DiscoveryView, String> {
    let (id, answers, round, dirs, previews, status, chosen) = load(st, user, id).await?;
    let ans: Answers = serde_json::from_str(&answers).map_err(|e| e.to_string())?;
    let ds: Vec<Direction> = serde_json::from_str(&dirs).map_err(|e| e.to_string())?;
    let pv: BTreeMap<String, Value> = serde_json::from_str(&previews).unwrap_or_default();
    let mode = mark_mode(st, &id).await;
    let marks = marks(st, &id, &mode).await;
    let engine = crate::images::auto_engine(st).await;
    let (codex, api) = (engine == Some("codex"), matches!(engine, Some("openai" | "openrouter")));
    let directions = ds
        .iter()
        .map(|d| {
            let p = pv.get(&d.id).cloned().unwrap_or(Value::Null);
            let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
            DirectionView {
                id: d.id.clone(),
                title: d.title.clone(),
                archetype: d.archetype_label.clone(),
                concept: d.concept.clone(),
                palette: d.palette.iter().map(|w| SwatchView { slug: w.slug.clone(), hex: w.hex.clone(), name: w.name.clone() }).collect(),
                heading_font: d.heading_font.clone(),
                body_font: d.body_font.clone(),
                traits: d.traits.clone(),
                why: d.why.clone(),
                voice_line: d.voice_line.clone(),
                logo: s("logo"),
                reversed: s("reversed"),
                icon: s("icon"),
                sample: s("sample"),
                mark: marks.get(&d.id).cloned(),
                scheme: d.scheme.label().into(),
                imagery_lead: d.imagery.lead.clone(),
                imagery: if d.imagery.lead == "illustration" { d.imagery.illustration.clone() } else { d.imagery.photo.clone() },
                imagery_why: d.imagery.why.clone(),
                icon_style: d.imagery.icons.clone(),
                motif: d.motif.clone(),
            }
        })
        .collect();
    let refs_view: Vec<RefView> = refs(st, &id).await.into_iter().map(|(r, _)| r).collect();
    let ratings = crate::ratings::for_discovery(st, user, &id).await;
    Ok(DiscoveryView {
        id,
        name: ans.name.clone(),
        round: round as u32,
        status,
        chosen,
        directions,
        nudges: Nudge::ALL.iter().map(|n| (n.key().to_string(), n.label().to_string())).collect(),
        ai: if codex { "codex".into() } else if api { "api".into() } else { "off".into() },
        mark_mode: mode,
        refs: refs_view,
        ratings,
        brief: ans.brief.as_ref().map(|b| BriefView {
            audience: b.audience.clone(),
            need: b.need.clone(),
            alternative: b.alternative.clone(),
            edge: b.edge.clone(),
            positioning: b.positioning.clone(),
            promise: b.promise.clone(),
            values: b.values.clone(),
            source: b.source.clone(),
            competitors: b.competitors.iter().map(|c| crate::api::CompetitorView { name: c.name.clone(), look: c.look.clone(), position: c.position.clone() }).collect(),
            stand_out: b.stand_out.clone(),
        }),
    })
}

async fn marks(st: &AppState, id: &str, mode: &str) -> BTreeMap<String, MarkView> {
    let rows: Vec<(String, String, Option<String>, Option<String>, String, String, String)> = sqlx::query_as(
        "SELECT m.direction_id, h.status, h.asset_id, h.note, h.id, h.prompt, h.shape FROM discovery_marks m JOIN image_handoffs h ON h.id = m.handoff_id WHERE m.discovery_id = ? AND m.mode = ?",
    )
    .bind(id)
    .bind(mode)
    .fetch_all(&st.pool)
    .await
    .unwrap_or_default();
    rows.into_iter()
        .map(|(dir, status, asset, note, handoff, prompt, shape)| {
            let status = match (status.as_str(), &note) {
                ("done", _) => "done",
                ("waiting", Some(_)) | ("cancelled", _) => "failed",
                ("making", _) => "making",
                _ => "queued",
            };
            let chatgpt = crate::images::chatgpt_url(&crate::images::chatgpt_prompt(&prompt, &shape));
            let note = note.map(|n| crate::images::plain_note(&n));
            (dir, MarkView { status: status.into(), url: asset.map(|a| format!("/files/asset/{a}")), note, handoff, chatgpt })
        })
        .collect()
}

/// Feedback → the next round of five.
pub async fn feedback(st: &AppState, user: &str, id: &str, fb: Feedback) -> Result<DiscoveryView, String> {
    let (id, answers, round, dirs, _pv, status, _) = load(st, user, id).await?;
    if status != "open" {
        return Err("This discovery is already finished.".into());
    }
    let ans: Answers = serde_json::from_str(&answers).map_err(|e| e.to_string())?;
    let prev: Vec<Direction> = serde_json::from_str(&dirs).map_err(|e| e.to_string())?;
    // The swipe ratings steer the round too: the best-liked direction anchors it when
    // no favourite was hearted, and every note goes into the brief.
    let rated = crate::ratings::for_discovery(st, user, &id).await;
    let title = |dir: &str| prev.iter().find(|d| d.id == dir).map(|d| d.title.clone());
    let mut notes: Vec<String> = rated
        .iter()
        .filter(|(_, _, n)| !n.trim().is_empty())
        .filter_map(|(dir, score, n)| title(dir).map(|t| format!("{} {t}: {}", if *score > 0 { "Liked" } else { "Didn't like" }, n.trim())))
        .collect();
    let favourite = fb.favourite.clone().or_else(|| rated.iter().rev().find(|(dir, score, _)| *score > 0 && title(dir).is_some()).map(|(dir, ..)| dir.clone()));
    let own: String = fb.note.trim().chars().filter(|c| !c.is_control()).take(300).collect();
    if !own.is_empty() {
        notes.insert(0, own);
    }
    let fb = Feedback { favourite, note: notes.join("; ").chars().take(700).collect(), ..fb };
    let next_round = round as u32 + 1;
    // Nudges stick: the levers they move are the owner's answers from now on.
    let moved = discovery::nudged(&ans, &fb.nudges);
    let ds = discovery::directions(&ans, next_round, Some(&fb), &prev);
    let base = st.brand.read().await.clone();
    fetch_fonts(st, &base, &moved, &ds).await;
    let (b2, a2, d2) = (base.clone(), moved.clone(), ds.clone());
    let previews = tokio::task::spawn_blocking(move || render(&b2, &a2, &d2)).await.map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE brand_discoveries SET round = ?, answers_json = ?, directions_json = ?, previews_json = ?, \
         history_json = json_insert(history_json, '$[#]', json(?)), updated_at = ? WHERE id = ?",
    )
    .bind(next_round as i64)
    .bind(serde_json::to_string(&moved).map_err(|e| e.to_string())?)
    .bind(serde_json::to_string(&ds).map_err(|e| e.to_string())?)
    .bind(serde_json::to_string(&previews).map_err(|e| e.to_string())?)
    .bind(json!({ "round": round, "directions": prev, "feedback": fb }).to_string())
    .bind(jugg_core::now_unix())
    .bind(&id)
    .execute(&st.pool)
    .await
    .map_err(|e| e.to_string())?;
    cancel_pending(st, &id).await;
    auto_draw(st, user, &id).await;
    get(st, user, &id).await
}

/// Ask the connected image model to draw marks: one direction, or all five.
pub async fn draw_marks(st: &AppState, user: &str, id: &str, only: Option<String>) -> Result<DiscoveryView, String> {
    queue_marks(st, user, id, only).await?;
    get(st, user, id).await
}

/// Withdraw drawings still waiting their turn (or in progress) for this discovery:
/// after a brand is chosen or a new round replaces them, they'd only spend the
/// owner's image allowance.
async fn cancel_pending(st: &AppState, id: &str) {
    let _ = sqlx::query(
        "UPDATE image_handoffs SET status = 'cancelled' WHERE status IN ('waiting', 'making') \
         AND id IN (SELECT handoff_id FROM discovery_marks WHERE discovery_id = ?)",
    )
    .bind(id)
    .execute(&st.pool)
    .await;
}

/// Every round's logos are drawn by GPT Image when it's connected: the vector
/// sketches show at once, the drawings land as they finish.
async fn auto_draw(st: &AppState, user: &str, id: &str) {
    if let Err(e) = queue_marks(st, user, id, None).await {
        tracing::info!(discovery = %id, reason = %e, "discovery: marks not drawn automatically");
    }
}

/// Switch between AI icons (name set in the brand font) and complete AI logos,
/// and draw whichever of the new kind are missing.
pub async fn set_mode(st: &AppState, user: &str, id: &str, mode: &str) -> Result<DiscoveryView, String> {
    if !["icon", "full"].contains(&mode) {
        return Err("Unknown kind of mark.".into());
    }
    let (id, ..) = load(st, user, id).await?;
    sqlx::query("UPDATE brand_discoveries SET mark_mode = ?, updated_at = ? WHERE id = ?").bind(mode).bind(jugg_core::now_unix()).bind(&id).execute(&st.pool).await.map_err(|e| e.to_string())?;
    auto_draw(st, user, &id).await;
    get(st, user, &id).await
}

async fn queue_marks(st: &AppState, user: &str, id: &str, only: Option<String>) -> Result<(), String> {
    let (id, answers, round, dirs, _pv, status, _) = load(st, user, id).await?;
    if status != "open" {
        return Err("This discovery is already finished.".into());
    }
    let ans: Answers = serde_json::from_str(&answers).map_err(|e| e.to_string())?;
    let ds: Vec<Direction> = serde_json::from_str(&dirs).map_err(|e| e.to_string())?;
    if crate::images::auto_engine(st).await.is_none() {
        return Err("Connect image generation first (Settings → Image generation), then these logos can be drawn.".into());
    }
    let mode = mark_mode(st, &id).await;
    let have = marks(st, &id, &mode).await;
    let conv = format!("discovery-{id}-r{round}");
    for d in ds.iter().filter(|d| only.as_deref().is_none_or(|o| o == d.id)) {
        // Already drawn or in progress: leave it. A failed one is asked again.
        if have.get(&d.id).is_some_and(|m| m.status != "failed") {
            continue;
        }
        let (prompt, title) = if mode == "full" {
            (discovery::full_mark_prompt(&ans, d), format!("Complete logo · {}", d.title))
        } else {
            (d.mark_prompt.clone(), format!("Logo mark · {}", d.title))
        };
        let hid = crate::images::create_handoff(&st.site, &conv, &prompt, "logo", "square", &title).await?;
        sqlx::query("INSERT OR REPLACE INTO discovery_marks (discovery_id, direction_id, mode, handoff_id, created_at) VALUES (?,?,?,?,?)")
            .bind(&id)
            .bind(&d.id)
            .bind(&mode)
            .bind(&hid)
            .bind(jugg_core::now_unix())
            .execute(&st.pool)
            .await
            .map_err(|e| e.to_string())?;
        // The automatic engine chosen in Settings (Codex, OpenRouter or the OpenAI key).
        crate::images::start_auto(st, &hid).await?;
    }
    Ok(())
}

/// Make the chosen direction the brand, with its GPT Image logo. Choosing it is
/// the owner's approval: the palette is re-tuned to the logo's own colours, the
/// logo becomes the brand logo with every file format made from that one drawing,
/// and the other drawings from this discovery are discarded.
pub async fn accept(st: &AppState, user: &str, id: &str, direction: &str, dark: bool) -> Result<String, String> {
    let (id, answers, _round, dirs, _pv, status, _) = load(st, user, id).await?;
    if status != "open" {
        return Err("This discovery is already finished.".into());
    }
    let ans: Answers = serde_json::from_str(&answers).map_err(|e| e.to_string())?;
    let ds: Vec<Direction> = serde_json::from_str(&dirs).map_err(|e| e.to_string())?;
    let mut d = ds.iter().find(|d| d.id == direction).ok_or("That direction isn't in this round.")?.clone();
    let mode = mark_mode(st, &id).await;
    let full = mode == "full";
    let m = marks(st, &id, &mode).await.remove(&d.id).filter(|m| m.status == "done").ok_or("GPT Image is still drawing this logo. Give it a moment, or choose one that's finished.")?;
    let mark_asset = m.url.and_then(|u| u.rsplit('/').next().map(str::to_string)).ok_or("The logo drawing is missing.")?;
    let stored: String = sqlx::query_scalar("SELECT storage_path FROM assets WHERE id = ?").bind(&mark_asset).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?.ok_or("The logo is no longer in Assets.")?;
    if stored.contains('/') || stored.contains("..") {
        return Err("That file can't be read.".into());
    }
    let bytes = std::fs::read(st.cfg.assets_dir().join(&stored)).map_err(|e| format!("couldn't read the logo: {e}"))?;

    // 1. Palette (from the logo itself), type and voice.
    let colours = main_colours(&bytes);
    discovery::retune_to_logo(&mut d, &colours);
    let base = st.brand.read().await.clone();
    let mut brand = brand_for(&base, &d, &ans);
    // A dark mode version of the same palette, if the owner wants one (or none).
    brand.dark = if dark { jugg_brand::dark::derive_dark(&brand) } else { Vec::new() };
    let problems: Vec<String> = brand.validate().into_iter().filter(|f| f.severity == jugg_brand::Severity::Error).map(|f| f.message).collect();
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let _ = st.site.fonts(&brand).await;
    crate::studio::save_brand(&st.site, &brand).await?;

    // 2. The logo and its file set. On any failure the old brand comes back, so a
    // half-made brand never sticks.
    let made = async {
        if full {
            // The drawing already carries the lettering: it is the one source every format comes from.
            sqlx::query("UPDATE assets SET status = 'final', discarded_at = NULL WHERE id = ?").bind(&mark_asset).execute(&st.pool).await.map_err(|e| e.to_string())?;
            Ok::<(String, String), String>((crate::studio::finish_logo(&st.site, user, &mark_asset).await?.0, mark_asset.clone()))
        } else {
            // An icon: the name is typeset beside it in the brand font, and that lockup is the source.
            let b2 = brand.clone();
            let lockup = tokio::task::spawn_blocking(move || -> Result<String, String> {
                let mut settings = vectorverter_core::Preset::Logo.settings();
                settings.background = vectorverter_core::Background::Knockout;
                let traced = vectorverter_core::trace_bytes(&bytes, &settings).map_err(|e| format!("couldn't trace the mark: {e}"))?;
                let trimmed = jugg_print::trim_to_artwork(&traced.svg, 0.02).map_err(|e| e.to_string())?;
                jugg_print::logo::lockup_with_mark(&b2, &trimmed).map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??;
            let preview = jugg_print::logo::preview(&lockup, None, 1000).ok();
            let lid = crate::studio::store(&st.site, lockup.as_bytes(), "svg", AssetKind::LogoVector, &format!("{} logo", brand.name), preview.as_deref(), "final").await?;
            // The owner chose it: that is the approval.
            sqlx::query("UPDATE assets SET status = 'final' WHERE id = ?").bind(&lid).execute(&st.pool).await.map_err(|e| e.to_string())?;
            Ok((crate::studio::finish_logo(&st.site, user, &lid).await?.0, lid))
        }
    }
    .await;
    let (summary, source) = match made {
        Ok(s) => s,
        Err(e) => {
            let _ = crate::studio::save_brand(&st.site, &base).await;
            return Err(format!("Couldn't make the logo files: {e}"));
        }
    };
    // finish_logo clears the concept (it's a drawn logo now); keep the direction's type for the record.
    let mut b = st.brand.read().await.clone();
    b.logo.concept = Some(d.concept.clone());
    crate::studio::save_brand(&st.site, &b).await?;
    cancel_pending(st, &id).await;
    discard_unchosen(st, &id, &source).await;
    sqlx::query("UPDATE brand_discoveries SET status = 'accepted', chosen = ?, directions_json = ?, updated_at = ? WHERE id = ?")
        .bind(&d.id)
        .bind(serde_json::to_string(&ds.iter().map(|x| if x.id == d.id { d.clone() } else { x.clone() }).collect::<Vec<_>>()).map_err(|e| e.to_string())?)
        .bind(jugg_core::now_unix())
        .bind(&id)
        .execute(&st.pool)
        .await
        .map_err(|e| e.to_string())?;
    // The business line feeds the agent's context and the starter pages.
    let _ = sqlx::query("UPDATE settings SET value_json = json_set(value_json, '$.what_you_do', ?) WHERE key = 'business'").bind(&ans.what).execute(&st.pool).await;
    if !ans.location.is_empty() {
        let _ = sqlx::query("UPDATE settings SET value_json = json_set(value_json, '$.location', ?) WHERE key = 'business'").bind(&ans.location).execute(&st.pool).await;
    }
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "brand.discovery_accepted", &json!({ "id": id, "direction": d.id, "title": d.title, "logo": mark_asset, "mode": mode })).await;
    let colour = d.palette.iter().find(|s| s.slug == "primary").map(|s| s.name.to_lowercase()).unwrap_or_default();
    Ok(format!("{} is now your brand: {colour} from your logo, {} headings. {summary}", d.title, d.heading_font))
}

/// Only the chosen logo stays: every other drawing from this discovery (every
/// round), and every other logo in Assets with its files, is discarded (the owner
/// can bring any back from Assets).
async fn discard_unchosen(st: &AppState, id: &str, keep: &str) {
    let now = jugg_core::now_unix();
    let _ = sqlx::query(
        "UPDATE assets SET discarded_at = ? WHERE id != ? AND discarded_at IS NULL \
         AND id IN (SELECT h.asset_id FROM discovery_marks m JOIN image_handoffs h ON h.id = m.handoff_id WHERE m.discovery_id = ? AND h.asset_id IS NOT NULL)",
    )
    .bind(now)
    .bind(keep)
    .bind(id)
    .execute(&st.pool)
    .await;
    let _ = sqlx::query(
        "UPDATE assets SET discarded_at = ? WHERE discarded_at IS NULL AND kind IN ('logo', 'logo_vector') \
         AND id != ? AND (parent_id IS NULL OR parent_id != ?)",
    )
    .bind(now)
    .bind(keep)
    .bind(keep)
    .execute(&st.pool)
    .await;
}
