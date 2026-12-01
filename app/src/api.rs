//! Server functions: the only door between the UI and the platform.
//! Every function that touches business data checks the session on the server.

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Overview {
    pub business: String,
    pub has_logo: bool,
    pub setup_complete: bool,
    pub signed_in: bool,
    pub provider: String,
    pub provider_ready: bool,
    pub suggestions: Vec<String>,
    /// Go live has a step waiting on the owner.
    #[serde(default)]
    pub go_live_needs_you: bool,
    /// Show the light/dark switch: until a brand is chosen, and after that only
    /// when the brand has a dark version (otherwise pages stay light).
    #[serde(default)]
    pub theme_switch: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolActivity {
    pub name: String,
    pub summary: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssetCard {
    pub id: String,
    pub kind: String,
    pub title: String,
    /// draft | review | rejected | final
    pub status: String,
    pub mime: String,
    pub url: String,
    pub preview_url: Option<String>,
    /// Brand gate summary + findings.
    pub summary: String,
    pub findings: Vec<String>,
    pub created_at: i64,
    /// The asset this one is a tweak of (while that one is still in Assets).
    #[serde(default)]
    pub tweak_of: Option<String>,
    #[serde(default)]
    pub tweak_of_title: Option<String>,
    /// Copy Final Pass suggestions on its words (social posts).
    #[serde(default)]
    pub copy: Option<CopyReviewView>,
    /// Where it came from, in plain words ("Made with AI (OpenRouter, …)").
    #[serde(default)]
    pub origin: String,
    /// AI-made (itself, or the image it was made from): posting needs the AI label.
    #[serde(default)]
    pub ai: bool,
    /// An image the owner added that doesn't say where it's from yet.
    #[serde(default)]
    pub needs_rights: bool,
    /// A logo's file set: (format label, asset id), all made from this one approved logo.
    #[serde(default)]
    pub formats: Vec<(String, String)>,
    /// The owner's rating: 1 high, -1 low, 0 not rated; with their note.
    #[serde(default)]
    pub score: i8,
    #[serde(default)]
    pub score_note: String,
    /// What a picture was made as: photo | illustration | character | graphic | texture.
    #[serde(default)]
    pub style_role: Option<String>,
    /// The style references it is: "main" and/or its category.
    #[serde(default)]
    pub reference_for: Vec<String>,
    /// The AI's style check of a newly made picture.
    #[serde(default)]
    pub style_check: Option<StyleCheckView>,
}

/// A picture's style check: checking | pass | fail | skipped, its score out of
/// 10, a sentence for the owner and the problems found.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StyleCheckView {
    pub status: String,
    #[serde(default)]
    pub score: u8,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// The main style, or one of the owner's image categories, with its reference.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StyleRefView {
    /// "main", or the category id
    pub role: String,
    pub label: String,
    /// photo | illustration | character | graphic | texture ("" for main)
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub notes: String,
    pub asset: Option<AssetCard>,
    /// first (the first approved one) | owner (chosen)
    pub how: String,
    /// How this reference's style applies (written from the image, editable).
    #[serde(default)]
    pub style_notes: String,
    /// The prompt the reference image was made with, if it was made here.
    #[serde(default)]
    pub prompt: String,
    /// What goes into every image prompt here: the brand brief for its base
    /// look, the category's notes, and what the attached references are for.
    #[serde(default)]
    pub seed: String,
}

#[cfg(feature = "ssr")]
async fn style_ref_views(st: &crate::server::AppState) -> Vec<StyleRefView> {
    let refs = crate::style_refs::list(&st.site).await;
    let mut slots: Vec<(String, String, String, String)> = vec![("main".into(), "Main style".into(), String::new(), String::new())];
    slots.extend(crate::style_refs::categories(&st.site).await.into_iter().map(|c| (c.id, c.name, c.base, c.notes)));
    let brand = st.brand.read().await.clone();
    // References still waiting for their notes get them written now.
    if refs.iter().any(|r| r.notes.trim().is_empty()) {
        crate::style_check::fill_notes(st);
    }
    let mut out = Vec::new();
    for (role, label, base, notes) in slots {
        let r = refs.iter().find(|r| r.role == role);
        let asset = match r {
            Some(r) => crate::assets::card(st, &r.asset_id).await,
            None => None,
        };
        let prompt = match r {
            Some(r) => jugg_db::sqlx::query_scalar::<_, Option<String>>("SELECT json_extract(recipe_json, '$.args.prompt') FROM assets WHERE id = ?")
                .bind(&r.asset_id)
                .fetch_optional(&st.pool)
                .await
                .ok()
                .flatten()
                .flatten()
                .unwrap_or_default(),
            None => String::new(),
        };
        let seed = crate::style_refs::seed(&st.site, &brand, &role).await;
        out.push(StyleRefView { role, label, base, notes, asset, how: r.map(|r| r.how.clone()).unwrap_or_default(), style_notes: r.map(|r| r.notes.clone()).unwrap_or_default(), prompt, seed });
    }
    out
}

/// Add one of the owner's image categories.
#[server]
pub async fn add_image_category(name: String, base: String, notes: String) -> Result<Vec<StyleRefView>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::style_refs::add_category(&st.site, &user, &name, &base, &notes).await.map_err(ServerFnError::new)?;
    Ok(style_ref_views(&st).await)
}

/// Rename a category or change its notes.
#[server]
pub async fn update_image_category(id: String, name: String, notes: String) -> Result<Vec<StyleRefView>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::style_refs::update_category(&st.site, &user, &id, &name, &notes).await.map_err(ServerFnError::new)?;
    Ok(style_ref_views(&st).await)
}

/// Remove a category (its images stay in Assets).
#[server]
pub async fn remove_image_category(id: String) -> Result<Vec<StyleRefView>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::style_refs::remove_category(&st.site, &user, &id).await.map_err(ServerFnError::new)?;
    Ok(style_ref_views(&st).await)
}

/// The brand's style references (main, then each kind of image).
#[server]
pub async fn style_refs() -> Result<Vec<StyleRefView>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(style_ref_views(&st).await)
}

/// Make an approved image the reference for a kind (or the main one).
#[server]
pub async fn set_style_ref(role: String, asset: String) -> Result<Vec<StyleRefView>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::style_refs::set(&st.site, &user, &role, &asset).await.map_err(ServerFnError::new)?;
    crate::style_check::fill_notes(&st);
    Ok(style_ref_views(&st).await)
}

/// The owner's words on how a reference's style applies (empty: write them again from the image).
#[server]
pub async fn set_style_notes(role: String, notes: String) -> Result<Vec<StyleRefView>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::style_refs::set_notes(&st.site, &user, &role, &notes).await.map_err(ServerFnError::new)?;
    if notes.trim().is_empty() {
        crate::style_check::fill_notes(&st);
    }
    Ok(style_ref_views(&st).await)
}

/// Check a picture's style again (after the references changed, say).
#[server]
pub async fn recheck_style(asset: String) -> Result<AssetCard, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    crate::style_check::check(&st, &asset).await.ok_or_else(|| ServerFnError::new("Only pictures get a style check."))?;
    crate::assets::card(&st, &asset).await.ok_or_else(|| ServerFnError::new("Asset not found."))
}

/// Clear a reference: the next approved image of that kind takes its place.
#[server]
pub async fn clear_style_ref(role: String) -> Result<Vec<StyleRefView>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::style_refs::clear(&st.site, &user, &role).await.map_err(ServerFnError::new)?;
    Ok(style_ref_views(&st).await)
}

/// Suggest-only copy review: each item is accepted or declined by the owner.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CopyReviewView {
    pub id: String,
    pub items: Vec<CopyItemView>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CopyItemView {
    pub id: String,
    /// Which words: a page field ("Hero · body") or a post field ("headline").
    pub field: String,
    pub before: String,
    pub after: String,
    pub reasons: Vec<String>,
    pub flags: Vec<String>,
    /// open | accepted | declined | note
    pub decision: String,
}

#[cfg(feature = "ssr")]
pub fn copy_view(r: &crate::copy_review::Review, blocks: Option<&serde_json::Value>) -> CopyReviewView {
    CopyReviewView {
        id: r.id.clone(),
        items: r
            .items
            .iter()
            .map(|i| CopyItemView {
                id: i.id.clone(),
                field: field_label(&i.suggestion.field, blocks),
                before: i.suggestion.before.clone(),
                after: i.suggestion.after.clone(),
                reasons: i.suggestion.reasons.clone(),
                flags: i.suggestion.flags.clone(),
                decision: i.decision.clone(),
            })
            .collect(),
    }
}

