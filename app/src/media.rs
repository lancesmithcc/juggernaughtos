//! Media engines beyond chat: which model makes images, short AI video clips and
//! voiceovers, and the catalogues the Settings dropdowns are filled from.
//!
//! * Images: the owner's ChatGPT (Codex or hand-off), the OpenAI Images API, or
//!   OpenRouter's image models (`POST /api/v1/images`).
//! * Video: OpenRouter's video models (`POST /api/v1/videos`, polled until done),
//!   always started from an approved brand image so clips stay on brand. Off until
//!   the owner turns it on.
//! * Voice: Kokoro on this machine, or ElevenLabs with the owner's key.
//!
//! Keys are sealed like other provider secrets and never sent to the browser.

use crate::site::SiteEnv;
use jugg_db::sqlx;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const OR_API: &str = "https://openrouter.ai/api/v1";
const XI_API: &str = "https://api.elevenlabs.io/v1";

/// What the owner chose (stored as the `media` setting; keys live in `providers`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MediaSettings {
    /// chatgpt | openai | openrouter
    pub image_engine: String,
    pub openrouter_image_model: String,
    pub video_enabled: bool,
    pub video_model: String,
    /// kokoro | elevenlabs
    pub voice_engine: String,
    pub eleven_voice: String,
    pub eleven_model: String,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            image_engine: "chatgpt".into(),
            openrouter_image_model: "google/gemini-2.5-flash-image".into(),
            video_enabled: false,
            video_model: String::new(),
            voice_engine: "kokoro".into(),
            eleven_voice: String::new(),
            eleven_model: "eleven_multilingual_v2".into(),
        }
    }
}

