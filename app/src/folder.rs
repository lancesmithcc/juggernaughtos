//! The brand's working folder on the owner's Mac: chosen when a brand starts, and
//! kept up to date with every approved file (a folder per kind) and the current
//! brand standards (`brand.json`). The workspace database stays the source of
//! truth; the folder is the owner's own copy to open, share and back up.

use crate::site::SiteEnv;
use jugg_db::sqlx;
use serde_json::json;
use std::path::{Path, PathBuf};

const KEY: &str = "working_folder";

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute())
}

/// The suggested folder for a business: ~/Documents/Juggernaught/<name>.
pub fn suggested(business: &str) -> String {
    let name: String = business.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':')).collect::<String>().trim().chars().take(60).collect();
    let name = if name.is_empty() { "My brand".to_string() } else { name };
    home().map(|h| h.join("Documents").join("Juggernaught").join(name).display().to_string()).unwrap_or_default()
}

/// A folder the owner may use: absolute (a leading ~ is their home), inside their
/// home folder, not a hidden or system folder, and no `..`.
pub fn clean(path: &str) -> Result<PathBuf, String> {
    let path = path.trim();
    let home = home().ok_or("No home folder.")?;
    let p = match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.clone(),
        None => PathBuf::from(path),
    };
    if !p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("Choose a full folder path, like ~/Documents/My Brand.".into());
    }
    if !p.starts_with(&home) || p == home {
        return Err("Choose a folder inside your home folder (Documents, Desktop…), not the home folder itself.".into());
    }
    let rel = p.strip_prefix(&home).map_err(|_| "That folder isn't usable.")?;
    if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) || rel.starts_with("Library") {
        return Err("Choose an ordinary folder (not a hidden or Library folder).".into());
    }
    Ok(p)
}

/// The working folder, if one is set.
pub async fn get(env: &SiteEnv) -> Option<PathBuf> {
    let v: Option<String> = sqlx::query_scalar("SELECT json_extract(value_json, '$.path') FROM settings WHERE key = ?").bind(KEY).fetch_optional(&env.pool).await.ok().flatten().flatten();
    v.and_then(|p| clean(&p).ok())
}

/// Set the working folder (made if missing) and fill it with what's approved so far.
pub async fn set(env: &SiteEnv, user: &str, path: &str) -> Result<String, String> {
    let p = clean(path)?;
    std::fs::create_dir_all(&p).map_err(|e| format!("Couldn't make that folder: {e}"))?;
    let shown = p.display().to_string();
    sqlx::query("INSERT INTO settings (key, value_json, updated_at) VALUES (?,?,?) ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at")
        .bind(KEY)
        .bind(json!({ "path": shown }).to_string())
        .bind(jugg_core::now_unix())
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), user, "folder.set", &json!({})).await;
    sync_all(env).await;
    Ok(shown)
}

/// Sub-folder for an asset kind.
fn kind_dir(kind: &str) -> &'static str {
    match kind {
        "logo" | "logo_vector" => "Logos",
        "business_card" => "Business cards",
        "email_signature" => "Email signatures",
        "social_post" => "Social",
        "video" | "audio" => "Video and audio",
        "image" | "texture" => "Images",
        "icon_set" => "Icons",
        "poster" | "pdf" => "Print and documents",
        _ => "Other",
    }
}

fn safe(title: &str) -> String {
    let s: String = title.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')' | '.') { c } else { '-' }).collect();
    let s = s.trim().trim_matches('.').chars().take(100).collect::<String>();
    if s.is_empty() { "file".into() } else { s }
}