/// "/blocks/0/body" → "Hero · body"; post fields stay as they are.
#[cfg(feature = "ssr")]
fn field_label(pointer: &str, page: Option<&serde_json::Value>) -> String {
    let parts: Vec<&str> = pointer.trim_start_matches('/').split('/').collect();
    match (parts.as_slice(), page) {
        (["blocks", i, rest @ ..], Some(p)) => {
            let kind = p.pointer(&format!("/blocks/{i}/type")).or_else(|| p.pointer(&format!("/blocks/{i}/kind"))).and_then(|k| k.as_str()).unwrap_or("section");
            let mut k = kind.replace('_', " ");
            if let Some(f) = k.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            let tail: Vec<&str> = rest.iter().copied().filter(|r| r.parse::<usize>().is_err()).collect();
            format!("{k} · {}", tail.join(" "))
        }
        (["title"], _) => "Page title".into(),
        _ => pointer.trim_start_matches('/').replace('/', " · "),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ApprovalView {
    pub id: String,
    pub summary: String,
    /// pending | approved | rejected
    pub status: String,
    pub result: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubmissionView {
    pub id: String,
    pub form: String,
    pub fields: Vec<(String, String)>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SiteView {
    /// Which site, and every site (id, name, hostname).
    pub site: String,
    pub sites: Vec<(String, String, String)>,
    /// vps | other | here | "" (not chosen yet)
    pub hosting: String,
    pub preview: String,
    pub public_url: String,
    pub live: bool,
    pub pages: Vec<(String, String, String)>,
    pub deploys: Vec<(String, String, i64)>,
    pub submissions: Vec<SubmissionView>,
    pub overrides: Vec<(String, String, String)>,
    /// Copy Final Pass suggestions per page (slug, review).
    #[serde(default)]
    pub copy: Vec<(String, CopyReviewView)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JobView {
    pub id: String,
    pub tool: String,
    pub status: String,
    pub progress: f64,
    pub error: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TurnTicket {
    pub conversation_id: String,
    pub turn_id: String,
    #[serde(default)]
    pub images: Vec<ChatImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatImage {
    pub id: String,
    pub name: String,
}

pub const MAX_CHAT_IMAGES: usize = 4;
pub const MAX_CHAT_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// Mirror of `jugg_ai::AgentEvent` as it arrives over Server-Sent Events.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    TextDelta { text: String },
    ToolStarted { name: String },
    ToolFinished { name: String, summary: String, is_error: bool },
    ApprovalRequired { tool: String, summary: String },
    Usage {},
    Assets { items: Vec<AssetCard> },
    Approvals { items: Vec<ApprovalView> },
    Handoffs { items: Vec<HandoffView> },
    Done,
    Error { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct WizardInput {
    pub business: String,
    pub what_you_do: String,
    pub audience: String,
    pub traits: Vec<String>,
    pub primary: String,
    pub heading_font: String,
    pub body_font: String,
    pub owner_email: String,
    pub methods: Vec<String>,
    /// One-time setup token (production only).
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SetupResult {
    pub recovery_codes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MethodsView {
    pub email: String,
    pub passkeys: Vec<String>,
    pub totp: bool,
    pub recovery_left: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TotpSetup {
    pub qr_png_base64: String,
    pub secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProvidersView {
    pub active_kind: String,
    pub label: String,
    pub ready: bool,
    pub status: String,
    pub model: String,
    pub has_openrouter_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BrandView {
    pub name: String,
    /// The brand's logo, if one is adopted, and the files made from it.
    #[serde(default)]
    pub logo: Option<AssetCard>,
    #[serde(default)]
    pub logo_files: Vec<AssetCard>,
    pub colors: Vec<(String, String, String)>,
    pub heading_font: String,
    pub body_font: String,
    pub design_md: String,
    #[serde(default)]
    pub manual: BrandManual,
    /// The approved voice, and a proposed change waiting for the owner, if any.
    #[serde(default)]
    pub voice: VoiceView,
    #[serde(default)]
    pub voice_draft: Option<VoiceDraftView>,
}

/// The brand voice as the editor shows it. Every field defaults, because a
/// server-function form drops empty lists (an owner clearing a list).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VoiceView {
    pub traits: Vec<String>,
    pub reading_level: String,
    /// The words the voice avoids, as stored (empty may mean the defaults).
    pub banned: Vec<String>,
    /// True when the owner chose "no banned words".
    pub banned_cleared: bool,
    pub prefer: Vec<String>,
    pub sample: String,
    /// (channel, text): website | social | email | other.
    pub examples: Vec<(String, String)>,
    /// Exactly what writing tools are given (DESIGN.md's voice section).
    pub prompt_md: String,
}

/// A proposed voice change, inactive until the owner approves it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct VoiceDraftView {
    pub id: String,
    pub voice: VoiceView,
    pub changes: Vec<String>,
    pub warnings: Vec<String>,
    /// owner | chat
    pub source: String,
    pub created_at: i64,
}

#[cfg(feature = "ssr")]
pub fn voice_view(b: &jugg_brand::BrandStandards) -> VoiceView {
    let v = &b.voice;
    VoiceView {
        traits: v.traits_or_default(),
        reading_level: v.reading_level_or_default(),
        banned: v.banned_or_default(),
        banned_cleared: v.cleared.iter().any(|c| c == "banned_phrases"),
        prefer: v.prefer.clone(),
        sample: v.sample.clone(),
        examples: v.examples.iter().map(|e| (e.channel.clone(), e.text.clone())).collect(),
        prompt_md: b.voice_md(),
    }
}

/// Everything the standards page shows beyond the basics.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct BrandManual {
    pub tagline: String,
    /// (label, url, "light" | "dark" ground) for each logo version.
    pub logo_variants: Vec<(String, String, String)>,
    /// Clear space as a fraction of the logo's height, and the smallest size.
    pub clearspace: f32,
    pub min_px: u16,
    pub logo_donts: Vec<String>,
    /// Text colour on background colour, with the WCAG result.
    pub contrast: Vec<ContrastPair>,
    /// The dark mode palette (slug, hex, usage) and its pairs; empty = light only.
    #[serde(default)]
    pub dark: Vec<(String, String, String)>,
    #[serde(default)]
    pub dark_contrast: Vec<ContrastPair>,
    /// (step, px, weight, "heading" | "body").
    pub type_scale: Vec<(String, f32, u16, String)>,
    pub heading_weights: Vec<u16>,
    pub body_weights: Vec<u16>,
    pub spacing_unit: u16,
    pub spacing: Vec<u16>,
    /// sm, md, lg corner radius in px.
    pub radius: (u16, u16, u16),
    pub motion: String,
    pub voice_traits: Vec<String>,
    pub voice_sample: String,
    pub reading_level: String,
    pub banned: Vec<String>,
    pub audience: String,
    pub positioning: String,
    pub promise: String,
    pub values: Vec<String>,
    pub imagery_lead: String,
    pub imagery_style: Vec<String>,
    pub imagery_avoid: Vec<String>,
    pub icon_style: String,
    pub texture_style: String,
    pub illustration: String,
    /// (label, the prompt the brand adds to every image of that kind).
    pub prompts: Vec<(String, String)>,
    /// Approved imagery (photos, illustrations, textures, icon sets).
    pub examples: Vec<AssetCard>,
    /// Approved things made with the brand (cards, posts, signatures, pages).
    pub applications: Vec<AssetCard>,
    /// An approved image for the in-context mock-ups, if there is one.
    pub hero_image: Option<String>,
    /// The logo icon for mock-ups.
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ContrastPair {
    pub fg: String,
    pub fg_hex: String,
    pub bg: String,
    pub bg_hex: String,
    pub ratio: f32,
    /// AAA | AA | AA large | Fail
    pub level: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SecurityView {
    pub posture: String,
    pub sensors: Vec<String>,
    pub tasks: Vec<(String, String, String)>,
    pub crypto: Vec<(String, String)>,
    pub sessions: Vec<(String, String, i64)>,
    pub checks: Vec<(String, String, String)>,
    pub incidents: Vec<(String, f64)>,
    pub bans: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StandardsView {
    pub rules: Vec<(String, String, bool, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolView {
    pub name: String,
    pub description: String,
    pub risk: String,
    pub available: bool,
}

/// One app in the creative suite, as the owner sees it in Settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SuiteTool {
    pub name: String,
    pub what: String,
    pub version: String,
    /// ready | missing | later | not_needed
    pub state: String,
    pub note: String,
}

// ---------------------------------------------------------------- server helpers

#[cfg(feature = "ssr")]
mod ctx {
    use crate::server::AppState;
    use leptos::prelude::*;

    pub fn state() -> Result<AppState, ServerFnError> {
        use_context::<AppState>().ok_or_else(|| ServerFnError::new("app state missing"))
    }

    pub async fn user(st: &AppState) -> Result<String, ServerFnError> {
        let headers: http::HeaderMap = leptos_axum::extract().await?;
        crate::server::session_user(st, &headers).await.ok_or_else(|| ServerFnError::new("Please sign in."))
    }

    /// Signed in as the owner (Go live touches the domain, DNS and hosting).
    pub async fn owner(st: &AppState) -> Result<String, ServerFnError> {
        let user = user(st).await?;
        let role: Option<String> = jugg_db::sqlx::query_scalar("SELECT role FROM users WHERE id = ? AND disabled_at IS NULL").bind(&user).fetch_optional(&st.pool).await.map_err(|e| ServerFnError::new(e.to_string()))?;
        if role.as_deref() == Some("owner") { Ok(user) } else { Err(ServerFnError::new("Only the owner can do this.")) }
    }

    pub async fn ip() -> String {
        leptos_axum::extract::<axum::extract::ConnectInfo<std::net::SocketAddr>>().await.map(|c| crate::server::client_ip(&c.0)).unwrap_or_else(|_| "unknown".into())
    }

    pub fn set_cookie(cookie: &str) {
        if let (Some(resp), Ok(v)) = (use_context::<leptos_axum::ResponseOptions>(), http::HeaderValue::from_str(cookie)) {
            resp.append_header(http::header::SET_COOKIE, v);
        }
    }

    pub async fn headers() -> http::HeaderMap {
        leptos_axum::extract().await.unwrap_or_default()
    }
}

// ---------------------------------------------------------------- go live

/// Where one website is sent when it's published.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GoLiveView {
    /// The site this view is about, and every site (id, name, hostname).
    pub site: String,
    pub site_name: String,
    pub sites: Vec<(String, String, String)>,
    /// ssh | github | "" (not connected yet)
    pub target: String,
    pub platform: String,
    pub server: String,
    pub ssh_user: String,
    pub ssh_port: u16,
    pub web_root: String,
    /// key | password
    pub ssh_auth: String,
    pub has_password: bool,
    pub server_key_pinned: bool,
    pub git_repo: String,
    pub git_branch: String,
    /// The owner's setup notes for the agent.
    pub notes: String,
    /// Juggernaught's public SSH key, to add on the server or as a GitHub deploy key.
    pub public_key: String,
    pub url: String,
    pub last_deploy_at: Option<i64>,
    pub last_deploy_error: Option<String>,
}

/// Where a site is sent (from the Go live form).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct HostingInput {
    /// ssh | github | ""
    pub hosting: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub ssh_user: String,
    #[serde(default)]
    pub ssh_port: Option<u16>,
    #[serde(default)]
    pub web_root: String,
    /// key | password
    #[serde(default)]
    pub ssh_auth: String,
    /// A new password (only sent when typed; never sent back).
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub git_repo: String,
    #[serde(default)]
    pub git_branch: String,
    #[serde(default)]
    pub notes: String,
}

#[cfg(feature = "ssr")]
async fn golive_site(st: &crate::server::AppState, site: Option<String>) -> Result<String, ServerFnError> {
    st.site.resolve_site(site.as_deref()).await.map_err(ServerFnError::new)
}

/// Whether this page is running in the desktop app's own window (the trusted
/// native host). Browsers on the same machine always get `false`.
#[server]
pub async fn native_host() -> Result<bool, ServerFnError> {
    // No sign-in needed: it only describes the caller's own window (the sign-in
    // pages use it to hide passkeys, which the desktop webview can't offer).
    let st = ctx::state()?;
    Ok(crate::native::is_native(&st, &ctx::headers().await))
}

/// The brand's working folder on this Mac: (current, suggested for the business, app window).
#[server]
pub async fn get_working_folder(business: String) -> Result<(Option<String>, String, bool), ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let native = crate::native::is_native(&st, &ctx::headers().await);
    let now = crate::folder::get(&st.site).await.map(|p| p.display().to_string());
    let name = if business.trim().is_empty() { st.brand.read().await.name.clone() } else { business };
    Ok((now, crate::folder::suggested(&name), native))
}

/// The Mac's folder picker, in the app window only. `None` when cancelled.
#[server]
pub async fn pick_working_folder(start: String) -> Result<Option<String>, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    if !crate::native::is_native(&st, &ctx::headers().await) {
        return Err(ServerFnError::new("Choosing a folder works in the Juggernaught app."));
    }
    crate::folder::pick(&start).await.map_err(ServerFnError::new)
}

/// Set the working folder (made if missing; approved files are copied in).
#[server]
pub async fn set_working_folder(path: String) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::folder::set(&st.site, &user, &path).await.map_err(ServerFnError::new)
}

/// Show the working folder in Finder (app window only).
#[server]
pub async fn reveal_working_folder() -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    if !crate::native::is_native(&st, &ctx::headers().await) {
        return Err(ServerFnError::new("Opening the folder works in the Juggernaught app."));
    }
    crate::folder::reveal(&st.site).await.map_err(ServerFnError::new)
}

/// Haru live voice in the app window: (shown, usable, why not).
#[server]
pub async fn haru_status() -> Result<(bool, bool, String), ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    if !crate::native::is_native(&st, &ctx::headers().await) {
        return Ok((false, false, String::new()));
    }
    Ok(match crate::haru::status(&st.cfg) {
        Ok(()) => (true, true, String::new()),
        Err(why) => (true, false, why),
    })
}

/// Voice input in the chat: shown only in the desktop window (`native`), and
/// usable there when a local speech-to-text engine was found (`reason` says why not).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SpeechInput {
    pub native: bool,
    pub available: bool,
    pub reason: String,
}

#[server]
pub async fn get_speech_input() -> Result<SpeechInput, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    if !crate::native::is_native(&st, &ctx::headers().await) {
        return Ok(SpeechInput::default());
    }
    let reason = st.speech.unavailable_reason();
    Ok(SpeechInput { native: true, available: reason.is_none(), reason: reason.unwrap_or_default() })
}

#[server]
pub async fn go_live(site: Option<String>) -> Result<GoLiveView, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    let site = golive_site(&st, site).await?;
    Ok(crate::golive::view(&st.site, &site).await)
}

#[server]
pub async fn go_live_hosting(site: Option<String>, hosting: HostingInput) -> Result<GoLiveView, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    let site = golive_site(&st, site).await?;
    crate::golive::set_hosting(&st.site, &site, &hosting).await.map_err(ServerFnError::new)
}

/// Log in to the site's server and check the web folder can be written.
#[server]
pub async fn go_live_test_server(site: Option<String>) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    let site = golive_site(&st, site).await?;
    crate::hosting::test(&st.site, &site).await.map_err(ServerFnError::new)
}

#[server]
pub async fn go_live_forget_server_key(site: Option<String>) -> Result<GoLiveView, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    let site = golive_site(&st, site).await?;
    crate::golive::forget_server_key(&st.site, &site).await.map_err(ServerFnError::new)
}

/// Start another website (its own pages, domain and hosting). Returns its id.
#[server]
pub async fn create_site(name: String) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    crate::golive::create_site(&st.site, &name).await.map_err(ServerFnError::new)
}

