//! Branded videos made from the brand's own approved images, rendered on this
//! machine with HyperFrames (HTML to MP4): no AI-generated footage, no keys.
//!
//! Each scene is an approved picture with a slow, varied camera move (push in,
//! pull back, pan), an optional headline in the brand's heading font and an
//! optional "sticker" (a brand graphic, icon or the logo) that pops in; scenes
//! crossfade. An end card carries the logo and a line. A voiceover, if asked
//! for, is read in the voice chosen in Settings and the scenes stretch to fit it.
//! HyperFrames installs itself on first use.

use crate::site::SiteEnv;
use async_trait::async_trait;
use jugg_core::{AssetKind, Risk};
use jugg_db::sqlx;
use jugg_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Most scenes in one video.
const MAX_SCENES: usize = 12;
/// Crossfade between scenes, seconds.
const FADE: f32 = 0.6;
/// The end card, seconds.
const END: f32 = 3.0;

/// One scene of the plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Project-relative image path (assets/sN.jpg).
    pub image: String,
    pub text: String,
    pub seconds: f32,
    /// Project-relative sticker path, if any.
    pub sticker: Option<String>,
}

/// Everything the composition needs, already copied into the project.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub width: u32,
    pub height: u32,
    pub scenes: Vec<Scene>,
    pub end_line: String,
    pub end_sub: String,
    /// Project-relative logo path.
    pub logo: Option<String>,
    /// End card on the dark ground (the reversed logo is used).
    pub end_dark: bool,
    /// Project-relative voiceover and its length.
    pub voice: Option<(String, f32)>,
    /// `@font-face` family for headings, with its project-relative file.
    pub font: Option<(String, String)>,
    pub ink: String,
    pub surface: String,
    pub primary: String,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Scene lengths stretched so the scenes (plus the end card) last at least as
/// long as the voiceover.
pub fn fit_to_voice(scenes: &mut [Scene], voice_secs: f32) {
    let shown: f32 = scenes.iter().map(|s| s.seconds).sum::<f32>() + END;
    if voice_secs + 0.5 > shown && !scenes.is_empty() {
        let extra = (voice_secs + 0.5 - shown) / scenes.len() as f32;
        for s in scenes.iter_mut() {
            s.seconds += extra;
        }
    }
}

/// Total length in seconds.
pub fn length(plan: &Plan) -> f32 {
    plan.scenes.iter().map(|s| s.seconds).sum::<f32>() + END
}

