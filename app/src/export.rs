//! Final export: the one check every deliverable crosses on its way out — an
//! asset download, an icon-set ZIP, the images in a website release.
//!
//! The brand gate judges an asset when it's made; this judges the bytes that
//! actually leave, after any resize, re-encode or packaging, and records the
//! result bound to those bytes, where they went and the policy revision. Only
//! approved (`final`) assets leave, their stored file must still be the one
//! that was approved, and a broken or blank derivative never ships. Design notes
//! are the owner's call; these checks are not overridable.

use jugg_db::sqlx::{self, SqlitePool};
use serde::Serialize;

/// Bump when the export rules change, so old results are told apart.
pub const POLICY: i64 = 1;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Finding {
    /// Stops the export (never skippable, not even with Publish anyway).
    pub blocking: bool,
    pub message: String,
}

impl Finding {
    fn block(message: impl Into<String>) -> Self {
        Self { blocking: true, message: message.into() }
    }
}

pub fn blocked(findings: &[Finding]) -> bool {
    findings.iter().any(|f| f.blocking)
}

/// The status and stored hash of an asset that is about to leave.
pub fn asset_state(status: &str, discarded: bool, stored_sha: &str, bytes: &[u8]) -> Vec<Finding> {
    let mut out = Vec::new();
    if discarded {
        out.push(Finding::block("it was discarded"));
    } else if status != "final" {
        out.push(Finding::block(format!("it isn't approved yet ({})", if status == "rejected" { "it didn't pass the brand check" } else { "waiting for your review" })));
    }
    if jugg_crypto::sha256_hex(bytes) != stored_sha {
        out.push(Finding::block("the file changed after it was approved"));
    }
    out
}

/// Rights: an image the owner added must say where it's from before it leaves
/// (theirs, licensed, or AI-made). Not overridable: it's the owner's statement,
/// not a design call. Generated and rendered assets carry their own record;
/// assets from before records were kept (no origin) aren't blocked.
pub fn rights(origin: Option<&str>, rights: Option<&str>) -> Vec<Finding> {
    match (origin, rights) {
        (Some("upload"), Some("own" | "licensed" | "ai")) => vec![],
        (Some("upload"), _) => vec![Finding::block("you haven't said where this image is from (yours, licensed, or made with AI)")],
        _ => vec![],
    }
}

/// Check one outgoing file by what it claims to be (its extension).
pub fn check_bytes(name: &str, bytes: &[u8]) -> Vec<Finding> {
    if bytes.is_empty() {
        return vec![Finding::block(format!("{name} is empty"))];
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" => raster(name, bytes),
        "svg" => svg(name, bytes),
        "pdf" if !bytes.starts_with(b"%PDF-") => vec![Finding::block(format!("{name} isn't a readable PDF"))],
        "eps" if !bytes.starts_with(b"%!PS") => vec![Finding::block(format!("{name} isn't a readable EPS"))],
        "zip" if !bytes.starts_with(b"PK") => vec![Finding::block(format!("{name} isn't a readable ZIP"))],
        _ => vec![],
    }
}

fn raster(name: &str, bytes: &[u8]) -> Vec<Finding> {
    let Ok(img) = image::load_from_memory(bytes) else {
        return vec![Finding::block(format!("{name} can't be opened as an image"))];
    };
    if img.width() == 0 || img.height() == 0 {
        return vec![Finding::block(format!("{name} has no pixels"))];
    }
    let rgba = img.to_rgba8();
    let step = ((rgba.width() as usize * rgba.height() as usize) / 40_000).max(1);
    let mut first = None;
    let (mut visible, mut varied) = (false, false);
    for p in rgba.pixels().step_by(step) {
        if p[3] > 8 {
            visible = true;
        }
        match first {
            None => first = Some(*p),
            Some(f) if f != *p => varied = true,
            _ => {}
        }
        if visible && varied {
            return vec![];
        }
    }
    if !visible {
        vec![Finding::block(format!("{name} came out fully transparent"))]
    } else {
        vec![Finding::block(format!("{name} came out as one flat colour"))]
    }
}