// ---------------------------------------------------------------- overview + chat

/// (provider label, checked at, answer)
#[cfg(feature = "ssr")]
type Health = (String, i64, Result<String, String>);
#[cfg(feature = "ssr")]
static HEALTH: std::sync::Mutex<Option<Health>> = std::sync::Mutex::new(None);

/// The provider's health, remembered briefly: checking a CLI provider starts a
/// process (`claude --version`), and every page asks for it.
#[cfg(feature = "ssr")]
async fn provider_health(p: &std::sync::Arc<dyn jugg_ai::Provider>) -> Result<String, String> {
    let key = p.label();
    let now = jugg_core::now_unix();
    if let Some((k, at, r)) = HEALTH.lock().ok().and_then(|g| g.clone()) {
        if k == key && now - at < if r.is_ok() { 120 } else { 10 } {
            return r;
        }
    }
    let r = p.health().await.map_err(|e| e.to_string());
    if let Ok(mut g) = HEALTH.lock() {
        *g = Some((key, now, r.clone()));
    }
    r
}

/// Forget the remembered health (the provider or its key just changed).
#[cfg(feature = "ssr")]
pub fn forget_provider_health() {
    if let Ok(mut g) = HEALTH.lock() {
        *g = None;
    }
}

#[server]
pub async fn get_overview() -> Result<Overview, ServerFnError> {
    let st = ctx::state()?;
    let setup_complete = st.owner_exists.load(std::sync::atomic::Ordering::Relaxed);
    let signed_in = ctx::user(&st).await.is_ok();
    let brand = st.brand.read().await.name.clone();
    if !signed_in {
        return Ok(Overview { business: brand, has_logo: false, setup_complete, signed_in, provider: String::new(), provider_ready: false, suggestions: vec![], go_live_needs_you: false, theme_switch: false });
    }
    let provider = st.provider().await;
    let provider_ready = provider_health(&provider).await.is_ok();
    let (has_logo, has_dark) = {
        let b = st.brand.read().await;
        (b.logo.mark_asset.is_some(), !b.dark.is_empty())
    };
    Ok(Overview {
        theme_switch: !has_logo || has_dark,
        business: brand,
        has_logo,
        setup_complete,
        signed_in,
        provider: provider.label(),
        provider_ready,
        suggestions: crate::server::suggestions(&st, setup_complete, provider_ready).await,
        go_live_needs_you: false,
    })
}

#[server]
pub async fn start_turn(conversation_id: Option<String>, text: String, tweak: Option<String>) -> Result<TurnTicket, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::server::start_turn(&st, &user, conversation_id, text, vec![], tweak).await.map_err(ServerFnError::new)
}

// ---------------------------------------------------------------- setup + sign-in