/// The HyperFrames composition (`index.html`).
pub fn compose(plan: &Plan) -> String {
    let (w, h) = (plan.width, plan.height);
    let portrait = h > w;
    let head = (w.min(h) as f32 * if portrait { 0.085 } else { 0.07 }).round();
    let family = plan.font.as_ref().map(|(f, _)| format!("'{f}', ")).unwrap_or_default();
    let face = plan.font.as_ref().map(|(f, file)| format!("@font-face {{ font-family: '{f}'; src: url('{file}'); font-display: block; }}")).unwrap_or_default();
    let total = length(plan);
    // Camera moves, varied scene to scene (scale from → to, x and y drift in %).
    const MOVES: [(f32, f32, f32, f32, f32, f32); 4] = [
        (1.0, 1.12, -2.0, 2.0, 0.0, 0.0),
        (1.14, 1.02, 2.0, -2.0, 0.0, 0.0),
        (1.08, 1.08, 0.0, 0.0, 3.0, -3.0),
        (1.02, 1.12, 0.0, 0.0, -1.5, 1.5),
    ];
    let mut html = String::new();
    let mut tl = String::new();
    let mut t = 0.0f32;
    for (i, s) in plan.scenes.iter().enumerate() {
        let n = i + 1;
        // Each scene overlaps the next by the crossfade (the last one, the end card).
        let dur = s.seconds + FADE;
        let z = 10 + n;
        let text = if s.text.trim().is_empty() { String::new() } else { format!(r##"<h1 id="s{n}-text">{}</h1>"##, esc(s.text.trim())) };
        let sticker = s.sticker.as_ref().map(|p| format!(r##"<img id="s{n}-sticker" class="sticker" src="{p}" alt="">"##)).unwrap_or_default();
        html.push_str(&format!(
            r##"
  <div id="s{n}" class="clip scene" data-start="{t:.2}" data-duration="{dur:.2}" data-track-index="{n}" style="z-index:{z}">
    <div id="s{n}-in" class="scene-in">
      <img id="s{n}-img" class="photo" src="{img}" alt="">
      <div class="shade"></div>
      {text}
      {sticker}
    </div>
  </div>"##,
            img = s.image
        ));
        let (s0, s1, x0, x1, y0, y1) = MOVES[i % MOVES.len()];
        if i > 0 {
            tl.push_str(&format!(r##"  tl.fromTo("#s{n}-in", {{ opacity: 0 }}, {{ opacity: 1, duration: {FADE}, ease: "none" }}, {t:.2});
"##));
        }
        tl.push_str(&format!(
            r##"  tl.fromTo("#s{n}-img", {{ scale: {s0}, xPercent: {x0}, yPercent: {y0} }}, {{ scale: {s1}, xPercent: {x1}, yPercent: {y1}, duration: {dur:.2}, ease: "none" }}, {t:.2});
"##
        ));
        if !text.is_empty() {
            tl.push_str(&format!(
                r##"  tl.fromTo("#s{n}-text", {{ opacity: 0, y: {dy} }}, {{ opacity: 1, y: 0, duration: 0.7, ease: "power3.out" }}, {at:.2});
"##,
                dy = (head * 0.5).round(),
                at = t + 0.35
            ));
        }
        if s.sticker.is_some() {
            tl.push_str(&format!(
                r##"  tl.fromTo("#s{n}-sticker", {{ opacity: 0, scale: 0.6, rotation: -8 }}, {{ opacity: 1, scale: 1, rotation: 0, duration: 0.6, ease: "back.out(2)" }}, {at:.2});
"##,
                at = t + 0.6
            ));
        }
        t += s.seconds;
    }
    // End card.
    let (bg, fg) = if plan.end_dark { (&plan.ink, &plan.surface) } else { (&plan.surface, &plan.ink) };
    let logo = plan.logo.as_ref().map(|p| format!(r##"<img id="end-logo" src="{p}" alt="">"##)).unwrap_or_default();
    let line = if plan.end_line.trim().is_empty() { String::new() } else { format!(r##"<h2 id="end-line">{}</h2>"##, esc(plan.end_line.trim())) };
    let sub = if plan.end_sub.trim().is_empty() { String::new() } else { format!(r##"<p id="end-sub">{}</p>"##, esc(plan.end_sub.trim())) };
    let end_z = 10 + plan.scenes.len() + 1;
    html.push_str(&format!(
        r##"
  <div id="end" class="clip" data-start="{t:.2}" data-duration="{END}" data-track-index="{tr}" style="z-index:{end_z}">
    <div id="end-in" class="end-in">
      {logo}
      {line}
      {sub}
    </div>
  </div>"##,
        tr = plan.scenes.len() + 1
    ));
    if !plan.scenes.is_empty() {
        tl.push_str(&format!(r##"  tl.fromTo("#end-in", {{ opacity: 0 }}, {{ opacity: 1, duration: {FADE}, ease: "none" }}, {t:.2});
"##));
    }
    if !logo.is_empty() {
        tl.push_str(&format!(r##"  tl.fromTo("#end-logo", {{ opacity: 0, scale: 0.85 }}, {{ opacity: 1, scale: 1, duration: 0.8, ease: "power3.out" }}, {:.2});
"##, t + 0.2));
    }
    if !line.is_empty() {
        tl.push_str(&format!(r##"  tl.fromTo("#end-line", {{ opacity: 0, y: 20 }}, {{ opacity: 1, y: 0, duration: 0.6, ease: "power3.out" }}, {:.2});
"##, t + 0.6));
    }
    if !sub.is_empty() {
        tl.push_str(&format!(r##"  tl.fromTo("#end-sub", {{ opacity: 0 }}, {{ opacity: 1, duration: 0.6, ease: "none" }}, {:.2});
"##, t + 0.9));
    }
    let audio = plan.voice.as_ref().map(|(p, _)| format!(r##"
  <audio id="voice" class="clip" data-start="0.3" data-track-index="{}" data-volume="1" src="{p}"></audio>"##, plan.scenes.len() + 2)).unwrap_or_default();
    format!(
        r##"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
  {face}
  html, body {{ margin: 0; background: {ink}; }}
  #root {{ position: relative; width: {w}px; height: {h}px; overflow: hidden; background: {ink}; font-family: {family}'Inter', sans-serif; }}
  .scene {{ position: absolute; inset: 0; overflow: hidden; }}
  .scene-in {{ position: absolute; inset: 0; }}
  .photo {{ position: absolute; inset: -7%; width: 114%; height: 114%; object-fit: cover; }}
  .shade {{ position: absolute; inset: 0; background: linear-gradient(180deg, rgba(0,0,0,0) 40%, rgba(0,0,0,.62) 100%); }}
  .scene h1 {{ position: absolute; left: 8%; right: 8%; bottom: {bottom}%; margin: 0; color: {surface}; font-size: {head}px; line-height: 1.08; font-weight: 700; text-wrap: balance; }}
  .sticker {{ position: absolute; top: 7%; right: 7%; width: {sticker}px; height: {sticker}px; object-fit: contain; filter: drop-shadow(0 6px 18px rgba(0,0,0,.35)); }}
  .end-in {{ position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: {gap}px; background: {bg}; color: {fg}; text-align: center; padding: 0 10%; }}
  #end-logo {{ max-width: {logo_w}px; max-height: {logo_h}px; object-fit: contain; }}
  #end-line {{ margin: 0; font-size: {line}px; line-height: 1.1; font-weight: 700; }}
  #end-sub {{ margin: 0; font-size: {subs}px; opacity: .85; color: {primary_or_fg}; }}
</style>
</head>
<body>
<script src="assets/gsap.min.js"></script>
<div id="root" data-composition-id="main" data-start="0" data-duration="{total:.2}" data-width="{w}" data-height="{h}">{html}{audio}
</div>
<script>
  const tl = gsap.timeline({{ paused: true }});
{tl}  window.__timelines["main"] = tl;
</script>
</body>
</html>
"##,
        ink = plan.ink,
        surface = plan.surface,
        bottom = if portrait { 14 } else { 10 },
        sticker = (w.min(h) as f32 * 0.2).round(),
        gap = (head * 0.45).round(),
        logo_w = (w as f32 * if portrait { 0.6 } else { 0.32 }).round(),
        logo_h = (h as f32 * 0.32).round(),
        line = (head * 0.8).round(),
        subs = (head * 0.42).round(),
        primary_or_fg = if plan.end_dark { fg } else { &plan.primary },
    )
}

/// Copy a picture into the project as a JPEG at most `max` px on its long side
/// (renders stay quick and self-contained). PNG with transparency (stickers,
/// logos) stays PNG.
fn place_image(src: &Path, dir: &Path, name: &str, max: u32, keep_alpha: bool) -> Result<String, String> {
    if src.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let file = format!("assets/{name}.svg");
        std::fs::copy(src, dir.join(&file)).map_err(|e| e.to_string())?;
        return Ok(file);
    }
    let img = image::open(src).map_err(|e| format!("couldn't read an image: {e}"))?;
    let img = if img.width().max(img.height()) > max { img.thumbnail(max, max) } else { img };
    if keep_alpha && img.color().has_alpha() {
        let file = format!("assets/{name}.png");
        img.save_with_format(dir.join(&file), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        return Ok(file);
    }
    let file = format!("assets/{name}.jpg");
    let rgb = image::DynamicImage::ImageRgb8(img.to_rgb8());
    let mut out = std::io::BufWriter::new(std::fs::File::create(dir.join(&file)).map_err(|e| e.to_string())?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 86).encode_image(&rgb).map_err(|e| e.to_string())?;
    Ok(file)
}

/// A picture's file, if it's an approved, kept raster or SVG image.
async fn picture(env: &SiteEnv, id: &str) -> Option<PathBuf> {
    let id = id.trim().trim_start_matches("asset:");
    let stored: String = sqlx::query_scalar("SELECT storage_path FROM assets WHERE id = ? AND status = 'final' AND discarded_at IS NULL AND mime LIKE 'image/%'")
        .bind(id)
        .fetch_optional(&env.pool)
        .await
        .ok()
        .flatten()?;
    if stored.contains('/') || stored.contains("..") {
        return None;
    }
    Some(env.cfg.assets_dir().join(stored)).filter(|p| p.is_file())
}

/// A picture made for this video (not yet approved, but it passed its style check).
async fn made_file(env: &SiteEnv, id: &str) -> Option<PathBuf> {
    let stored: String = sqlx::query_scalar("SELECT storage_path FROM assets WHERE id = ? AND discarded_at IS NULL AND mime LIKE 'image/%'").bind(id).fetch_optional(&env.pool).await.ok().flatten()?;
    if stored.contains('/') || stored.contains("..") {
        return None;
    }
    Some(env.cfg.assets_dir().join(stored)).filter(|p| p.is_file())
}

/// Approved pictures to fill scenes with: a category's reference and images
/// first (or the style references), then the newest approved photos and
/// illustrations.
async fn pool(env: &SiteEnv, category: Option<&str>) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let refs = crate::style_refs::list(env).await;
    if let Some(c) = category {
        ids.extend(refs.iter().filter(|r| r.role == c).map(|r| r.asset_id.clone()));
        let more: Vec<String> = sqlx::query_scalar("SELECT id FROM assets WHERE style_role = ? AND status = 'final' AND discarded_at IS NULL AND mime LIKE 'image/%' AND mime NOT LIKE '%svg%' ORDER BY created_at DESC LIMIT 20")
            .bind(c)
            .fetch_all(&env.pool)
            .await
            .unwrap_or_default();
        ids.extend(more);
    } else {
        ids.extend(refs.iter().map(|r| r.asset_id.clone()));
    }
    let rest: Vec<String> = sqlx::query_scalar("SELECT id FROM assets WHERE kind IN ('image','texture') AND status = 'final' AND discarded_at IS NULL AND mime LIKE 'image/%' AND mime NOT LIKE '%svg%' ORDER BY created_at DESC LIMIT 30")
        .fetch_all(&env.pool)
        .await
        .unwrap_or_default();
    ids.extend(rest);
    let mut seen = std::collections::HashSet::new();
    ids.retain(|i| seen.insert(i.clone()));
    ids
}

/// The heading font's file in the brand's font folder, if it's there.
fn font_file(env: &SiteEnv, family: &str) -> Option<PathBuf> {
    let slug: String = family.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let dir = env.cfg.data_dir.join("fonts").join(slug);
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["ttf", "otf", "woff2", "woff"].contains(&e.to_ascii_lowercase().as_str()))).collect();
    files.sort();
    files.into_iter().next()
}

/// HyperFrames on this box: its program and the folder where it keeps its
/// browser and fonts between renders. Installed on first use.
async fn hyperframes(env: &SiteEnv) -> Result<(PathBuf, PathBuf), ToolError> {
    let tools = env.cfg.tools_dir.clone();
    let lock = std::fs::read_to_string(tools.join("tools.lock.toml")).ok().and_then(|s| jugg_tools::lock::ToolsLock::parse(&s).ok()).unwrap_or_else(jugg_tools::lock::ToolsLock::embedded);
    let t = lock.tool.get("hyperframes").cloned().ok_or_else(|| ToolError::NotInstalled("HyperFrames isn't in this box's tool list".into()))?;
    let root = tools.join("hyperframes").join(&t.version);
    let program = root.join(t.program());
    if !program.exists() {
        tracing::info!("installing HyperFrames for videos");
        let (dir, t2) = (tools.clone(), t.clone());
        tokio::task::spawn_blocking(move || jugg_tools::install::install(&dir, "hyperframes", &t2))
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))?
            .map_err(|e| ToolError::Failed(format!("couldn't install the video maker (HyperFrames): {e}")))?;
    }
    let cache = tools.join("hyperframes").join("cache");
    let _ = std::fs::create_dir_all(&cache);
    Ok((program, cache))
}

pub struct MakeVideo(pub Arc<SiteEnv>);

impl MakeVideo {
    /// Make a new on-brand picture for scene `i` (see `crate::elements`).
    #[allow(clippy::too_many_arguments)]
    async fn make(&self, conversation: &str, what: &str, category: Option<&str>, kind: &str, shape: &str, title: &str, i: usize, made: &mut Vec<String>) -> Result<PathBuf, ToolError> {
        let need = crate::elements::Need { prompt: what.to_string(), category: category.map(str::to_string), kind: kind.into(), shape: shape.into(), title: format!("{title} · scene {}", i + 1) };
        let id = crate::elements::make(&self.0, conversation, &need, made).await.map_err(ToolError::Failed)?;
        made.push(id.clone());
        made_file(&self.0, &id).await.ok_or_else(|| ToolError::Failed("the new picture is gone".into()))
    }
}

#[async_trait]
impl Tool for MakeVideo {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "make_video".into(),
            description: "Make a branded video from the brand's OWN approved images, rendered on this machine (no AI footage, no cost, no keys). \
                Each scene is a picture with a slow camera move and an optional short headline; scenes crossfade; it ends on the logo and a line. \
                Use it for every video request (social clips, promos, reels, explainers, slideshows) unless the owner explicitly asks for AI-generated footage. \
                Check list_assets first and use an approved photo or illustration where it truly fits a scene (and brand graphics or icons as stickers). \
                Where nothing approved fits, give the scene `generate` (what it should show): a new picture is made on brand, from the category's style references \
                (and the scenes made before it, so they match), checked for style, and used. A scene with neither takes the next approved image, \
                or is generated from its headline when there are none left. \
                Keep headlines short (under 8 words), one idea per scene, 2-5 seconds each. Optional voiceover script: read in the voice from Settings, and the scenes stretch to fit. \
                Runs in the background (about a minute; the first time also installs the video maker) and lands in Assets."
                .into(),
            input_schema: json!({"type":"object","properties":{
                "title":{"type":"string"},
                "format":{"type":"string","enum":["landscape","vertical","square"],"description":"landscape 16:9 (website, YouTube), vertical 9:16 (Reels, TikTok, Stories), square 1:1 (feed)"},
                "category":{"type":"string","description":"an image category (name or id) to take scene images from"},
                "scenes":{"type":"array","maxItems":12,"items":{"type":"object","properties":{
                    "image":{"type":"string","description":"asset id of an approved photo or illustration that fits this scene"},
                    "generate":{"type":"string","description":"when nothing approved fits: what a new picture for this scene shows"},
                    "category":{"type":"string","description":"image category for the new picture (defaults to the video's category, else photos)"},
                    "text":{"type":"string","description":"short headline shown on the scene"},
                    "seconds":{"type":"number","minimum":1.5,"maximum":8},
                    "sticker":{"type":"string","description":"asset id of an approved graphic, icon or logo shown small in the corner"},
                    "sticker_generate":{"type":"string","description":"or: a new brand graphic to make for the corner (made in the Graphics category)"}}}},
                "end_line":{"type":"string","description":"the end card's line; the brand tagline if left out"},
                "end_sub":{"type":"string","description":"a small line under it: website, handle or call to action"},
                "voiceover":{"type":"string","description":"optional script read aloud over the video"}}}),
            risk: Risk::Create,
            long_running: true,
        }
    }

    async fn run(&self, args: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let env = &self.0;
        let brand = env.brand.read().await.clone();
        let (width, height) = match args["format"].as_str() {
            Some("vertical") => (1080, 1920),
            Some("square") => (1080, 1080),
            _ => (1920, 1080),
        };
        let category = match args["category"].as_str().filter(|c| !c.trim().is_empty()) {
            Some(c) => Some(crate::style_refs::category(env, c).await.ok_or_else(|| ToolError::Args(format!("there's no image category “{c}”")))?.id),
            None => None,
        };
        let title: String = args["title"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_string).unwrap_or_else(|| format!("{} video", brand.name)).chars().take(80).collect();
        let dir = ctx.job_dir.join(format!("video-{}", &jugg_core::new_id()[..8]));
        std::fs::create_dir_all(dir.join("assets").join("fonts")).map_err(|e| ToolError::Failed(e.to_string()))?;

        // Scenes: the agent's, filled from the pool where they name no image.
        let asked: Vec<Value> = args["scenes"].as_array().cloned().unwrap_or_default().into_iter().take(MAX_SCENES).collect();
        let mut fill = pool(env, category.as_deref()).await.into_iter();
        let mut used = std::collections::HashSet::new();
        // Pictures made for this video: each new one is drawn from the earlier ones too.
        let mut made: Vec<String> = Vec::new();
        let conversation = crate::elements::conversation(ctx);
        let wanted = if asked.is_empty() { 4 } else { asked.len() };
        let mut scenes = Vec::new();
        for i in 0..wanted {
            let s = asked.get(i).cloned().unwrap_or_default();
            let named = s["image"].as_str().map(|x| x.trim().trim_start_matches("asset:").to_string()).filter(|x| !x.is_empty());
            let text_in: String = s["text"].as_str().unwrap_or_default().trim().chars().take(90).collect();
            let generate = s["generate"].as_str().map(str::trim).filter(|g| !g.is_empty()).map(str::to_string);
            let scene_cat = s["category"].as_str().map(str::to_string).filter(|c| !c.trim().is_empty()).or_else(|| category.clone());
            let shape = match (width, height) {
                (w, h) if h > w => "portrait",
                (w, h) if w > h => "landscape",
                _ => "square",
            };
            let path = match (&named, &generate) {
                (Some(id), _) => Some(picture(env, id).await.ok_or_else(|| ToolError::Args(format!("asset {id} isn't an approved picture (approve it in Assets first, or describe a new one with generate)")))?),
                (None, Some(what)) => Some(self.make(&conversation, what, scene_cat.as_deref(), "photo", shape, &title, i, &mut made).await?),
                (None, None) => {
                    let mut found = None;
                    for id in fill.by_ref() {
                        if used.contains(&id) {
                            continue;
                        }
                        if let Some(p) = picture(env, &id).await {
                            used.insert(id);
                            found = Some(p);
                            break;
                        }
                    }
                    match found {
                        Some(p) => Some(p),
                        // Nothing approved left: make one from the scene's headline.
                        None if !text_in.is_empty() => Some(self.make(&conversation, &text_in, scene_cat.as_deref(), "photo", shape, &title, i, &mut made).await?),
                        None => None,
                    }
                }
            };
            if let Some(id) = &named {
                used.insert(id.clone());
            }
            let Some(path) = path else { break };
            let image = place_image(&path, &dir, &format!("s{}", i + 1), 1920, false).map_err(ToolError::Failed)?;
            let sticker = match (s["sticker"].as_str().filter(|x| !x.trim().is_empty()), s["sticker_generate"].as_str().map(str::trim).filter(|x| !x.is_empty())) {
                (Some(id), _) => {
                    let p = picture(env, id).await.ok_or_else(|| ToolError::Args(format!("sticker {id} isn't an approved picture")))?;
                    Some(place_image(&p, &dir, &format!("s{}-sticker", i + 1), 600, true).map_err(ToolError::Failed)?)
                }
                (None, Some(what)) => {
                    let p = self.make(&conversation, what, Some("graphic"), "graphic", "square", &title, i, &mut made).await?;
                    Some(place_image(&p, &dir, &format!("s{}-sticker", i + 1), 600, true).map_err(ToolError::Failed)?)
                }
                (None, None) => None,
            };
            let seconds = s["seconds"].as_f64().map(|x| x as f32).unwrap_or(3.5).clamp(1.5, 8.0);
            scenes.push(Scene { image, text: text_in, seconds, sticker });
        }
        if scenes.is_empty() {
            return Err(ToolError::Args("there are no approved photos or illustrations to make a video from yet: make some (generate_image) and have the owner approve them first".into()));
        }

        // Voiceover, in the voice chosen in Settings.
        let mut voice = None;
        if let Some(script) = args["voiceover"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            let settings = crate::media::settings(env).await;
            let (file, secs) = if settings.voice_engine == "elevenlabs" {
                let mp3 = crate::media::elevenlabs_speech(env, script, None).await.map_err(ToolError::Failed)?;
                // 128 kbit/s, as requested.
                let secs = mp3.len() as f32 * 8.0 / 128_000.0;
                std::fs::write(dir.join("assets/voice.mp3"), &mp3).map_err(|e| ToolError::Failed(e.to_string()))?;
                ("assets/voice.mp3".to_string(), secs)
            } else {
                let haru = Some(crate::haru::dir(&env.cfg));
                let wav = crate::local_voice::speak(haru, script, None).await.map_err(ToolError::Failed)?;
                let secs = crate::local_voice::wav_samples(&wav).map(|(s, r)| s.len() as f32 / r.max(1) as f32).unwrap_or(0.0);
                std::fs::write(dir.join("assets/voice.wav"), &wav).map_err(|e| ToolError::Failed(e.to_string()))?;
                ("assets/voice.wav".to_string(), secs)
            };
            fit_to_voice(&mut scenes, secs + 0.3);
            voice = Some((file, secs));
        }

        // The logo (reversed on the dark end card when there is one), font and colours.
        let end_dark = brand.logo.reversed_asset.is_some();
        let logo_id = if end_dark { brand.logo.reversed_asset.clone() } else { brand.logo.primary_asset.clone().or(brand.logo.mark_asset.clone()) };
        let logo = match logo_id {
            Some(id) => match picture(env, &id).await {
                Some(p) => place_image(&p, &dir, "logo", 1200, true).ok(),
                None => None,
            },
            None => None,
        };
        let font = font_file(env, &brand.typography.heading.family).and_then(|f| {
            let ext = f.extension()?.to_str()?.to_ascii_lowercase();
            let file = format!("assets/fonts/heading.{ext}");
            std::fs::copy(&f, dir.join(&file)).ok()?;
            Some(("BrandHeading".to_string(), file))
        });
        let (program, cache) = hyperframes(env).await?;
        // GSAP comes with HyperFrames: renders need no network.
        let gsap = program.parent().and_then(|b| b.parent()).map(|nm| nm.join("hyperframes/dist/vendor/npm/gsap@3.15.0/dist/gsap.min.js")).filter(|p| p.is_file());
        let gsap = gsap.ok_or_else(|| ToolError::Failed("the video maker is missing its animation library; reinstall HyperFrames".into()))?;
        std::fs::copy(gsap, dir.join("assets/gsap.min.js")).map_err(|e| ToolError::Failed(e.to_string()))?;

        let plan = Plan {
            width,
            height,
            scenes,
            end_line: args["end_line"].as_str().map(str::to_string).or(brand.tagline.clone()).unwrap_or_else(|| brand.name.clone()),
            end_sub: args["end_sub"].as_str().unwrap_or_default().to_string(),
            logo,
            end_dark,
            voice,
            font,
            ink: brand.color("ink").unwrap_or("#1b1a17").to_string(),
            surface: brand.color("surface").unwrap_or("#faf8f4").to_string(),
            primary: brand.color("primary").unwrap_or("#c2502a").to_string(),
        };
        std::fs::write(dir.join("index.html"), compose(&plan)).map_err(|e| ToolError::Failed(e.to_string()))?;

        let rel = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let out = format!("{rel}.mp4");
        let spec = jugg_tools::sandbox::SandboxSpec {
            program,
            args: vec!["render".into(), rel.clone(), "--output".into(), out.clone()],
            tool_root: dir.clone(),
            job_dir: ctx.job_dir.clone(),
            network: true,
            timeout: std::time::Duration::from_secs(1500),
            env: vec![("HYPERFRAMES_CACHE_DIR".into(), cache.to_string_lossy().to_string())],
        };
        let r = jugg_tools::sandbox::run(&spec).await?;
        let file = ctx.job_dir.join(&out);
        if r.status != 0 || !file.is_file() {
            return Err(ToolError::Failed(format!("the video didn't render: {}", r.stderr_tail.chars().rev().take(400).collect::<String>().chars().rev().collect::<String>())));
        }
        jugg_tools::write_meta(&file, AssetKind::Video, &title, None)?;
        // The project stays out of Assets; only the MP4 is filed.
        let _ = std::fs::remove_dir_all(&dir);
        let secs = length(&plan);
        Ok(ToolOutput {
            summary: format!(
                "Video “{title}” is made ({} scenes, {secs:.0} s, from the brand's own images{}; headlines: {}; it ends on the logo and “{}”{}). It's in Assets for review.",
                plan.scenes.len(),
                if made.is_empty() { String::new() } else { format!(", {} of them new pictures made on brand for it (also in Assets)", made.len()) },
                plan.scenes.iter().map(|s| if s.text.is_empty() { "(none)".to_string() } else { format!("“{}”", s.text) }).collect::<Vec<_>>().join(", "),
                plan.end_line,
                if plan.voice.is_some() { ", with the voiceover" } else { "" }
            ),
            files: vec![out.into()],
            data: json!({ "scenes": plan.scenes.len(), "seconds": secs }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        Plan {
            width: 1080,
            height: 1920,
            scenes: vec![
                Scene { image: "assets/s1.jpg".into(), text: "Baked <here> at dawn".into(), seconds: 3.0, sticker: Some("assets/s1-sticker.png".into()) },
                Scene { image: "assets/s2.jpg".into(), text: String::new(), seconds: 4.0, sticker: None },
            ],
            end_line: "Old recipes, real flour".into(),
            end_sub: "johnnysbakery.com".into(),
            logo: Some("assets/logo.svg".into()),
            end_dark: true,
            voice: Some(("assets/voice.wav".into(), 6.0)),
            font: Some(("BrandHeading".into(), "assets/fonts/heading.ttf".into())),
            ink: "#1b1a17".into(),
            surface: "#faf8f4".into(),
            primary: "#c2502a".into(),
        }
    }

    #[test]
    fn composition_follows_the_hyperframes_contract() {
        let p = plan();
        let html = compose(&p);
        assert!(html.contains(r##"<script src="assets/gsap.min.js"></script>"##), "GSAP loads from the project");
        assert!(html.contains(r##"data-composition-id="main""##) && html.contains(r##"window.__timelines["main"] = tl"##));
        assert!(html.contains(r##"data-duration="10.00""##), "3 + 4 + the 3 s end card");
        assert!(html.contains(r##"id="s2" class="clip scene" data-start="3.00" data-duration="4.60""##), "scenes overlap by the crossfade");
        assert!(html.contains("Baked &lt;here&gt; at dawn"), "text is escaped");
        assert!(!html.contains(r##"id="s2-text""##), "no headline, no text element");
        assert!(html.contains(r##"<audio id="voice" class="clip""##) && html.contains("@font-face"));
        assert!(html.contains(r##"id="end" class="clip" data-start="7.00""##));
        assert!(!html.contains("Date.now") && !html.contains("Math.random") && !html.contains("repeat: -1"));
    }

    #[test]
    fn scenes_stretch_to_fit_the_voice() {
        let mut s = plan().scenes;
        fit_to_voice(&mut s, 15.0);
        let total: f32 = s.iter().map(|x| x.seconds).sum::<f32>() + END;
        assert!(total >= 15.4 && total < 15.6, "{total}");
        let mut short = plan().scenes;
        fit_to_voice(&mut short, 2.0);
        assert_eq!(short[0].seconds, 3.0, "a short voice changes nothing");
    }

    #[tokio::test]
    async fn a_new_picture_needs_an_image_engine() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = jugg_core::Config::dev();
        cfg.data_dir = dir.path().join("data");
        cfg.keys_dir = dir.path().join("keys");
        cfg.tools_dir = dir.path().join("tools");
        cfg.steward_socket = dir.path().join("steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        let st = crate::server::AppState::init(cfg, opts).await.expect("state");
        let ctx = ToolContext { job_dir: dir.path().join("jobs/conv"), brand: Arc::new(st.brand.read().await.clone()), approved: false };
        std::fs::create_dir_all(&ctx.job_dir).unwrap();
        let r = MakeVideo(st.site.clone()).run(json!({ "scenes": [{ "generate": "a loaf on a board", "text": "Fresh" }] }), &ctx).await;
        match r {
            Err(ToolError::Failed(m)) => assert!(m.contains("can't be made from here") || m.contains("no automatic image engine"), "{m}"),
            other => panic!("expected a clear failure, got {other:?}"),
        }
        // No approved pictures and no headline: nothing to show, said plainly.
        match MakeVideo(st.site.clone()).run(json!({}), &ctx).await {
            Err(ToolError::Args(m)) => assert!(m.contains("no approved photos"), "{m}"),
            other => panic!("{other:?}"),
        }
    }

    /// A real render with the development workspace (`.jugg-dev`): its approved
    /// pictures, logo, fonts and HyperFrames. Run by hand:
    /// `cargo test -p juggernaught --lib video::tests::renders_from_the_dev_workspace -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn renders_from_the_dev_workspace() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.jugg-dev");
        let mut cfg = jugg_core::Config::dev();
        cfg.data_dir = root.join("data");
        cfg.keys_dir = root.join("keys");
        cfg.tools_dir = root.join("tools");
        cfg.steward_socket = std::env::temp_dir().join("jugg-video-test-steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        let st = crate::server::AppState::init(cfg, opts).await.expect("state");
        let job = tempfile::tempdir().unwrap();
        let ctx = ToolContext { job_dir: job.path().to_path_buf(), brand: Arc::new(st.brand.read().await.clone()), approved: false };
        let out = MakeVideo(st.site.clone())
            .run(json!({ "title": "Test reel", "format": "vertical", "scenes": [{ "text": "Baked here at dawn", "seconds": 2.5 }], "end_sub": "test" }), &ctx)
            .await
            .expect("renders");
        let file = job.path().join(out.files[0].clone());
        assert!(std::fs::metadata(&file).unwrap().len() > 50_000, "a real MP4");
        let keep = std::env::temp_dir().join("jugg-video-test.mp4");
        std::fs::copy(&file, &keep).unwrap();
        eprintln!("{} -> {}", out.summary, keep.display());
    }
}
