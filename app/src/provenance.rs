//! Provenance: what the original bytes of an image say about where it came
//! from, read once at the first raw-byte boundary (before the file is cleaned,
//! which re-encodes it and drops metadata and content credentials).
//!
//! Bounded local parsing only: a scan for content-credential containers (C2PA
//! JUMBF boxes) and AI-source markers (IPTC digital source type), and the EXIF
//! IFD0 for GPS and camera make/model. Credentials are recorded as present but
//! not verified: no signature is checked here, so a credential is never treated
//! as proof, and a missing one never makes an image "human-made". Rights are a
//! separate decision the owner makes.

use serde::{Deserialize, Serialize};

/// Only this much of a file is scanned for markers.
const SCAN_LIMIT: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Evidence {
    pub original_sha256: String,
    pub original_bytes: u64,
    pub format: String,
    /// absent | present_unverified
    pub credentials: String,
    /// The file declared itself AI-made (IPTC digital source type / C2PA action).
    pub ai_marker: bool,
    /// GPS position in the original (removed when the file was cleaned).
    pub gps: bool,
    /// Camera make or model in the original (removed when the file was cleaned).
    pub device: bool,
}

/// How an asset was made.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Source {
    /// generated | upload
    pub method: String,
    /// "OpenAI API", "OpenRouter", "ChatGPT (Codex)"; for uploads, what the owner said.
    pub provider: Option<String>,
    pub model: Option<String>,
    /// For an upload: what the owner declared when adding it, if anything.
    pub declared: Option<String>,
}

impl Source {
    pub fn generated(provider: &str, model: Option<String>) -> Self {
        Self { method: "generated".into(), provider: Some(provider.into()), model, declared: None }
    }
    pub fn upload(declared: Option<&str>) -> Self {
        Self { method: "upload".into(), declared: declared.map(str::to_string), ..Default::default() }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

pub fn inspect(bytes: &[u8]) -> Evidence {
    let scan = &bytes[..bytes.len().min(SCAN_LIMIT)];
    let format = image::guess_format(bytes).map(|f| format!("{f:?}").to_lowercase()).unwrap_or_else(|_| "unknown".into());
    // C2PA manifests live in JUMBF boxes: a PNG `caBX` chunk, a JPEG APP11
    // segment or a WebP `C2PA` chunk, each labelled "c2pa".
    let jumbf = contains(scan, b"jumb") && contains(scan, b"c2pa");
    let credentials = if jumbf || contains(scan, b"caBX") { "present_unverified" } else { "absent" };
    let ai_marker = contains(scan, b"trainedAlgorithmicMedia") || contains(scan, b"compositeSynthetic") || contains(scan, b"c2pa.created") && contains(scan, b"trainedAlgorithmic");
    let (gps, device) = exif_flags(bytes);
    Evidence { original_sha256: jugg_crypto::sha256_hex(bytes), original_bytes: bytes.len() as u64, format, credentials: credentials.into(), ai_marker, gps, device }
}

/// (GPS present, camera make/model present) from the EXIF IFD0.
fn exif_flags(bytes: &[u8]) -> (bool, bool) {
    use image::ImageDecoder;
    let exif = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_decoder().ok())
        .and_then(|mut d| d.exif_metadata().ok().flatten());
    match exif {
        Some(e) => ifd0_tags(e.strip_prefix(b"Exif\0\0").unwrap_or(&e)),
        None => (false, false),
    }
}

/// Read the tag numbers of a TIFF header's first IFD (bounded, no allocation).
fn ifd0_tags(t: &[u8]) -> (bool, bool) {
    let big = match t.get(0..2) {
        Some(b"II") => false,
        Some(b"MM") => true,
        _ => return (false, false),
    };
    let u16_at = |i: usize| t.get(i..i + 2).map(|b| if big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) });
    let u32_at = |i: usize| t.get(i..i + 4).map(|b| if big { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) });
    let Some(ifd) = u32_at(4).map(|o| o as usize) else { return (false, false) };
    let Some(count) = u16_at(ifd) else { return (false, false) };
    let (mut gps, mut device) = (false, false);
    for n in 0..count.min(512) as usize {
        match u16_at(ifd + 2 + n * 12) {
            Some(0x8825) => gps = true,
            Some(0x010F | 0x0110) => device = true,
            Some(_) => {}
            None => break,
        }
    }
    (gps, device)
}