#[server]
pub async fn complete_setup(input: WizardInput) -> Result<SetupResult, ServerFnError> {
    let st = ctx::state()?;
    // Desktop: the tokenless development setup is for the app's own window only.
    if st.cfg.desktop && !crate::native::is_native(&st, &ctx::headers().await) {
        return Err(ServerFnError::new("Finish setup in the Juggernaught app."));
    }
    let (user, codes) = crate::server::complete_setup(&st, input).await.map_err(ServerFnError::new)?;
    let cookie = crate::server::new_session(&st, &user, "magic_link", &ctx::headers().await).await.map_err(ServerFnError::new)?;
    ctx::set_cookie(&cookie);
    Ok(SetupResult { recovery_codes: codes })
}

#[server]
/// Returns the link only in development, with no mail server, for a request from this
/// machine (so a local install can sign in without email). Otherwise `None`.
pub async fn request_magic_link(email: String) -> Result<Option<String>, ServerFnError> {
    let st = ctx::state()?;
    let ip = ctx::ip().await;
    if st.sign_in_blocked(&ip, None) {
        return Err(ServerFnError::new("Too many attempts. Try again in a few minutes."));
    }
    // Each request counts against the IP so the form can't be used to spam inboxes.
    st.sign_in_failed(&ip, None, "magic_link_requested");
    // Desktop: only the app's own window counts as "this machine"; a browser or
    // another local page reaching the port does not.
    let local = ip.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback()) && (!st.cfg.desktop || crate::native::is_native(&st, &ctx::headers().await));
    // Development, on this machine only: say plainly when the address isn't the owner's.
    if st.cfg.dev && local && jugg_auth::find_user_by_email(&st.pool, &st.ring, &email).await.ok().flatten().is_none() {
        return Err(ServerFnError::new("No account on this box uses that email. Change it with: juggernaught owner set-email you@example.com (development-only message)"));
    }
    let link = crate::server::request_magic_link(&st, &email).await;
    Ok(link.filter(|_| st.cfg.dev && local))
}

#[cfg(feature = "ssr")]
async fn code_login(email: String, code: String, kind: &'static str) -> Result<(), ServerFnError> {
    {
        let st = ctx::state()?;
        let ip = ctx::ip().await;
        let account = jugg_crypto::blind_index(&st.ring, jugg_auth::normalise_email(&email).as_bytes()).map_err(|e| ServerFnError::new(e.to_string()))?;
        if st.sign_in_blocked(&ip, Some(&account)) {
            return Err(ServerFnError::new("Too many attempts. Try again in 15 minutes."));
        }
        let user = jugg_auth::find_user_by_email(&st.pool, &st.ring, &email).await.ok().flatten();
        let ok = match &user {
            Some(u) if kind == "totp" => jugg_auth::totp::verify(&st.pool, &st.ring, u, &code).await.is_ok(),
            Some(u) => jugg_auth::recovery::redeem(&st.pool, u, &code).await.is_ok(),
            None => false,
        };
        match (ok, user) {
            (true, Some(u)) => {
                if let Ok(mut l) = st.limiter.lock() {
                    l.succeed(&format!("acct:{account}"));
                }
                let cookie = crate::server::new_session(&st, &u, kind, &ctx::headers().await).await.map_err(ServerFnError::new)?;
                ctx::set_cookie(&cookie);
                Ok(())
            }
            _ => {
                st.sign_in_failed(&ip, Some(&account), if kind == "totp" { "totp_invalid" } else { "recovery_invalid" });
                Err(ServerFnError::new("That code didn't work."))
            }
        }
    }
}

#[server]
pub async fn login_totp(email: String, code: String) -> Result<(), ServerFnError> {
    code_login(email, code, "totp").await
}

#[server]
pub async fn login_recovery(email: String, code: String) -> Result<(), ServerFnError> {
    code_login(email, code, "recovery").await
}

#[server]
pub async fn get_sign_in_methods() -> Result<MethodsView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    let e = |x: jugg_auth::AuthError| ServerFnError::new(x.to_string());
    let enc: Vec<u8> = jugg_db::sqlx::query_scalar("SELECT email_enc FROM users WHERE id = ?").bind(&user).fetch_one(&st.pool).await?;
    let email = jugg_crypto::open(&st.ring, &enc, format!("users:email:{user}").as_bytes()).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
    Ok(MethodsView {
        email,
        passkeys: jugg_auth::passkey::list(&st.pool, &user).await.map_err(e)?.into_iter().map(|(_, l, at)| format!("{l} · added {}", crate::pages::assets::day(at))).collect(),
        totp: jugg_auth::totp::is_active(&st.pool, &user).await.map_err(e)?,
        recovery_left: jugg_auth::recovery::remaining(&st.pool, &user).await.map_err(e)?,
    })
}

#[server]
pub async fn totp_begin() -> Result<TotpSetup, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    let issuer = format!("Juggernaught · {}", st.brand.read().await.name);
    let en = jugg_auth::totp::begin(&st.pool, &st.ring, &user, &issuer, "owner").await.map_err(|e| ServerFnError::new(e.to_string()))?;
    Ok(TotpSetup { qr_png_base64: en.qr_png_base64, secret: en.secret_base32 })
}

#[server]
pub async fn totp_confirm(code: String) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    jugg_auth::totp::confirm(&st.pool, &st.ring, &user, &code).await.map_err(|_| ServerFnError::new("That code didn't match. Check your phone's clock and try the newest code."))?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), &user, "totp.enabled", &serde_json::json!({})).await;
    Ok(())
}

#[server]
pub async fn regenerate_recovery_codes() -> Result<Vec<String>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    let codes = jugg_auth::recovery::regenerate(&st.pool, &user).await.map_err(|e| ServerFnError::new(e.to_string()))?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), &user, "recovery.regenerated", &serde_json::json!({})).await;
    Ok(codes)
}

// ---------------------------------------------------------------- intelligence

#[server]
pub async fn get_providers() -> Result<ProvidersView, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let row: Option<(String, String, Option<Vec<u8>>)> =
        jugg_db::sqlx::query_as("SELECT kind, config_json, secret_enc FROM providers WHERE id = 'active'").fetch_optional(&st.pool).await?;
    let p = st.provider().await;
    let health = provider_health(&p).await;
    let (kind, model, key) = match row {
        Some((k, c, s)) => (k, serde_json::from_str::<crate::server::ProviderConfig>(&c).ok().and_then(|c| c.model).unwrap_or_default(), s.is_some()),
        None => (format!("{:?}", p.kind()).to_lowercase(), String::new(), false),
    };
    Ok(ProvidersView {
        active_kind: kind,
        label: p.label(),
        ready: health.is_ok(),
        status: health.unwrap_or_else(|e| e),
        model,
        has_openrouter_key: key,
    })
}

#[server]
pub async fn save_provider_settings(kind: String, model: Option<String>, api_key: Option<String>) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    crate::server::save_provider(&st, &kind, model, api_key).await.map_err(ServerFnError::new)
}

// ---------------------------------------------------------------- panels

#[server]
pub async fn get_brand() -> Result<BrandView, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let b = st.brand.read().await.clone();
    let logo = match &b.logo.primary_asset {
        Some(id) => crate::assets::card(&st, id).await,
        None => None,
    };
    let logo_files = match &logo {
        Some(l) => crate::assets::logo_files(&st, &b.name, l).await,
        None => vec![],
    };
    let manual = crate::assets::brand_manual(&st, &b, &logo_files).await;
    Ok(BrandView {
        logo,
        logo_files,
        name: b.name.clone(),
        colors: b.colors.iter().map(|c| (c.slug.clone(), c.hex.clone(), c.usage.clone())).collect(),
        heading_font: b.typography.heading.family.clone(),
        body_font: b.typography.body.family.clone(),
        design_md: b.to_design_md(),
        manual,
        voice: voice_view(&b),
        voice_draft: crate::voice::pending(&st.site).await.map(|d| {
            let mut preview = b.clone();
            preview.voice = d.voice;
            VoiceDraftView { id: d.id, voice: voice_view(&preview), changes: d.changes, warnings: d.warnings, source: d.source, created_at: d.created_at }
        }),
    })
}

/// The owner's voice editor: store the edit as a proposal to review (nothing
/// changes until it's approved).
#[server]
pub async fn propose_voice(voice: VoiceView) -> Result<BrandView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let current = st.brand.read().await.clone();
    // Send only what the owner actually changed, compared with what the editor
    // showed them (defaults included), so an untouched field stays as it was.
    let shown = voice_view(&current);
    let mut patch = serde_json::Map::new();
    if voice.traits != shown.traits {
        patch.insert("traits".into(), serde_json::json!(voice.traits));
    }
    if voice.reading_level.trim() != shown.reading_level.trim() {
        patch.insert("reading_level".into(), serde_json::json!(voice.reading_level));
    }
    if voice.banned != shown.banned {
        patch.insert("banned_phrases".into(), serde_json::json!(voice.banned));
    }
    if voice.prefer != shown.prefer {
        patch.insert("prefer".into(), serde_json::json!(voice.prefer));
    }
    if voice.sample.trim() != shown.sample.trim() {
        patch.insert("sample".into(), serde_json::json!(voice.sample));
    }
    if voice.examples != shown.examples {
        patch.insert("examples".into(), serde_json::json!(voice.examples.iter().map(|(c, t)| serde_json::json!({ "channel": c, "text": t })).collect::<Vec<_>>()));
    }
    if patch.is_empty() {
        return Err(ServerFnError::new("Nothing changed in the voice."));
    }
    let mut next = current.clone();
    let (changes, warnings) = jugg_brand::edit::apply_edit(&mut next, &serde_json::json!({ "voice": patch })).map_err(ServerFnError::new)?;
    crate::voice::propose(&st.site, &next, changes, warnings, "owner", &user).await.map_err(ServerFnError::new)?;
    get_brand().await
}