fn svg(name: &str, bytes: &[u8]) -> Vec<Finding> {
    let Ok(s) = std::str::from_utf8(bytes) else { return vec![Finding::block(format!("{name} isn't a readable SVG"))] };
    let low = s.to_ascii_lowercase();
    if !low.contains("<svg") {
        return vec![Finding::block(format!("{name} isn't a readable SVG"))];
    }
    let mut out = Vec::new();
    if !low.trim_end().ends_with("</svg>") && !low.trim_end().ends_with("/>") {
        out.push(Finding::block(format!("{name} is cut off (no closing </svg>)")));
    }
    if low.contains("<!entity") || low.contains("<!doctype") {
        out.push(Finding::block(format!("{name} declares entities")));
    }
    if low.contains("<script") || low.contains("javascript:") || has_event_handler(&low) {
        out.push(Finding::block(format!("{name} contains script")));
    }
    // Any reference that leaves the file: href / xlink:href / src = "http…" or "//…",
    // url(http…), @import, with any spacing or quoting.
    static OUTSIDE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let outside = OUTSIDE.get_or_init(|| regex::Regex::new(r#"(?:href|src)\s*=\s*["']?\s*(?:[a-z][a-z0-9+.-]*:|//)|url\(\s*["']?\s*(?:[a-z][a-z0-9+.-]*:|//)|@import"#).expect("valid pattern"));
    for m in outside.find_iter(&low) {
        // Inline images (data:) stay inside the file.
        if !m.as_str().ends_with("data:") {
            out.push(Finding::block(format!("{name} loads a file from elsewhere")));
            break;
        }
    }
    out
}

/// ` onload=`, ` onclick =` …: an inline event handler attribute.
fn has_event_handler(low: &str) -> bool {
    let b = low.as_bytes();
    let mut i = 0;
    while let Some(off) = low[i..].find("on") {
        let at = i + off;
        let before = at.checked_sub(1).map(|j| b[j]);
        if matches!(before, Some(b' ' | b'\n' | b'\t' | b'\r' | b'/' | b'"' | b'\'')) {
            let mut j = at + 2;
            while j < b.len() && b[j].is_ascii_alphabetic() {
                j += 1;
            }
            let name_len = j - at - 2;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            if name_len >= 3 && j < b.len() && b[j] == b'=' {
                return true;
            }
        }
        i = at + 2;
    }
    false
}

/// Keep the result, bound to the bytes that left and where they went.
pub async fn record(pool: &SqlitePool, asset: Option<&str>, destination: &str, sha256: &str, findings: &[Finding], user: Option<&str>) {
    let _ = sqlx::query("INSERT INTO export_checks (id, asset_id, destination, sha256, policy, passed, findings_json, user_id, created_at) VALUES (?,?,?,?,?,?,?,?,?)")
        .bind(jugg_core::new_id())
        .bind(asset)
        .bind(destination)
        .bind(sha256)
        .bind(POLICY)
        .bind(!blocked(findings))
        .bind(serde_json::to_string(findings).unwrap_or_else(|_| "[]".into()))
        .bind(user)
        .bind(jugg_core::now_unix())
        .execute(pool)
        .await;
}

/// One plain sentence for the owner.
pub fn explain(what: &str, findings: &[Finding]) -> String {
    let reasons: Vec<&str> = findings.iter().filter(|f| f.blocking).map(|f| f.message.as_str()).collect();
    format!("{what} can't be exported: {}.", reasons.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(img: image::RgbaImage) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn broken_blank_and_flat_derivatives_block() {
        assert!(blocked(&check_bytes("a.png", b"")));
        assert!(blocked(&check_bytes("a.png", b"not an image")));
        assert!(blocked(&check_bytes("a.png", &png(image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 0, 0]))))));
        assert!(blocked(&check_bytes("a.jpg", &png(image::RgbaImage::from_pixel(32, 32, image::Rgba([200, 30, 30, 255]))))));
        let mut icon = image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 0, 0]));
        for x in 8..24 {
            icon.put_pixel(x, 16, image::Rgba([52, 52, 58, 255]));
        }
        assert!(check_bytes("icon.png", &png(icon)).is_empty(), "a mark on transparency is fine");
    }

    #[test]
    fn svgs_must_be_inert_and_self_contained() {
        assert!(check_bytes("a.svg", br#"<svg viewBox="0 0 1 1"><path d="M0 0"/></svg>"#).is_empty());
        assert!(check_bytes("a.svg", br##"<svg><use href="#icon-cart"/></svg>"##).is_empty());
        assert!(blocked(&check_bytes("a.svg", br#"<svg><script>alert(1)</script></svg>"#)));
        assert!(blocked(&check_bytes("a.svg", br#"<svg onload="x()"></svg>"#)));
        assert!(blocked(&check_bytes("a.svg", br#"<svg><image href="https://evil.test/x.png"/></svg>"#)));
        assert!(blocked(&check_bytes("a.svg", b"hello")));
        assert!(blocked(&check_bytes("a.svg", br#"<svg><image href = "https://evil.test/x.png"/></svg>"#)));
        assert!(blocked(&check_bytes("a.svg", br#"<svg><style>@import "x.css";</style></svg>"#)));
        assert!(blocked(&check_bytes("a.svg", br#"<svg><rect style="fill:url( 'http://x.test/p' )"/></svg>"#)));
        assert!(blocked(&check_bytes("a.svg", br#"<svg viewBox="0 0 1 1"><path d="M0"#)), "truncated");
        assert!(check_bytes("a.svg", br#"<svg><image href="data:image/png;base64,AAAA"/><rect fill="url(#g)"/></svg>"#).is_empty());
        // Words that merely contain "on" aren't handlers.
        assert!(check_bytes("a.svg", br#"<svg><title>Icon done</title><g font="mono"/></svg>"#).is_empty());
    }

    #[test]
    fn only_the_approved_unchanged_file_leaves() {
        let bytes = b"logo";
        let sha = jugg_crypto::sha256_hex(bytes);
        assert!(asset_state("final", false, &sha, bytes).is_empty());
        assert!(blocked(&asset_state("review", false, &sha, bytes)));
        assert!(blocked(&asset_state("rejected", false, &sha, bytes)));
        assert!(blocked(&asset_state("final", true, &sha, bytes)));
        assert!(blocked(&asset_state("final", false, &sha, b"logo, edited")));
    }

    #[test]
    fn uploads_need_a_rights_answer() {
        assert!(blocked(&rights(Some("upload"), None)));
        assert!(blocked(&rights(Some("upload"), Some("unknown"))));
        assert!(rights(Some("upload"), Some("licensed")).is_empty());
        assert!(rights(Some("generated"), None).is_empty());
        assert!(rights(None, None).is_empty(), "older assets keep working");
    }

    #[test]
    fn other_formats_by_signature() {
        assert!(check_bytes("a.pdf", b"%PDF-1.7 ...").is_empty());
        assert!(blocked(&check_bytes("a.pdf", b"<html>")));
        assert!(check_bytes("a.txt", b"anything").is_empty());
    }
}