pub async fn settings(env: &SiteEnv) -> MediaSettings {
    let v: Option<String> = sqlx::query_scalar("SELECT value_json FROM settings WHERE key = 'media'").fetch_optional(&env.pool).await.ok().flatten();
    v.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

pub async fn save_settings(env: &SiteEnv, s: &MediaSettings) -> Result<(), String> {
    sqlx::query("INSERT OR REPLACE INTO settings (key, value_json, updated_at) VALUES ('media', ?, ?)")
        .bind(serde_json::to_string(s).map_err(|e| e.to_string())?)
        .bind(jugg_core::now_unix())
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ------------------------------------------------------------------ keys

fn aad(id: &str) -> Vec<u8> {
    format!("providers:secret:{id}").into_bytes()
}

async fn secret(env: &SiteEnv, id: &str) -> Option<String> {
    let enc: Option<Vec<u8>> = sqlx::query_scalar("SELECT secret_enc FROM providers WHERE id = ?").bind(id).fetch_optional(&env.pool).await.ok().flatten().flatten();
    String::from_utf8(jugg_crypto::open(&env.ring, &enc?, &aad(id)).ok()?).ok()
}

/// Store (or with an empty value, keep) a media key under its own provider row.
pub async fn save_key(env: &SiteEnv, id: &str, label: &str, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Ok(());
    }
    if key.len() > 300 || !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err("That doesn't look like an API key.".into());
    }
    let enc = jugg_crypto::seal(&env.ring, key.as_bytes(), &aad(id)).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO providers (id, kind, label, config_json, secret_enc, priority, enabled, created_at) VALUES (?, ?, ?, '{}', ?, 60, 1, ?)
         ON CONFLICT(id) DO UPDATE SET secret_enc = excluded.secret_enc",
    )
    .bind(id)
    .bind(id)
    .bind(label)
    .bind(enc)
    .bind(jugg_core::now_unix())
    .execute(&env.pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The OpenRouter key: the one saved for media, else the chat provider's.
pub async fn openrouter_key(env: &SiteEnv) -> Option<String> {
    if let Some(k) = secret(env, "openrouter_media").await {
        return Some(k);
    }
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM providers WHERE id = 'active'").fetch_optional(&env.pool).await.ok().flatten();
    if kind.as_deref() == Some("openrouter") {
        let enc: Option<Vec<u8>> = sqlx::query_scalar("SELECT secret_enc FROM providers WHERE id = 'active'").fetch_optional(&env.pool).await.ok().flatten().flatten();
        return String::from_utf8(jugg_crypto::open(&env.ring, &enc?, b"providers:secret:active").ok()?).ok();
    }
    None
}

pub async fn eleven_key(env: &SiteEnv) -> Option<String> {
    secret(env, "elevenlabs").await
}

fn http(secs: u64) -> reqwest::Client {
    reqwest::Client::builder().timeout(std::time::Duration::from_secs(secs)).user_agent("Juggernaught-OS").build().unwrap_or_default()
}

// ------------------------------------------------------------------ catalogues

/// One choice in a dropdown.
pub type Choice = (String, String);

static CACHE: std::sync::Mutex<Vec<(String, i64, Vec<Choice>)>> = std::sync::Mutex::new(Vec::new());

fn cached(kind: &str) -> Option<Vec<Choice>> {
    let now = jugg_core::now_unix();
    CACHE.lock().ok()?.iter().find(|(k, at, _)| k == kind && now - at < 1800).map(|(_, _, v)| v.clone())
}

fn remember(kind: &str, v: &[Choice]) {
    if let Ok(mut c) = CACHE.lock() {
        c.retain(|(k, _, _)| k != kind);
        c.push((kind.into(), jugg_core::now_unix(), v.to_vec()));
    }
}

fn pairs(list: &[(&str, &str)]) -> Vec<Choice> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

/// `{data:[{id, name|display_name}]}` → choices, sorted by label.
fn from_data(v: &Value) -> Vec<Choice> {
    let mut out: Vec<Choice> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            let name = m["name"].as_str().or(m["display_name"].as_str()).unwrap_or(&id).to_string();
            Some((id, name))
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    out.retain(|(id, _)| seen.insert(id.clone()));
    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

/// The choices for a dropdown. Live lists come from the provider (cached for half
/// an hour); fixed lists are the models the subscriptions offer.
pub async fn catalogue(env: &SiteEnv, kind: &str) -> Vec<Choice> {
    if let Some(v) = cached(kind) {
        return v;
    }
    let list = match kind {
        "claude_code_cli" => pairs(&[
            ("claude-opus-5-5", "Claude Opus 5.5 · most capable"),
            ("claude-sonnet-5-5", "Claude Sonnet 5.5 · fast and capable"),
            ("claude-haiku-5-5", "Claude Haiku 5.5 · quickest"),
            ("claude-fable-5-2", "Claude Fable 5.2 · top model, slowest"),
        ]),
        "codex_cli" => pairs(&[("gpt-5.5", "GPT-5.5"), ("gpt-6-luna", "GPT-6 Luna · fast"), ("gpt-6.1-sol", "GPT-6.1 Sol · deep reasoning"), ("gpt-6-astra", "GPT-6 Astra · largest")]),
        "openrouter" => live(&format!("{OR_API}/models"), None).await,
        "openrouter_images" => live(&format!("{OR_API}/images/models"), None).await,
        "openrouter_video" => {
            // Only models that can start from an image: clips always begin on an approved brand image.
            let models = video_models(openrouter_key(env).await).await;
            let starts: Vec<&Value> = models.iter().filter(|m| takes_first_frame(m)).collect();
            from_data(&json!({ "data": starts }))
        }
        "openai_images" => {
            let mut v = pairs(&[("gpt-image-2", "GPT Image 2"), ("gpt-image-1", "GPT Image 1"), ("gpt-image-1-mini", "GPT Image 1 mini")]);
            if let Some((key, _)) = crate::studio::image_key(env).await {
                if let Ok(r) = http(20).get("https://api.openai.com/v1/models").bearer_auth(key).send().await {
                    let j: Value = r.json().await.unwrap_or_default();
                    for id in j["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).filter(|id| id.contains("image")) {
                        if !v.iter().any(|(i, _)| i == id) {
                            v.push((id.to_string(), id.to_string()));
                        }
                    }
                }
            }
            v
        }
        "elevenlabs_voices" => match eleven_key(env).await {
            Some(k) => match http(20).get(format!("{XI_API}/voices")).header("xi-api-key", k).send().await {
                Ok(r) => {
                    let j: Value = r.json().await.unwrap_or_default();
                    j["voices"].as_array().into_iter().flatten().filter_map(|v| Some((v["voice_id"].as_str()?.to_string(), v["name"].as_str().unwrap_or("Voice").to_string()))).collect()
                }
                Err(_) => vec![],
            },
            None => vec![],
        },
        "elevenlabs_models" => {
            let fixed = pairs(&[("eleven_multilingual_v2", "Multilingual v2 · most natural"), ("eleven_turbo_v2_5", "Turbo v2.5 · fast"), ("eleven_flash_v2_5", "Flash v2.5 · fastest"), ("eleven_v3", "Eleven v3 · most expressive")]);
            match eleven_key(env).await {
                Some(k) => match http(20).get(format!("{XI_API}/models")).header("xi-api-key", k).send().await {
                    Ok(r) => {
                        let j: Value = r.json().await.unwrap_or_default();
                        let live: Vec<Choice> = j
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|m| m["can_do_text_to_speech"].as_bool() != Some(false))
                            .filter_map(|m| Some((m["model_id"].as_str()?.to_string(), m["name"].as_str().unwrap_or("Model").to_string())))
                            .collect();
                        if live.is_empty() { fixed } else { live }
                    }
                    Err(_) => fixed,
                },
                None => fixed,
            }
        }
        _ => vec![],
    };
    if !list.is_empty() {
        remember(kind, &list);
    }
    list
}

async fn live(url: &str, key: Option<String>) -> Vec<Choice> {
    let mut req = http(20).get(url);
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    match req.send().await {
        Ok(r) => from_data(&r.json::<Value>().await.unwrap_or_default()),
        Err(_) => vec![],
    }
}

/// OpenRouter's video models with what each one accepts.
async fn video_models(key: Option<String>) -> Vec<Value> {
    let mut req = http(20).get(format!("{OR_API}/videos/models"));
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    match req.send().await {
        Ok(r) => r.json::<Value>().await.ok().and_then(|v| v["data"].as_array().cloned()).unwrap_or_default(),
        Err(_) => vec![],
    }
}

fn takes_first_frame(m: &Value) -> bool {
    m["supported_frame_images"].as_array().is_some_and(|a| a.iter().any(|f| f == "first_frame"))
}

/// The clip length and shape to ask a model for: the nearest it supports. Models
/// reject values off their list (Veo only does 4, 6 or 8 s; most don't take 4:5).
fn fit_video(m: Option<&Value>, seconds: Option<u32>, aspect: &str) -> (Option<i64>, String) {
    let Some(m) = m else { return (seconds.map(i64::from), aspect.to_string()) };
    let durations: Vec<i64> = m["supported_durations"].as_array().map(|a| a.iter().filter_map(Value::as_i64).filter(|d| *d > 0).collect()).unwrap_or_default();
    let want = i64::from(seconds.unwrap_or(5));
    let duration = if durations.is_empty() { seconds.map(i64::from) } else { durations.iter().copied().min_by_key(|d| ((d - want).abs(), *d)) };
    let ratio = |a: &str| a.split_once(':').and_then(|(w, h)| Some(w.parse::<f64>().ok()? / h.parse::<f64>().ok()?));
    let aspects: Vec<String> = m["supported_aspect_ratios"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let aspect = if aspects.is_empty() || aspects.iter().any(|a| a == aspect) {
        aspect.to_string()
    } else {
        let target = ratio(aspect).unwrap_or(16.0 / 9.0).ln();
        aspects.iter().filter_map(|a| Some((a, (ratio(a)?.ln() - target).abs()))).min_by(|x, y| x.1.total_cmp(&y.1)).map(|(a, _)| a.clone()).unwrap_or_else(|| aspect.to_string())
    };
    (duration, aspect)
}

// ------------------------------------------------------------------ images

fn aspect(shape: &str) -> &'static str {
    match shape {
        "landscape" => "3:2",
        "portrait" => "2:3",
        _ => "1:1",
    }
}

/// One image from an OpenRouter image model.
pub async fn openrouter_image(env: &SiteEnv, prompt: &str, shape: &str) -> Result<Vec<u8>, String> {
    let key = openrouter_key(env).await.ok_or("Add an OpenRouter key in Settings → Image generation.")?;
    let model = settings(env).await.openrouter_image_model;
    if model.trim().is_empty() {
        return Err("Choose an OpenRouter image model in Settings.".into());
    }
    let r: Value = http(240)
        .post(format!("{OR_API}/images"))
        .bearer_auth(key)
        .json(&json!({ "model": model, "prompt": prompt, "aspect_ratio": aspect(shape), "n": 1, "response_format": "b64_json" }))
        .send()
        .await
        .map_err(|e| format!("couldn't reach OpenRouter: {e}"))?
        .json()
        .await
        .map_err(|e| format!("OpenRouter sent something unexpected: {e}"))?;
    if let Some(e) = r["error"]["message"].as_str() {
        return Err(format!("OpenRouter said: {e}"));
    }
    use base64::Engine;
    let first = &r["data"][0];
    if let Some(b64) = first["b64_json"].as_str() {
        return base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string());
    }
    // Some models only answer with a short-lived link.
    let url = first["url"].as_str().filter(|u| u.starts_with("https://")).ok_or("OpenRouter returned no image")?;
    let bytes = http(120).get(url).send().await.map_err(|e| e.to_string())?.bytes().await.map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}