/// The owner's own writing (private, sealed): what the samples list shows.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WritingView {
    /// (id, label, words, reading grade, added at)
    pub samples: Vec<(String, String, i64, Option<f64>, i64)>,
    /// Reading level across everything, weighted by length.
    pub grade: Option<f64>,
}

/// One picked sentence: which sample, which sentence, which channel.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExcerptPick {
    pub sample: String,
    pub index: usize,
    pub channel: String,
}

#[server]
pub async fn writing_samples() -> Result<WritingView, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    Ok(WritingView { samples: crate::writing_samples::list(&st).await.map_err(ServerFnError::new)?, grade: crate::writing_samples::overall_grade(&st).await })
}

#[server]
pub async fn add_writing_sample(label: String, body: String) -> Result<WritingView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::writing_samples::add(&st, &user, &label, &body).await.map_err(ServerFnError::new)?;
    writing_samples().await
}

#[server]
pub async fn writing_sample_sentences(id: String) -> Result<Vec<String>, ServerFnError> {
    let st = ctx::state()?;
    ctx::owner(&st).await?;
    crate::writing_samples::sentences(&st, &id).await.map_err(ServerFnError::new)
}

#[server]
pub async fn remove_writing_sample(id: String) -> Result<WritingView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::writing_samples::remove(&st, &user, &id).await.map_err(ServerFnError::new)?;
    writing_samples().await
}

/// Picked sentences (and/or a reading level) become a voice proposal to approve.
#[server]
pub async fn propose_from_writing(picks: Vec<ExcerptPick>, reading_level: Option<String>) -> Result<BrandView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let picks: Vec<(String, usize, String)> = picks.into_iter().map(|p| (p.sample, p.index, p.channel)).collect();
    crate::writing_samples::propose(&st, &user, &picks, reading_level).await.map_err(ServerFnError::new)?;
    get_brand().await
}

#[server]
pub async fn approve_voice(id: String) -> Result<BrandView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::voice::approve(&st.site, &id, &user).await.map_err(ServerFnError::new)?;
    get_brand().await
}

#[server]
pub async fn discard_voice(id: String) -> Result<BrandView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::voice::discard(&st.site, &id, &user).await.map_err(ServerFnError::new)?;
    get_brand().await
}

#[server]
pub async fn get_security() -> Result<SecurityView, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(crate::server::security_view(&st).await)
}

#[server]
pub async fn get_standards() -> Result<StandardsView, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(StandardsView {
        rules: jugg_web::RULES.iter().map(|r| (r.id.to_string(), format!("{:?}", r.level).to_lowercase(), r.chat_overridable, r.why.to_string())).collect(),
    })
}

#[server]
pub async fn get_tools() -> Result<Vec<ToolView>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(st.registry.specs().into_iter().map(|s| ToolView { name: s.name, description: s.description, risk: format!("{:?}", s.risk).to_lowercase(), available: true }).collect())
}

/// The pinned creative suite and whether each app is ready on this box.
#[server]
pub async fn get_suite() -> Result<Vec<SuiteTool>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let lock = std::fs::read_to_string(st.cfg.tools_dir.join("tools.lock.toml")).ok().and_then(|s| jugg_tools::lock::ToolsLock::parse(&s).ok()).unwrap_or_else(jugg_tools::lock::ToolsLock::embedded);
    let what = |n: &str| match n {
        "photocraft" => "PhotoCraft · photo editing (crop, adjust, layers, PSD)",
        "vectorcraft" => "VectorCraft · vector layouts to PDF, SVG and PNG",
        "pdfcraft" => "PdfCraft · combining and editing PDFs",
        "hyperframes" => "HyperFrames · video from HTML (social clips, explainers)",
        "impeccable" => "Impeccable · design quality checks",
        "kokoros" => "Kokoro · voice-overs (text to speech)",
        "open-design" => "open-design · brand design systems",
        "google-fonts" => "Google Fonts · your brand's typefaces",
        _ => "",
    };
    Ok(jugg_tools::install::status(&lock, &st.cfg.tools_dir)
        .into_iter()
        .map(|t| {
            let locked = lock.tool.get(&t.name);
            let state = match locked.map(|l| l.install.as_str()) {
                _ if t.installed => "ready",
                Some("unavailable") if t.name == "open-design" => "not_needed",
                Some("unavailable") => "later",
                _ => "missing",
            };
            SuiteTool { what: what(&t.name).to_string(), name: t.name, version: t.version, state: state.into(), note: t.note }
        })
        .collect())
}

// ---------------------------------------------------------------- assets

#[server]
pub async fn list_assets(kind: Option<String>, query: Option<String>) -> Result<Vec<AssetCard>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(crate::assets::list(&st, kind, query).await)
}

#[server]
pub async fn decide_asset(id: String, approve: bool, reason: Option<String>) -> Result<AssetCard, ServerFnError> {
    let st = ctx::state()?;
    // Approving, publishing and rolling back are the owner's decisions.
    let user = ctx::owner(&st).await?;
    crate::assets::decide(&st, &user, &id, approve, reason).await.map_err(ServerFnError::new)
}

/// After the owner approves a logo image: vectorize it and make the full file set.
#[server]
pub async fn finish_logo(id: String) -> Result<Vec<AssetCard>, ServerFnError> {
    let st = ctx::state()?;
    // Approving, publishing and rolling back are the owner's decisions.
    let user = ctx::owner(&st).await?;
    let (_, ids) = crate::studio::finish_logo(&st.site, &user, &id).await.map_err(ServerFnError::new)?;
    Ok(crate::studio::cards(&st, &ids).await)
}

/// Make an approved picture the brand's logo: it becomes a logo and gets the
/// full logo file set (vector, print, PNG, WebP), and the brand uses it.
#[server]
pub async fn use_as_logo(id: String) -> Result<Vec<AssetCard>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let row: Option<(String, String, String)> = jugg_db::sqlx::query_as("SELECT kind, status, mime FROM assets WHERE id = ? AND discarded_at IS NULL").bind(&id).fetch_optional(&st.pool).await?;
    let (kind, status, mime) = row.ok_or_else(|| ServerFnError::new("That image is no longer in Assets."))?;
    if !mime.starts_with("image/") {
        return Err(ServerFnError::new("Only a picture can become the logo."));
    }
    if status != "final" {
        return Err(ServerFnError::new("Approve it first: only an approved image can become the logo."));
    }
    if kind != "logo" && kind != "logo_vector" {
        jugg_db::sqlx::query("UPDATE assets SET kind = 'logo' WHERE id = ?").bind(&id).execute(&st.pool).await?;
        // A logo isn't a style reference for pictures.
        jugg_db::sqlx::query("DELETE FROM style_refs WHERE asset_id = ?").bind(&id).execute(&st.pool).await?;
        let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), &user, "asset.used_as_logo", &serde_json::json!({ "id": id, "was": kind })).await;
    }
    let (_, ids) = crate::studio::finish_logo(&st.site, &user, &id).await.map_err(ServerFnError::new)?;
    Ok(crate::studio::cards(&st, &ids).await)
}

#[server]
pub async fn list_jobs() -> Result<Vec<JobView>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(crate::assets::jobs(&st).await)
}

// ---------------------------------------------------------------- website + approvals

/// Stop a running chat reply. What it wrote and made so far is kept.
#[server]
pub async fn cancel_turn(turn: String) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::server::cancel_turn(&st, &user, &turn).await.map_err(ServerFnError::new)
}

#[server]
pub async fn decide_approval(id: String, approve: bool) -> Result<ApprovalView, ServerFnError> {
    let st = ctx::state()?;
    // Approving, publishing and rolling back are the owner's decisions.
    let user = ctx::owner(&st).await?;
    crate::site::decide_approval(&st, &user, &id, approve).await.map_err(ServerFnError::new)
}

