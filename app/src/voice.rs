//! Brand voice revisions: a change to how the business sounds is proposed
//! (in the voice editor or from chat), shown to the owner as a preview of exactly
//! what writing tools will be given, and only takes effect when the owner
//! approves it. Approval saves a new brand version, so undo works as for any
//! brand change. Until then every turn keeps writing in the approved voice.

use crate::site::SiteEnv;
use jugg_brand::{BrandStandards, Voice};
use jugg_db::sqlx;
use serde_json::json;

#[derive(Debug, Clone)]
pub struct Draft {
    pub id: String,
    pub voice: Voice,
    pub changes: Vec<String>,
    pub warnings: Vec<String>,
    pub source: String,
    pub created_at: i64,
}

/// Which parts of the voice differ (names only: audit events never carry the text).
pub fn changed_fields(a: &Voice, b: &Voice) -> Vec<&'static str> {
    let mut f = Vec::new();
    if a.traits != b.traits {
        f.push("traits");
    }
    if a.reading_level != b.reading_level {
        f.push("reading_level");
    }
    if a.banned_phrases != b.banned_phrases || a.cleared != b.cleared {
        f.push("banned_phrases");
    }
    if a.prefer != b.prefer {
        f.push("prefer");
    }
    if a.sample != b.sample {
        f.push("sample");
    }
    if a.examples != b.examples {
        f.push("examples");
    }
    f
}

async fn active_version(env: &SiteEnv) -> Result<i64, String> {
    sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM brands").fetch_one(&env.pool).await.map_err(|e| e.to_string())
}

/// Store `next` (the brand with the proposed voice) as the open proposal,
/// replacing any earlier one. Nothing the agent writes changes until approval.
pub async fn propose(env: &SiteEnv, next: &BrandStandards, changes: Vec<String>, warnings: Vec<String>, source: &str, by: &str) -> Result<Draft, String> {
    let current = env.brand.read().await.clone();
    let fields = changed_fields(&current.voice, &next.voice);
    if fields.is_empty() {
        return Err("nothing to change: the voice already says that".into());
    }
    // Discard-then-insert as one step: never two open proposals.
    static PROPOSING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = PROPOSING.lock().await;
    let base = active_version(env).await?;
    let now = jugg_core::now_unix();
    sqlx::query("UPDATE voice_revisions SET status = 'discarded', decided_by = ?, decided_at = ? WHERE status = 'draft'").bind(by).bind(now).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let id = jugg_core::new_id();
    sqlx::query("INSERT INTO voice_revisions (id, base_version, voice_json, changes_json, warnings_json, source, status, created_by, created_at) VALUES (?,?,?,?,?,?,'draft',?,?)")
        .bind(&id)
        .bind(base)
        .bind(serde_json::to_string(&next.voice).map_err(|e| e.to_string())?)
        .bind(serde_json::to_string(&changes).unwrap_or_default())
        .bind(serde_json::to_string(&warnings).unwrap_or_default())
        .bind(source)
        .bind(by)
        .bind(now)
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), by, "brand.voice_proposed", &json!({ "revision": id, "source": source, "fields": fields })).await;
    Ok(Draft { id, voice: next.voice.clone(), changes, warnings, source: source.into(), created_at: now })
}

/// The open proposal, if any.
pub async fn pending(env: &SiteEnv) -> Option<Draft> {
    let row: Option<(String, String, String, String, String, i64)> =
        sqlx::query_as("SELECT id, voice_json, changes_json, warnings_json, source, created_at FROM voice_revisions WHERE status = 'draft' ORDER BY created_at DESC LIMIT 1").fetch_optional(&env.pool).await.ok().flatten();
    let (id, voice, changes, warnings, source, created_at) = row?;
    Some(Draft {
        id,
        voice: serde_json::from_str(&voice).ok()?,
        changes: serde_json::from_str(&changes).unwrap_or_default(),
        warnings: serde_json::from_str(&warnings).unwrap_or_default(),
        source,
        created_at,
    })
}

/// The owner approves: the proposal becomes the brand's voice (a new version).
/// Refused if the voice was changed some other way after it was proposed.
pub async fn approve(env: &SiteEnv, id: &str, by: &str) -> Result<i64, String> {
    let row: Option<(String, i64, String)> = sqlx::query_as("SELECT voice_json, base_version, status FROM voice_revisions WHERE id = ?").bind(id).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let (voice, base, status) = row.ok_or("That voice change is gone.")?;
    if status != "draft" {
        return Err("That voice change was already decided.".into());
    }
    let voice: Voice = serde_json::from_str(&voice).map_err(|e| e.to_string())?;
    let current = env.brand.read().await.clone();
    let base_json: Option<String> = sqlx::query_scalar("SELECT standards_json FROM brands WHERE version = ?").bind(base).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let base_voice = base_json.and_then(|j| serde_json::from_str::<BrandStandards>(&j).ok()).map(|b| b.voice);
    if base_voice.as_ref().is_some_and(|v| *v != current.voice) {
        sqlx::query("UPDATE voice_revisions SET status = 'stale', decided_at = ? WHERE id = ? AND status = 'draft'").bind(jugg_core::now_unix()).bind(id).execute(&env.pool).await.map_err(|e| e.to_string())?;
        return Err("The voice changed after this was proposed, so it wasn't applied. Open the editor and make the change again.".into());
    }
    // Compare-and-set, so a double click approves once.
    let won = sqlx::query("UPDATE voice_revisions SET status = 'approved', decided_by = ?, decided_at = ? WHERE id = ? AND status = 'draft'").bind(by).bind(jugg_core::now_unix()).bind(id).execute(&env.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if won == 0 {
        return Err("That voice change was already decided.".into());
    }
    // Re-read the active brand after winning, so an edit saved meanwhile isn't lost.
    let mut next = env.brand.read().await.clone();
    next.voice = voice;
    if let Err(e) = crate::studio::save_brand(env, &next).await {
        // Not applied: put the proposal back so the owner can try again.
        let _ = sqlx::query("UPDATE voice_revisions SET status = 'draft', decided_by = NULL, decided_at = NULL WHERE id = ? AND status = 'approved'").bind(id).execute(&env.pool).await;
        return Err(e);
    }
    let version = active_version(env).await?;
    sqlx::query("UPDATE voice_revisions SET brand_version = ? WHERE id = ?").bind(version).bind(id).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), by, "brand.voice_approved", &json!({ "revision": id, "version": version, "fields": changed_fields(&current.voice, &next.voice) })).await;
    Ok(version)
}

pub async fn discard(env: &SiteEnv, id: &str, by: &str) -> Result<(), String> {
    let n = sqlx::query("UPDATE voice_revisions SET status = 'discarded', decided_by = ?, decided_at = ? WHERE id = ? AND status = 'draft'").bind(by).bind(jugg_core::now_unix()).bind(id).execute(&env.pool).await.map_err(|e| e.to_string())?.rows_affected();
    if n == 0 {
        return Err("That voice change was already decided.".into());
    }
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), by, "brand.voice_discarded", &json!({ "revision": id })).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_names_fields_not_text() {
        let a = Voice::default();
        let mut b = a.clone();
        b.sample = "A private sentence".into();
        b.cleared = vec!["banned_phrases".into()];
        assert_eq!(changed_fields(&a, &b), vec!["banned_phrases", "sample"]);
        assert!(changed_fields(&a, &a).is_empty());
    }
}