/// The record kept with the asset: how it was made plus what the original said.
pub fn record(source: &Source, ev: &Evidence) -> serde_json::Value {
    serde_json::json!({
        "method": source.method,
        "provider": source.provider,
        "model": source.model,
        "declared": source.declared,
        "original_sha256": ev.original_sha256,
        "original_bytes": ev.original_bytes,
        "format": ev.format,
        "credentials": ev.credentials,
        "ai_marker": ev.ai_marker,
        "gps_removed": ev.gps,
        "device_removed": ev.device,
        "cleaned": true,
        "recorded_at": jugg_core::now_unix(),
    })
}

/// Is this asset AI-made, as far as the record goes (its own origin, its
/// declared rights, or an AI marker in the original)?
pub fn is_ai(origin: Option<&str>, rights: Option<&str>, record: &serde_json::Value) -> bool {
    origin == Some("generated") || rights == Some("ai") || record["ai_marker"] == true
}

/// Plain words for the asset card.
pub fn label(origin: Option<&str>, rights: Option<&str>, record: &serde_json::Value) -> String {
    let made = match origin {
        Some("generated") => {
            let p = record["provider"].as_str().unwrap_or("an image model");
            match record["model"].as_str().filter(|m| !m.is_empty()) {
                Some(m) => format!("Made with AI ({p}, {m})"),
                None => format!("Made with AI ({p})"),
            }
        }
        Some("upload") => match rights {
            Some("own") => "Added by you: yours".into(),
            Some("licensed") => "Added by you: licensed".into(),
            Some("ai") => match record["declared"].as_str() {
                Some(d) => format!("Added by you: {d}"),
                None => "Added by you: made with AI".into(),
            },
            _ => "Added by you: where it's from isn't recorded".into(),
        },
        Some("derived") => "Made from another asset".into(),
        Some("rendered") => "Made here from your brand".into(),
        _ => return String::new(),
    };
    let creds = if record["credentials"] == "present_unverified" { " · had content credentials (not verified; removed when cleaned)" } else { "" };
    let private = if record["gps_removed"] == true { " · location data removed" } else { "" };
    format!("{made}{creds}{private}")
}


#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]))).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn plain_file_has_no_evidence_and_is_not_called_human() {
        let ev = inspect(&png());
        assert_eq!(ev.credentials, "absent");
        assert!(!ev.ai_marker && !ev.gps && !ev.device);
        assert_eq!(ev.format, "png");
        // No credential never means human-made: an upload stays unknown.
        let rec = record(&Source::upload(None), &ev);
        assert_eq!(label(Some("upload"), None, &rec), "Added by you: where it's from isn't recorded");
        assert!(!is_ai(Some("upload"), None, &rec));
    }

    #[test]
    fn credentials_and_ai_markers_are_noticed_not_trusted() {
        let mut b = png();
        b.extend_from_slice(b"....jumb....c2pa....trainedAlgorithmicMedia");
        let ev = inspect(&b);
        assert_eq!(ev.credentials, "present_unverified");
        assert!(ev.ai_marker);
        let rec = record(&Source::upload(None), &ev);
        assert!(is_ai(Some("upload"), None, &rec));
        assert!(label(Some("upload"), None, &rec).contains("not verified"));
    }

    #[test]
    fn exif_gps_and_camera_are_found_in_ifd0() {
        // Little-endian TIFF: IFD0 at 8 with Make (0x010F) and GPS pointer (0x8825).
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        t.extend_from_slice(&2u16.to_le_bytes());
        t.extend_from_slice(&[0x0F, 0x01, 2, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        t.extend_from_slice(&[0x25, 0x88, 4, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(ifd0_tags(&t), (true, true));
        assert_eq!(ifd0_tags(b"junk"), (false, false));
        // A count running past the end stops safely.
        let mut short = b"MM\0*\0\0\0\x08".to_vec();
        short.extend_from_slice(&[0xFF, 0xFF]);
        assert_eq!(ifd0_tags(&short), (false, false));
    }

    #[test]
    fn generated_label_names_provider_and_model() {
        let rec = record(&Source::generated("OpenRouter", Some("google/gemini-3-image".into())), &inspect(&png()));
        assert_eq!(label(Some("generated"), None, &rec), "Made with AI (OpenRouter, google/gemini-3-image)");
    }
}