#[server]
pub async fn get_site(site: Option<String>) -> Result<SiteView, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let site = st.site.resolve_site(site.as_deref()).await.map_err(ServerFnError::new)?;
    let pages = st.site.pages(&site).await.into_iter().map(|(p, s, _)| (p.slug, p.title, s)).collect();
    let deploys: Vec<(String, String, i64)> = jugg_db::sqlx::query_as("SELECT id, status, created_at FROM site_deploys WHERE site_id = ? ORDER BY created_at DESC LIMIT 10").bind(&site).fetch_all(&st.pool).await?;
    let overrides: Vec<(String, String, String)> = jugg_db::sqlx::query_as("SELECT rule, target, reason FROM standards_overrides WHERE revoked_at IS NULL ORDER BY created_at DESC LIMIT 20").fetch_all(&st.pool).await?;
    let sites = crate::golive::sites(&st.site).await.into_iter().map(|(id, name, host)| (id, name, host.unwrap_or_default())).collect();
    let hosting: Option<String> = jugg_db::sqlx::query_scalar("SELECT hosting FROM sites WHERE id = ?").bind(&site).fetch_optional(&st.pool).await?.flatten();
    let mut copy = Vec::new();
    for (page, _, _) in st.site.pages(&site).await {
        if let Some(r) = crate::copy_review::latest(&st.site, "page", &crate::copy_review::page_target(&site, &page.slug)).await {
            let v = serde_json::to_value(&page).unwrap_or_default();
            let view = copy_view(&r, Some(&v));
            // Show what still needs deciding, and notes worth a look.
            if view.items.iter().any(|i| i.decision == "open" || i.decision == "note") {
                copy.push((page.slug.clone(), view));
            }
        }
    }
    Ok(SiteView {
        copy,
        preview: if site == crate::site::MAIN { "/_preview/".into() } else { format!("/_preview/@{site}/") },
        public_url: st.site.url_of(&site).await,
        live: deploys.iter().any(|d| d.1 == "live"),
        pages,
        deploys,
        submissions: crate::site::submissions(&st).await,
        overrides,
        site,
        sites,
        hosting: hosting.unwrap_or_default(),
    })
}

/// The owner says where an image they added is from: own | licensed | ai.
#[server]
pub async fn set_asset_rights(id: String, rights: String) -> Result<AssetCard, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    if !["own", "licensed", "ai"].contains(&rights.as_str()) {
        return Err(ServerFnError::new("Choose yours, licensed or made with AI."));
    }
    jugg_db::sqlx::query("UPDATE assets SET rights = ? WHERE id = ?").bind(&rights).bind(&id).execute(&st.pool).await?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), &user, "asset.rights_declared", &serde_json::json!({ "id": id, "rights": rights })).await;
    crate::assets::card(&st, &id).await.ok_or_else(|| ServerFnError::new("Asset not found."))
}

/// Accept or decline one copy suggestion. Accepting one on a post remakes the
/// post with those words as a tweak (returned); the original stays until settled.
#[server]
pub async fn decide_copy(review: String, item: String, accept: bool) -> Result<Vec<AssetCard>, ServerFnError> {
    let st = ctx::state()?;
    // Approving, publishing and rolling back are the owner's decisions.
    let user = ctx::owner(&st).await?;
    let kind: Option<(String, String)> = jugg_db::sqlx::query_as("SELECT target_kind, target FROM copy_reviews WHERE id = ?").bind(&review).fetch_optional(&st.pool).await?;
    let (kind, target) = kind.ok_or_else(|| ServerFnError::new("That review is gone."))?;
    if kind == "page" {
        crate::copy_review::decide_page(&st.site, &review, &item, accept, &user).await.map_err(ServerFnError::new)?;
        return Ok(vec![]);
    }
    let Some(recipe) = crate::copy_review::decide_asset(&st.site, &review, &item, accept, &user).await.map_err(ServerFnError::new)? else { return Ok(vec![]) };
    match crate::assets::remake(&st, &target, recipe).await {
        Ok(made) if !made.is_empty() => Ok(made),
        failed => {
            // Nothing was made: the suggestion stays open to try again.
            crate::copy_review::reopen(&st.site, &review, &item).await;
            Err(ServerFnError::new(failed.err().unwrap_or_else(|| "The post couldn't be remade.".into())))
        }
    }
}

/// Ask the connected AI for a rewrite of one field (becomes another suggestion).
#[server]
pub async fn ai_rewrite_copy(review: String, item: String) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::copy_review::ai_rewrite(&st, &review, &item, &user).await.map_err(ServerFnError::new)
}

/// The owner pressing Publish in the Website panel is the approval.
#[server]
pub async fn publish_site(site: Option<String>) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    // Approving, publishing and rolling back are the owner's decisions.
    let user = ctx::owner(&st).await?;
    let site = st.site.resolve_site(site.as_deref()).await.map_err(ServerFnError::new)?;
    st.site.publish(&site, &user).await.map_err(ServerFnError::new)
}

/// The owner chose to publish despite standards that allow an override.
#[server]
pub async fn publish_site_anyway(site: Option<String>) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let site = st.site.resolve_site(site.as_deref()).await.map_err(ServerFnError::new)?;
    st.site.publish_with(&site, &user, true).await.map_err(ServerFnError::new)
}

/// Hide an asset from the library (or bring it back).
#[server]
pub async fn rename_asset(id: String, title: String) -> Result<AssetCard, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::assets::rename(&st, &user, &id, &title).await.map_err(ServerFnError::new)
}

/// After approving a tweak: replace the original, or keep both.
#[server]
pub async fn settle_tweak(id: String, replace: bool) -> Result<AssetCard, ServerFnError> {
    let st = ctx::state()?;
    // Approving, publishing and rolling back are the owner's decisions.
    let user = ctx::owner(&st).await?;
    crate::assets::settle_tweak(&st, &user, &id, replace).await.map_err(ServerFnError::new)
}

/// One asset's card (for the chat's tweak banner).
#[server]
pub async fn get_asset_card(id: String) -> Result<AssetCard, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    crate::assets::card(&st, &id).await.ok_or_else(|| ServerFnError::new("That asset is gone."))
}

#[server]
pub async fn discard_asset(id: String, undo: bool) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::assets::discard(&st, &user, &id, undo).await.map_err(ServerFnError::new)
}

#[server]
pub async fn rollback_site(site: Option<String>) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    // Approving, publishing and rolling back are the owner's decisions.
    let user = ctx::owner(&st).await?;
    let site = st.site.resolve_site(site.as_deref()).await.map_err(ServerFnError::new)?;
    st.site.rollback(&site, &user).await.map_err(ServerFnError::new)
}

// ---------------------------------------------------------------- brand studio

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogoConceptView {
    pub key: String,
    pub label: String,
    /// SVG as a data URI (inert in <img>).
    pub image: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BrandKitView {
    pub summary: String,
    pub assets: Vec<AssetCard>,
}

#[server]
pub async fn logo_concept_previews() -> Result<Vec<LogoConceptView>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let b = st.brand.read().await.clone();
    let _ = st.site.fonts(&b).await; // brand fonts on disk before drawing
    let list = tokio::task::spawn_blocking(move || crate::studio::concepts_preview(&b)).await.map_err(|e| ServerFnError::new(e.to_string()))?.map_err(ServerFnError::new)?;
    Ok(list.into_iter().map(|(key, label, image)| LogoConceptView { key, label, image }).collect())
}

#[server]
pub async fn adopt_logo_concept(concept: String) -> Result<BrandKitView, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let c = crate::studio::parse_concept(&concept).ok_or_else(|| ServerFnError::new("Unknown logo concept."))?;
    let (summary, ids) = crate::studio::adopt(&st.site, c).await.map_err(ServerFnError::new)?;
    Ok(BrandKitView { summary, assets: crate::studio::cards(&st, &ids).await })
}

#[server]
pub async fn image_settings() -> Result<(bool, String), ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(match crate::studio::image_key(&st.site).await {
        Some((_, model)) => (true, model),
        None => (false, "gpt-image-1".into()),
    })
}

#[server]
pub async fn save_image_settings(key: Option<String>, model: Option<String>) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::studio::save_image_key(&st.site, key, model).await.map_err(ServerFnError::new)?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), &user, "provider.images_changed", &serde_json::json!({})).await;
    Ok(())
}

// ------------------------------------------------------------------ media engines (images, video, voice)

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MediaView {
    /// chatgpt | openai | openrouter
    pub image_engine: String,
    pub openrouter_image_model: String,
    pub video_enabled: bool,
    pub video_model: String,
    /// kokoro | elevenlabs
    pub voice_engine: String,
    pub eleven_voice: String,
    pub eleven_model: String,
    pub has_openrouter_key: bool,
    pub has_eleven_key: bool,
    pub has_openai_key: bool,
    pub codex_ready: bool,
}

#[cfg(feature = "ssr")]
async fn media_view(st: &crate::server::AppState) -> MediaView {
    let s = crate::media::settings(&st.site).await;
    MediaView {
        image_engine: s.image_engine,
        openrouter_image_model: s.openrouter_image_model,
        video_enabled: s.video_enabled,
        video_model: s.video_model,
        voice_engine: s.voice_engine,
        eleven_voice: s.eleven_voice,
        eleven_model: s.eleven_model,
        has_openrouter_key: crate::media::openrouter_key(&st.site).await.is_some(),
        has_eleven_key: crate::media::eleven_key(&st.site).await.is_some(),
        has_openai_key: crate::studio::image_key(&st.site).await.is_some(),
        codex_ready: crate::images::codex_ready(&st.cfg).await,
    }
}

