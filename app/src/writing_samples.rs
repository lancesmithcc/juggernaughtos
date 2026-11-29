//! The owner's own writing as private evidence for the brand voice.
//!
//! Samples are sealed at rest and decrypted only for the owner. Nothing here
//! sends them to a model: the reading level is computed locally, and only the
//! sentences the owner picks go into a voice proposal (as quoted examples),
//! which they still approve before any writing uses it.

use crate::server::AppState;
use jugg_db::sqlx;
use serde_json::json;

const MAX_SAMPLES: i64 = 30;
const MAX_CHARS: usize = 20_000;
const MAX_LABEL: usize = 80;

fn aad(kind: &str, id: &str) -> Vec<u8> {
    format!("writing_samples:{kind}:{id}").into_bytes()
}

/// (id, label, words, grade, created_at) for each sample, newest first.
pub async fn list(st: &AppState) -> Result<Vec<(String, String, i64, Option<f64>, i64)>, String> {
    let rows: Vec<(String, Vec<u8>, i64, Option<f64>, i64)> =
        sqlx::query_as("SELECT id, label_enc, words, grade, created_at FROM writing_samples ORDER BY created_at DESC").fetch_all(&st.pool).await.map_err(|e| e.to_string())?;
    rows.into_iter()
        .map(|(id, label, words, grade, at)| {
            let label = jugg_crypto::open(&st.ring, &label, &aad("label", &id)).map_err(crate::server::err)?;
            Ok((id, String::from_utf8_lossy(&label).into_owned(), words, grade, at))
        })
        .collect()
}

pub async fn add(st: &AppState, user: &str, label: &str, body: &str) -> Result<(), String> {
    let body: String = body.chars().filter(|c| !c.is_control() || *c == '\n').collect::<String>().trim().to_string();
    if body.split_whitespace().count() < 5 {
        return Err("Paste a bit more of your writing (a few sentences at least).".into());
    }
    if body.chars().count() > MAX_CHARS {
        return Err(format!("That's long: keep each piece under {MAX_CHARS} characters (split it into two)."));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM writing_samples").fetch_one(&st.pool).await.map_err(|e| e.to_string())?;
    if count >= MAX_SAMPLES {
        return Err(format!("You can keep {MAX_SAMPLES} pieces of writing; remove one first."));
    }
    let label: String = label.trim().chars().filter(|c| !c.is_control()).take(MAX_LABEL).collect();
    let label = if label.is_empty() { "My writing".to_string() } else { label };
    let id = jugg_core::new_id();
    let label_enc = jugg_crypto::seal(&st.ring, label.as_bytes(), &aad("label", &id)).map_err(crate::server::err)?;
    let body_enc = jugg_crypto::seal(&st.ring, body.as_bytes(), &aad("body", &id)).map_err(crate::server::err)?;
    let words = body.split_whitespace().count() as i64;
    let grade = jugg_brand::readability::reading_grade(&body).map(|g| (g as f64 * 10.0).round() / 10.0);
    sqlx::query("INSERT INTO writing_samples (id, label_enc, body_enc, words, grade, created_by, created_at) VALUES (?,?,?,?,?,?,?)")
        .bind(&id)
        .bind(label_enc)
        .bind(body_enc)
        .bind(words)
        .bind(grade)
        .bind(user)
        .bind(jugg_core::now_unix())
        .execute(&st.pool)
        .await
        .map_err(|e| e.to_string())?;
    // Never the text: just that one was added.
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "voice.sample_added", &json!({ "id": id, "words": words })).await;
    Ok(())
}

/// The sample's sentences, for the owner to pick examples from.
pub async fn sentences(st: &AppState, id: &str) -> Result<Vec<String>, String> {
    let enc: Vec<u8> = sqlx::query_scalar("SELECT body_enc FROM writing_samples WHERE id = ?").bind(id).fetch_optional(&st.pool).await.map_err(|e| e.to_string())?.ok_or("That piece of writing is gone.")?;
    let body = jugg_crypto::open(&st.ring, &enc, &aad("body", id)).map_err(crate::server::err)?;
    Ok(jugg_brand::readability::sentences(&String::from_utf8_lossy(&body)))
}

pub async fn remove(st: &AppState, user: &str, id: &str) -> Result<(), String> {
    let n = sqlx::query("DELETE FROM writing_samples WHERE id = ?").bind(id).execute(&st.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if n == 0 {
        return Err("That piece of writing is already gone.".into());
    }
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "voice.sample_removed", &json!({ "id": id })).await;
    Ok(())
}

/// The reading level across all samples, weighted by length.
pub async fn overall_grade(st: &AppState) -> Option<f64> {
    let rows: Vec<(i64, Option<f64>)> = sqlx::query_as("SELECT words, grade FROM writing_samples").fetch_all(&st.pool).await.ok()?;
    let (sum, n) = rows.iter().filter_map(|(w, g)| g.map(|g| (g * *w as f64, *w as f64))).fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    (n > 0.0).then(|| ((sum / n) * 10.0).round() / 10.0)
}

/// Turn picked sentences (and optionally a reading level) into a voice
/// proposal. Picks are (sample id, sentence index, channel). Examples are
/// added to the ones the voice already has (at most 9 in all).
pub async fn propose(st: &AppState, user: &str, picks: &[(String, usize, String)], reading_level: Option<String>) -> Result<(), String> {
    let current = st.brand.read().await.clone();
    let mut examples: Vec<serde_json::Value> = current.voice.examples.iter().map(|e| json!({ "channel": e.channel, "text": e.text })).collect();
    let mut cache: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for (sample, index, channel) in picks.iter().take(9) {
        if !cache.contains_key(sample) {
            cache.insert(sample.clone(), sentences(st, sample).await?);
        }
        let text = cache[sample].get(*index).ok_or("That sentence is no longer there.")?;
        if !examples.iter().any(|e| e["text"] == text.as_str()) {
            examples.push(json!({ "channel": channel, "text": text }));
        }
    }
    if examples.len() > 9 {
        return Err("A voice keeps up to 9 examples: pick fewer, or remove some in the voice editor first.".into());
    }
    let mut voice = serde_json::Map::new();
    if !picks.is_empty() {
        voice.insert("examples".into(), json!(examples));
    }
    if let Some(level) = reading_level.filter(|l| !l.trim().is_empty()) {
        voice.insert("reading_level".into(), json!(level));
    }
    if voice.is_empty() {
        return Err("Pick at least one sentence.".into());
    }
    let mut next = current.clone();
    let (changes, warnings) = jugg_brand::edit::apply_edit(&mut next, &json!({ "voice": voice }))?;
    crate::voice::propose(&st.site, &next, changes, warnings, "owner", user).await.map(|_| ())
}