// ------------------------------------------------------------------ video

/// The brand words a clip prompt always carries.
pub fn video_brief(b: &jugg_brand::BrandStandards, subject: &str) -> String {
    let palette: Vec<String> = ["primary", "secondary", "accent", "surface", "ink"].iter().filter_map(|s| b.color(s).map(|h| format!("{s} {h}"))).collect();
    format!(
        "{subject}. Keep the exact look of the first frame: its colours, light, style and subject stay consistent; gentle, purposeful camera \
         movement; natural motion, no warping or morphing. Brand: {} ({}). Palette: {}. Imagery style: {}. Avoid: {}; no text, captions, \
         logos or watermarks appearing.",
        b.name,
        b.voice.traits_or_default().join(", "),
        palette.join(", "),
        b.imagery.style_or_default().join(", "),
        b.imagery.avoid_or_default().join(", "),
    )
}

/// Start a clip from `first_frame` (PNG bytes of an approved brand image) and
/// wait for it. Returns MP4 bytes.
pub async fn openrouter_video(env: &SiteEnv, prompt: &str, first_frame: &[u8], seconds: Option<u32>, aspect_ratio: &str) -> Result<Vec<u8>, String> {
    let key = openrouter_key(env).await.ok_or("Add an OpenRouter key in Settings → Video generation.")?;
    let model = settings(env).await.video_model;
    if model.trim().is_empty() {
        return Err("Choose a video model in Settings → Video generation.".into());
    }
    use base64::Engine;
    let frame = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(first_frame));
    let models = video_models(Some(key.clone())).await;
    let info = models.iter().find(|m| m["id"].as_str() == Some(model.as_str()));
    if info.is_some_and(|m| !takes_first_frame(m)) {
        return Err(format!("The video model {model} can't start from an image. Choose another in Settings → Video generation."));
    }
    let (duration, aspect_ratio) = fit_video(info, seconds, aspect_ratio);
    let mut body = json!({
        "model": model,
        "prompt": prompt,
        "aspect_ratio": aspect_ratio,
        "frame_images": [{ "type": "image_url", "image_url": { "url": frame }, "frame_type": "first_frame" }],
    });
    if let Some(d) = duration {
        body["duration"] = json!(d);
    }
    let client = http(120);
    let job: Value = client
        .post(format!("{OR_API}/videos"))
        .bearer_auth(&key)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("couldn't reach OpenRouter: {e}"))?
        .json()
        .await
        .map_err(|e| format!("OpenRouter sent something unexpected: {e}"))?;
    if let Some(e) = job["error"]["message"].as_str().or(job["error"].as_str()) {
        return Err(format!("OpenRouter said: {e}"));
    }
    let id = job["id"].as_str().filter(|i| i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).ok_or("OpenRouter didn't start the video")?.to_string();
    // Clips take a few minutes; check every 15 s for up to 20 minutes.
    for _ in 0..80 {
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        let s: Value = match client.get(format!("{OR_API}/videos/{id}")).bearer_auth(&key).send().await {
            Ok(r) => r.json().await.unwrap_or_default(),
            Err(_) => continue,
        };
        match s["status"].as_str() {
            Some("completed") => {
                let r = client.get(format!("{OR_API}/videos/{id}/content?index=0")).bearer_auth(&key).send().await.map_err(|e| e.to_string())?;
                if !r.status().is_success() {
                    return Err(format!("couldn't download the video ({})", r.status()));
                }
                return Ok(r.bytes().await.map_err(|e| e.to_string())?.to_vec());
            }
            Some("failed" | "cancelled" | "expired") => return Err(format!("the video wasn't made: {}", s["error"].as_str().unwrap_or("no reason given"))),
            _ => {}
        }
    }
    Err("the video took longer than 20 minutes; try a shorter clip".into())
}