#[server]
pub async fn media_settings() -> Result<MediaView, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(media_view(&st).await)
}

/// Save the media choices; keys are optional (blank keeps the saved one).
#[server]
pub async fn save_media_settings(settings: MediaView, openrouter_key: Option<String>, eleven_key: Option<String>) -> Result<MediaView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let pick = |v: &str, ok: &[&str], d: &str| if ok.contains(&v) { v.to_string() } else { d.to_string() };
    let model = |m: &str| m.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | ':')).take(120).collect::<String>();
    let s = crate::media::MediaSettings {
        image_engine: pick(&settings.image_engine, &["chatgpt", "openai", "openrouter"], "chatgpt"),
        openrouter_image_model: model(&settings.openrouter_image_model),
        video_enabled: settings.video_enabled,
        video_model: model(&settings.video_model),
        voice_engine: pick(&settings.voice_engine, &["kokoro", "elevenlabs"], "kokoro"),
        eleven_voice: settings.eleven_voice.chars().filter(|c| c.is_ascii_alphanumeric()).take(64).collect(),
        eleven_model: model(&settings.eleven_model),
    };
    if let Some(k) = openrouter_key.filter(|k| !k.trim().is_empty()) {
        crate::media::save_key(&st.site, "openrouter_media", "OpenRouter (images and video)", &k).await.map_err(ServerFnError::new)?;
    }
    if let Some(k) = eleven_key.filter(|k| !k.trim().is_empty()) {
        crate::media::save_key(&st.site, "elevenlabs", "ElevenLabs", &k).await.map_err(ServerFnError::new)?;
    }
    crate::media::save_settings(&st.site, &s).await.map_err(ServerFnError::new)?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), &user, "provider.media_changed", &serde_json::json!({ "images": s.image_engine, "video": s.video_enabled, "voice": s.voice_engine })).await;
    Ok(media_view(&st).await)
}

/// The choices for a model dropdown: claude_code_cli, codex_cli, openrouter,
/// openai_images, openrouter_images, openrouter_video, elevenlabs_voices, elevenlabs_models.
#[server]
pub async fn model_options(kind: String) -> Result<Vec<(String, String)>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(crate::media::catalogue(&st.site, &kind).await)
}

// ------------------------------------------------------------------ image generation (ChatGPT default)


/// An image the owner makes in their own ChatGPT and drops back into the chat.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HandoffView {
    pub id: String,
    pub title: String,
    /// The exact text to send in ChatGPT (brand rules included).
    pub prompt: String,
    pub shape: String,
    /// https://chatgpt.com/?q=… with the prompt filled in.
    pub open_url: String,
    /// waiting | making (Codex is on it) | done
    pub status: String,
    pub asset: Option<AssetCard>,
    /// Why the last automatic attempt failed.
    pub note: Option<String>,
    /// An OpenAI API key is saved, so "make it with the API" is offered.
    pub api_key_set: bool,
    /// Codex is signed in with the owner's ChatGPT, so images are made automatically.
    pub codex_ready: bool,
    /// The finished image's file name in the chat's job folder (for the agent's tools).
    #[serde(default)]
    pub file: Option<String>,
    /// Reference images to attach when making it by hand: (title, file url).
    #[serde(default)]
    pub refs: Vec<(String, String)>,
}

#[server]
pub async fn handoff_use_api(id: String) -> Result<HandoffView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::images::make_with_api(&st, &user, &id).await.map_err(ServerFnError::new)
}

#[server]
pub async fn handoff_status(id: String) -> Result<HandoffView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::images::status(&st, &user, &id).await.map_err(ServerFnError::new)
}

#[server]
pub async fn handoff_retry_codex(id: String) -> Result<HandoffView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::images::retry_codex(&st, &user, &id).await.map_err(ServerFnError::new)
}

/// Settings: is Codex signed in with ChatGPT for automatic images?
#[server]
pub async fn codex_images_ready() -> Result<bool, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(crate::images::codex_ready(&st.cfg).await)
}








// ---------------------------------------------------------------- brand discovery

/// One interview screen (mirrors `jugg_brand::discovery::Step`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StepView {
    /// lever | pick | text
    pub kind: String,
    pub id: String,
    pub ask: String,
    pub left: String,
    pub left_hint: String,
    pub right: String,
    pub right_hint: String,
    pub left_icon: String,
    pub right_icon: String,
    /// (key, label, hint, icon) for picks.
    #[serde(default)]
    pub options: Vec<(String, String, String, String)>,
    /// What the answer decides, shown under the question.
    #[serde(default)]
    pub why: String,
    /// Text questions: helper line, placeholder, tappable example answers.
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default)]
    pub chips: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DiscoveryAnswers {
    pub name: String,
    #[serde(default)]
    pub what: String,
    // Empty lists vanish in form encoding: default them.
    #[serde(default)]
    pub levers: Vec<(String, i8)>,
    #[serde(default)]
    pub picks: Vec<(String, String)>,
    #[serde(default)]
    pub text: Vec<(String, String)>,
    #[serde(default)]
    pub avoid: String,
    /// (reference id, what they like about it).
    #[serde(default)]
    pub refs: Vec<(String, String)>,
    #[serde(default)]
    pub refs_note: String,
    /// Where they trade (town, region or "online"): steers the competitor research.
    #[serde(default)]
    pub location: String,
}

/// A competitor the research found.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CompetitorView {
    pub name: String,
    #[serde(default)]
    pub look: String,
    #[serde(default)]
    pub position: String,
}

/// The strategy brief written from the interview.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct BriefView {
    pub audience: String,
    pub need: String,
    pub alternative: String,
    pub edge: String,
    pub positioning: String,
    pub promise: String,
    pub values: Vec<String>,
    /// ai | answers
    pub source: String,
    /// Who they're up against, and how the brand stands apart.
    #[serde(default)]
    pub competitors: Vec<CompetitorView>,
    #[serde(default)]
    pub stand_out: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SwatchView {
    pub slug: String,
    pub hex: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MarkView {
    /// queued | making | done | failed
    pub status: String,
    pub url: Option<String>,
    pub note: Option<String>,
    /// The image request, for bringing back an image made in ChatGPT by hand.
    #[serde(default)]
    pub handoff: String,
    /// Opens ChatGPT with this drawing's prompt filled in.
    #[serde(default)]
    pub chatgpt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DirectionView {
    pub id: String,
    pub title: String,
    pub archetype: String,
    pub concept: String,
    pub palette: Vec<SwatchView>,
    pub heading_font: String,
    pub body_font: String,
    pub traits: Vec<String>,
    pub why: Vec<String>,
    pub voice_line: String,
    /// data: URLs (outlined SVG, no fonts needed).
    pub logo: Option<String>,
    pub reversed: Option<String>,
    pub icon: Option<String>,
    pub sample: Option<String>,
    pub mark: Option<MarkView>,
    /// How the colours relate ("Complementary", "Triad", ...).
    #[serde(default)]
    pub scheme: String,
    /// "illustration" or "photo".
    #[serde(default)]
    pub imagery_lead: String,
    /// The suggested photo direction or custom illustration style.
    #[serde(default)]
    pub imagery: String,
    #[serde(default)]
    pub imagery_why: String,
    #[serde(default)]
    pub icon_style: String,
    /// The idea the mark is built on.
    #[serde(default)]
    pub motif: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiscoveryView {
    pub id: String,
    pub name: String,
    pub round: u32,
    /// open | accepted
    pub status: String,
    pub chosen: Option<String>,
    pub directions: Vec<DirectionView>,
    /// (key, label) feedback nudges.
    pub nudges: Vec<(String, String)>,
    /// codex | api | off: who can draw AI marks.
    pub ai: String,
    /// icon (AI pictogram + the name in the brand font) | full (the complete AI logo).
    #[serde(default)]
    pub mark_mode: String,
    pub brief: Option<BriefView>,
    /// The owner's design references (image URLs and notes).
    #[serde(default)]
    pub refs: Vec<RefView>,
    /// The owner's swipe ratings: (direction id, 1 | -1, note).
    #[serde(default)]
    pub ratings: Vec<(String, i8, String)>,
}

/// A design reference the owner shared.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct RefView {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub note: String,
    /// Main colours found in it (#rrggbb).
    #[serde(default)]
    pub colours: Vec<String>,
}

/// Remove a design reference (before the directions are made).
#[server]
pub async fn remove_discovery_ref(id: String) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::discover::remove_ref(&st, &user, &id).await.map_err(ServerFnError::new)
}

/// Add (or remove) a dark mode version of the brand from the Brand page.
#[server]
pub async fn set_dark_mode(on: bool) -> Result<BrandView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let mut b = st.brand.read().await.clone();
    jugg_brand::edit::apply_edit(&mut b, &serde_json::json!({ "dark_mode": if on { "make" } else { "remove" } })).map_err(ServerFnError::new)?;
    crate::studio::save_brand(&st.site, &b).await.map_err(ServerFnError::new)?;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), &user, "brand.dark_mode", &serde_json::json!({ "on": on })).await;
    get_brand().await
}