/// Copy one approved asset into the folder (replacing an older copy of the same asset).
pub async fn sync_asset(env: &SiteEnv, id: &str) {
    let Some(root) = get(env).await else { return };
    let row: Option<(String, String, String, String, Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT a.kind, a.title, a.status, a.storage_path, a.discarded_at, (SELECT p.title FROM assets p WHERE p.id = a.parent_id) FROM assets a WHERE a.id = ?",
    )
    .bind(id)
    .fetch_optional(&env.pool)
    .await
    .ok()
    .flatten();
    let Some((kind, title, status, stored, discarded, parent)) = row else { return };
    if status != "final" || discarded.is_some() || stored.contains('/') || stored.contains("..") {
        return;
    }
    let ext = stored.rsplit('.').next().unwrap_or("bin");
    // A logo and its formats share a folder named after the logo; each format file
    // is named by what it is ("Vector (SVG)"), so two logos never overwrite each other.
    let (dir, title) = match (kind.as_str(), parent) {
        ("logo" | "logo_vector", Some(p)) => (root.join(kind_dir(&kind)).join(safe(&p)), title.rsplit(" · ").next().unwrap_or(&title).to_string()),
        ("logo" | "logo_vector", None) => (root.join(kind_dir(&kind)).join(safe(&title)), "Original".to_string()),
        _ => (root.join(kind_dir(&kind)), title),
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let to = dir.join(format!("{}.{ext}", safe(&title)));
    if let Err(e) = copy_if_changed(&env.cfg.assets_dir().join(&stored), &to) {
        tracing::warn!(error = %e, "working folder: copy failed");
    }
}

fn copy_if_changed(from: &Path, to: &Path) -> std::io::Result<()> {
    let bytes = std::fs::read(from)?;
    if std::fs::read(to).ok().as_deref() == Some(bytes.as_slice()) {
        return Ok(());
    }
    // Write beside it, then swap: a half-written file never shows in Finder.
    let tmp = to.with_extension("part");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, to)
}

/// The current brand standards as `brand.json` in the folder.
pub async fn sync_brand(env: &SiteEnv) {
    let Some(root) = get(env).await else { return };
    let b = env.brand.read().await.clone();
    if let Ok(text) = serde_json::to_string_pretty(&json!({ "format": "juggernaught-brand", "version": 1, "exported_at": jugg_core::now_unix(), "brand": b })) {
        let tmp = root.join("brand.json.part");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, root.join("brand.json"));
        }
    }
}

/// Everything approved so far, plus the brand.
pub async fn sync_all(env: &SiteEnv) {
    sync_brand(env).await;
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM assets WHERE status = 'final' AND discarded_at IS NULL").fetch_all(&env.pool).await.unwrap_or_default();
    for id in ids {
        sync_asset(env, &id).await;
    }
}

/// The Mac's own folder picker (macOS, app window only). `None` when cancelled.
pub async fn pick(start: &str) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let start = clean(start).ok().filter(|p| p.exists()).or_else(|| home().map(|h| h.join("Documents")));
        let default = start.map(|p| format!(" default location (POSIX file \"{}\")", p.display().to_string().replace(['"', '\\'], ""))).unwrap_or_default();
        let script = format!("POSIX path of (choose folder with prompt \"Choose where to keep your brand's files\"{default})");
        let out = tokio::process::Command::new("/usr/bin/osascript").arg("-e").arg(script).output().await.map_err(|e| e.to_string())?;
        if !out.status.success() {
            // -128: the owner cancelled.
            return Ok(None);
        }
        let p = String::from_utf8_lossy(&out.stdout).trim().trim_end_matches('/').to_string();
        Ok(Some(p))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = start;
        Err("Choosing a folder works in the Mac app.".into())
    }
}

/// Show the folder in Finder (macOS, app window only).
pub async fn reveal(env: &SiteEnv) -> Result<(), String> {
    let p = get(env).await.ok_or("No working folder yet.")?;
    #[cfg(target_os = "macos")]
    {
        tokio::process::Command::new("/usr/bin/open").arg(&p).status().await.map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = p;
        Err("Opening the folder works in the Mac app.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_stay_in_home_and_visible() {
        let home = home().unwrap();
        assert_eq!(clean("~/Documents/Dilly").unwrap(), home.join("Documents/Dilly"));
        assert!(clean("/etc").is_err());
        assert!(clean("~").is_err());
        assert!(clean("~/Documents/../.ssh").is_err());
        assert!(clean("~/.config/x").is_err());
        assert!(clean("~/Library/Mail").is_err());
        assert!(clean("Documents").is_err());
        assert!(suggested("Dilly / Pickles").ends_with("Documents/Juggernaught/Dilly  Pickles"), "{}", suggested("Dilly / Pickles"));
        assert_eq!(safe("Logo · Main: v2"), "Logo - Main- v2");
    }
}