// ------------------------------------------------------------------ voice

/// A voiceover from ElevenLabs as MP3.
pub async fn elevenlabs_speech(env: &SiteEnv, text: &str, voice: Option<&str>) -> Result<Vec<u8>, String> {
    let key = eleven_key(env).await.ok_or("Add an ElevenLabs key in Settings → Voice.")?;
    let s = settings(env).await;
    let voice = voice.filter(|v| !v.trim().is_empty()).map(str::to_string).unwrap_or(s.eleven_voice);
    if voice.is_empty() || !voice.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Choose an ElevenLabs voice in Settings → Voice.".into());
    }
    let r = http(180)
        .post(format!("{XI_API}/text-to-speech/{voice}?output_format=mp3_44100_128"))
        .header("xi-api-key", key)
        .json(&json!({ "text": text, "model_id": s.eleven_model }))
        .send()
        .await
        .map_err(|e| format!("couldn't reach ElevenLabs: {e}"))?;
    if !r.status().is_success() {
        let j: Value = r.json().await.unwrap_or_default();
        let msg = j["detail"]["message"].as_str().or(j["detail"].as_str()).unwrap_or("it said no").to_string();
        return Err(format!("ElevenLabs: {msg}"));
    }
    Ok(r.bytes().await.map_err(|e| e.to_string())?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_lists_parse_and_sort() {
        let v = json!({"data":[{"id":"b/two","name":"Zeta"},{"id":"a/one","display_name":"alpha"},{"id":"c/three"},{"id":"a/one","name":"dup"}]});
        let c = from_data(&v);
        assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["a/one", "c/three", "b/two"]);
        assert_eq!(from_data(&json!({})), Vec::<Choice>::new());
    }

    #[test]
    fn clips_carry_the_brand() {
        let b = jugg_brand::BrandStandards::default();
        let p = video_brief(&b, "Bread coming out of the oven");
        assert!(p.starts_with("Bread coming out of the oven.") && p.contains("first frame") && p.contains("no text"));
        assert!(p.contains(b.color("primary").unwrap()));
        assert_eq!(aspect("portrait"), "2:3");
    }

    #[test]
    fn clips_fit_what_the_model_takes() {
        let veo = json!({"supported_durations":[8,4,6],"supported_aspect_ratios":["16:9","9:16"],"supported_frame_images":["first_frame","last_frame"]});
        assert_eq!(fit_video(Some(&veo), None, "16:9"), (Some(4), "16:9".to_string()), "no -1: the nearest real length to 5 s");
        assert_eq!(fit_video(Some(&veo), Some(7), "4:5"), (Some(6), "9:16".to_string()), "portrait asks get the portrait shape");
        assert_eq!(fit_video(Some(&veo), Some(15), "1:1").0, Some(8));
        let seedance = json!({"supported_durations":[-1,4,5,6],"supported_aspect_ratios":["1:1","16:9"],"supported_frame_images":["first_frame"]});
        assert_eq!(fit_video(Some(&seedance), Some(5), "1:1"), (Some(5), "1:1".to_string()));
        assert_eq!(fit_video(None, Some(5), "4:5"), (Some(5), "4:5".to_string()), "unknown model: ask as given");
        assert!(takes_first_frame(&veo) && !takes_first_frame(&json!({"supported_frame_images":null})));
    }
}