/// The opening questions, plus what we already know (name, what they do) to prefill.
#[server]
pub async fn discovery_start_info() -> Result<(Vec<StepView>, String, String, Option<String>, bool), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    let steps = jugg_brand::discovery::seed_steps().into_iter().map(crate::discover::step_view).collect();
    let b = st.brand.read().await.clone();
    let what: Option<String> = jugg_db::sqlx::query_scalar("SELECT json_extract(value_json, '$.what_you_do') FROM settings WHERE key = 'business'").fetch_optional(&st.pool).await.ok().flatten().flatten();
    let name = if b.name == "Juggernaught" { String::new() } else { b.name.clone() };
    // A brand already chosen: the quiz runs again only as a Full Re-Brand.
    let accepted: i64 = jugg_db::sqlx::query_scalar("SELECT count(*) FROM brand_discoveries WHERE status = 'accepted'").fetch_one(&st.pool).await.unwrap_or(0);
    let has_brand = accepted > 0 || b.logo.primary_asset.is_some();
    Ok((steps, name, what.or(b.tagline).unwrap_or_default(), crate::discover::latest(&st, &user).await, has_brand))
}

#[cfg(feature = "ssr")]
fn answers_in(a: DiscoveryAnswers) -> jugg_brand::discovery::Answers {
    jugg_brand::discovery::Answers {
        name: a.name,
        what: a.what,
        levers: a.levers.into_iter().collect(),
        picks: a.picks.into_iter().collect(),
        text: a.text.into_iter().collect(),
        avoid: a.avoid,
        brief: None,
        // Colours are filled in by the server from the stored images.
        refs: a.refs.into_iter().map(|(id, note)| jugg_brand::discovery::Reference { id, note, colours: vec![] }).collect(),
        refs_note: a.refs_note,
        location: a.location,
        // Set by the server from its own research, never by the browser.
        research: None,
    }
}

/// After the opening questions: the rest of the interview, written for this business.
/// Returns (interview id, questions, "ai" | "standard").
#[server]
pub async fn discovery_questions(answers: DiscoveryAnswers) -> Result<(String, Vec<StepView>, String), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::discover::questions(&st, &user, answers_in(answers)).await.map_err(ServerFnError::new)
}

#[server]
pub async fn start_discovery(interview: Option<String>, answers: DiscoveryAnswers) -> Result<DiscoveryView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::discover::start(&st, &user, interview, answers_in(answers)).await.map_err(ServerFnError::new)
}

#[server]
pub async fn get_discovery(id: String) -> Result<DiscoveryView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::discover::get(&st, &user, &id).await.map_err(ServerFnError::new)
}

#[server]
/// `nudges` is comma-separated (an empty list doesn't survive form encoding).
pub async fn discovery_feedback(id: String, favourite: Option<String>, nudges: String, note: String) -> Result<DiscoveryView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    let fb = jugg_brand::discovery::Feedback { favourite, nudges: nudges.split(',').filter_map(|n| jugg_brand::discovery::Nudge::parse(n.trim())).collect(), note };
    crate::discover::feedback(&st, &user, &id, fb).await.map_err(ServerFnError::new)
}

#[server]
pub async fn draw_discovery_marks(id: String, direction: Option<String>) -> Result<DiscoveryView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::discover::draw_marks(&st, &user, &id, direction).await.map_err(ServerFnError::new)
}

#[server]
pub async fn set_discovery_mark_mode(id: String, mode: String) -> Result<DiscoveryView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::discover::set_mode(&st, &user, &id, &mode).await.map_err(ServerFnError::new)
}

/// A Brand Image Set's brief: where the images go, what they show, the look.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ImageSetBrief {
    #[serde(default)]
    pub uses: Vec<String>,
    #[serde(default)]
    pub subjects: String,
    #[serde(default)]
    pub graphics: String,
    /// The visual direction (suggested from the brand, editable).
    #[serde(default)]
    pub direction: String,
    /// Make the whole set in one of the owner's image categories (its id).
    #[serde(default)]
    pub category: Option<String>,
}

/// One entry on a set's list.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ImageSetItemView {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub position: i64,
    /// photo | illustration | graphic | texture
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub subject: String,
    /// square | landscape | portrait
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub quantity: i64,
    /// planned | queued | making | done | failed
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub note: String,
    /// Asset ids made for this entry.
    #[serde(default)]
    pub assets: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ImageSetView {
    pub id: String,
    pub title: String,
    /// draft | running | paused | done
    pub status: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub resume_at: Option<i64>,
    pub brief: ImageSetBrief,
    pub items: Vec<ImageSetItemView>,
}

/// The visual direction the brand sets for imagery (to start a set's brief).
#[server]
pub async fn image_set_direction() -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let brand = st.brand.read().await.clone();
    Ok(crate::image_sets::direction(&brand))
}

/// (id, title, status) of recent sets.
#[server]
pub async fn list_image_sets() -> Result<Vec<(String, String, String)>, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    Ok(crate::image_sets::list(&st, &user).await)
}

#[server]
pub async fn create_image_set(brief: ImageSetBrief) -> Result<ImageSetView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::image_sets::create(&st, &user, brief).await.map_err(ServerFnError::new)
}

#[server]
pub async fn get_image_set(id: String) -> Result<ImageSetView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::image_sets::get(&st, &user, &id).await.map_err(ServerFnError::new)
}

/// Replace the list before approval (items as JSON, so empty fields survive the form encoding).
#[server]
pub async fn save_image_set_items(id: String, items_json: String) -> Result<ImageSetView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let items: Vec<ImageSetItemView> = serde_json::from_str(&items_json).map_err(|e| ServerFnError::new(e.to_string()))?;
    crate::image_sets::save_items(&st, &user, &id, items).await.map_err(ServerFnError::new)
}

#[server]
pub async fn approve_image_set(id: String) -> Result<ImageSetView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::image_sets::approve(&st, &user, &id).await.map_err(ServerFnError::new)
}

/// Make (or retry, or add a variation of) one entry on its own.
#[server]
pub async fn generate_image_set_item(item: String) -> Result<ImageSetView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::image_sets::generate_item(&st, &user, &item).await.map_err(ServerFnError::new)
}

#[server]
pub async fn pause_image_set(id: String, pause: bool) -> Result<ImageSetView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::image_sets::set_paused(&st, &user, &id, pause).await.map_err(ServerFnError::new)
}

/// One icon in a set: its name, what it shows, and its picture (a data URL of a standalone SVG in the brand colours).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct IconView {
    pub name: String,
    pub title: String,
    pub svg: String,
}

#[server]
pub async fn icon_set_icons(id: String) -> Result<Vec<IconView>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    let icons = crate::icon_sets::icons(&st, &id).await.map_err(ServerFnError::new)?;
    use base64::Engine;
    Ok(icons.into_iter().map(|(name, title, svg)| IconView { name, title, svg: format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg.as_bytes())) }).collect())
}

/// Remove icons (names, comma-separated) from a set. Returns the new set's id.
#[server]
pub async fn remove_icons(id: String, names: String) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    let names: Vec<String> = names.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    crate::icon_sets::remove(&st, &user, &id, &names).await.map_err(ServerFnError::new)
}

/// Draw more icons for a set ("name: what it shows", one per line).
#[server]
pub async fn add_icons(id: String, text: String) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::icon_sets::add(&st, &user, &id, &text).await.map_err(ServerFnError::new)
}

/// One of the business's people, for signatures and business cards.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PersonView {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub website: String,
    #[serde(default)]
    pub address: String,
}

#[server]
pub async fn list_people() -> Result<Vec<PersonView>, ServerFnError> {
    let st = ctx::state()?;
    ctx::user(&st).await?;
    Ok(crate::people::list(&st.pool).await)
}

#[server]
pub async fn save_person(person: PersonView) -> Result<PersonView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::people::save(&st.pool, Some(&st.signer), &user, &person).await.map_err(ServerFnError::new)
}

#[server]
pub async fn remove_person(id: String) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::people::remove(&st.pool, Some(&st.signer), &user, &id).await.map_err(ServerFnError::new)
}

/// Five new logo options built on the current logo and what the owner asked for.
#[server]
pub async fn start_logo_tweak(request: String) -> Result<DiscoveryView, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::discover::tweak(&st, &user, &request).await.map_err(ServerFnError::new)
}

/// Rate something Juggernaught made, high (1) or low (-1), with a note on what's
/// good or what isn't; 0 clears it. `target` is "asset:<id>" or
/// "direction:<discovery>:<direction>".
#[server]
pub async fn rate(target: String, score: i8, note: String) -> Result<(), ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::user(&st).await?;
    crate::ratings::rate(&st, &user, &target, score, &note).await.map_err(ServerFnError::new)
}

#[server]
pub async fn accept_discovery(id: String, direction: String, dark: bool) -> Result<String, ServerFnError> {
    let st = ctx::state()?;
    let user = ctx::owner(&st).await?;
    crate::discover::accept(&st, &user, &id, &direction, dark).await.map_err(ServerFnError::new)
}
