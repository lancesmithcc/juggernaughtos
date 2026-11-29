//! Provenance: what the original bytes of an image say about where it came
//! from, read once at the first raw-byte boundary (before the file is cleaned,
//! which re-encodes it and drops metadata and content credentials).
//!
//! C2PA verification is offline and signer trust requires a local certificate
//! pin. IPTC source markers and EXIF tags are retained as separate evidence.
//! Rights are a separate decision the owner makes.

use c2pa::assertions::{Actions, DigitalSourceType};
use c2pa::{Context, Reader, ValidationState};
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read};
use std::path::Path;
use std::time::{Duration, Instant};

const C2PA_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_SIGNER_BUNDLE_BYTES: u64 = 1024 * 1024;
static C2PA_WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Evidence {
    pub original_sha256: String,
    pub original_bytes: u64,
    pub format: String,
    /// absent | invalid | untrusted | validated
    pub credentials: String,
    #[serde(default)]
    pub signer: Option<String>,
    #[serde(default)]
    pub claim_generator: Option<String>,
    #[serde(default)]
    pub ai_actions: Vec<AiAction>,
    /// The file declared itself AI-made (IPTC digital source type / C2PA action).
    pub ai_marker: bool,
    /// GPS position in the original (removed when the file was cleaned).
    pub gps: bool,
    /// Camera make or model in the original (removed when the file was cleaned).
    pub device: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AiAction {
    pub action: String,
    pub digital_source_type: String,
}

#[derive(Default)]
struct CredentialEvidence {
    signer: Option<String>,
    claim_generator: Option<String>,
    ai_actions: Vec<AiAction>,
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
        Self {
            method: "generated".into(),
            provider: Some(provider.into()),
            model,
            declared: None,
        }
    }
    pub fn upload(declared: Option<&str>) -> Self {
        Self {
            method: "upload".into(),
            declared: declared.map(str::to_string),
            ..Default::default()
        }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

pub async fn inspect(bytes: &[u8], trusted_signers: Option<&Path>) -> Evidence {
    let image_format = image::guess_format(bytes).ok();
    let format = image_format
        .map(|format| format!("{format:?}").to_lowercase())
        .unwrap_or_else(|| "unknown".into());
    let (credentials, credential) = match image_format {
        Some(
            image::ImageFormat::Png
            | image::ImageFormat::Jpeg
            | image::ImageFormat::WebP
            | image::ImageFormat::Gif,
        ) if bytes.len() <= crate::images::MAX_UPLOAD_BYTES => {
            inspect_credentials(bytes, &format, trusted_signers).await
        }
        _ => ("absent", CredentialEvidence::default()),
    };
    let ai_marker = !credential.ai_actions.is_empty()
        || contains(bytes, b"trainedAlgorithmicMedia")
        || contains(bytes, b"compositeSynthetic")
        || contains(bytes, b"c2pa.created") && contains(bytes, b"trainedAlgorithmic");
    let (gps, device) = exif_flags(bytes);
    Evidence {
        original_sha256: jugg_crypto::sha256_hex(bytes),
        original_bytes: bytes.len() as u64,
        format,
        credentials: credentials.into(),
        signer: credential.signer,
        claim_generator: credential.claim_generator,
        ai_actions: credential.ai_actions,
        ai_marker,
        gps,
        device,
    }
}

async fn inspect_credentials(
    bytes: &[u8],
    format: &str,
    trusted_signers: Option<&Path>,
) -> (&'static str, CredentialEvidence) {
    let deadline = Instant::now() + C2PA_TIMEOUT;
    let result = tokio::time::timeout_at(deadline.into(), async {
        let permit = C2PA_WORKERS
            .acquire()
            .await
            .expect("C2PA semaphore stays open");
        let bytes = bytes.to_vec();
        let format = format.to_owned();
        let trusted_signers = trusted_signers.map(Path::to_path_buf);
        tokio::task::spawn_blocking(move || {
            // Hold the permit until SDK parsing actually stops, even if the
            // request timed out or disconnected while the worker was running.
            let _permit = permit;
            verify_credentials(&bytes, &format, trusted_signers.as_deref(), deadline)
        })
        .await
    })
    .await;
    match result {
        Ok(Ok(evidence)) if Instant::now() < deadline => evidence,
        _ => {
            tracing::warn!("C2PA validation did not complete");
            ("invalid", CredentialEvidence::default())
        }
    }
}

fn verify_credentials(
    bytes: &[u8],
    format: &str,
    trusted_signers: Option<&Path>,
    deadline: Instant,
) -> (&'static str, CredentialEvidence) {
    if Instant::now() >= deadline {
        return ("invalid", CredentialEvidence::default());
    }
    // Extract the embedded store directly. Reader::with_stream also looks for
    // remote manifest URLs in XMP, even when fetching is disabled.
    let embedded = match c2pa::jumbf_io::load_jumbf_from_memory(format, bytes) {
        Ok(embedded) => embedded,
        Err(c2pa::Error::JumbfNotFound) => return ("absent", CredentialEvidence::default()),
        Err(_) => return ("invalid", CredentialEvidence::default()),
    };
    if Instant::now() >= deadline {
        return ("invalid", CredentialEvidence::default());
    }
    let mut context =
        Context::new().with_progress_callback(move |_, _, _| Instant::now() < deadline);
    let settings = context.settings_mut();
    settings.verify.remote_manifest_fetch = false;
    settings.verify.ocsp_fetch = false;
    settings.core.allowed_network_hosts = Some(Vec::new());
    settings.core.decode_identity_assertions = false;
    settings.trust.anchors = None;

    // Use the SDK's private credential store to pin signer certificates.
    // A certificate in this bundle cannot confer trust on another signer.
    let mut has_trusted_signers = false;
    if let Some(path) = trusted_signers {
        let bundle = (|| -> std::io::Result<String> {
            let mut bundle = String::new();
            std::fs::File::open(path)?
                .take(MAX_SIGNER_BUNDLE_BYTES + 1)
                .read_to_string(&mut bundle)?;
            Ok(bundle)
        })();
        has_trusted_signers = bundle.is_ok_and(|bundle| {
            bundle.len() as u64 <= MAX_SIGNER_BUNDLE_BYTES
                && settings
                    .set_value(
                        "trust.anchors",
                        serde_json::json!([{
                            "trust_kind": "manifest",
                            "trust_anchors": "",
                            "allowed_list": bundle,
                        }]),
                    )
                    .is_ok()
        });
        if !has_trusted_signers {
            tracing::warn!(
                "Could not load C2PA signing certificates from the configured PEM bundle"
            );
        }
    }

    let reader = match Reader::from_context(context).with_manifest_data_and_stream(
        &embedded,
        format,
        Cursor::new(bytes),
    ) {
        Ok(reader) => reader,
        Err(_) => return ("invalid", CredentialEvidence::default()),
    };
    let Some(manifest) = reader.active_manifest() else {
        return ("invalid", CredentialEvidence::default());
    };
    let credentials = match reader.validation_state() {
        ValidationState::Invalid => "invalid",
        ValidationState::Trusted if has_trusted_signers => "validated",
        ValidationState::Trusted | ValidationState::Valid => "untrusted",
    };
    let signer = manifest
        .signature_info()
        .and_then(|info| info.common_name.clone().or_else(|| info.issuer.clone()));
    let claim_generator = manifest.claim_generator().map(str::to_owned).or_else(|| {
        // v2 manifests use the structured claim generator field.
        let generator = manifest.claim_generator_info.as_ref()?.first()?;
        Some(match &generator.version {
            Some(version) => format!("{}/{}", generator.name, version),
            None => generator.name.clone(),
        })
    });
    let mut ai_actions = Vec::new();
    for assertion in manifest.assertions() {
        if !matches!(assertion.label(), Actions::LABEL | Actions::LABEL_VERSIONED) {
            continue;
        }
        let Ok(actions) = assertion.to_assertion::<Actions>() else {
            continue;
        };
        let mut pending: Vec<_> = actions.actions().iter().rev().collect();
        while let Some(action) = pending.pop() {
            if let Some(related) = action.related() {
                pending.extend(related.iter().rev());
            }
            if let Some(
                source @ (DigitalSourceType::TrainedAlgorithmicMedia
                | DigitalSourceType::CompositeWithTrainedAlgorithmicMedia
                | DigitalSourceType::CompositeSynthetic
                | DigitalSourceType::TrainedAlgorithmicData),
            ) = action.source_type()
            {
                ai_actions.push(AiAction {
                    action: action.action().into(),
                    digital_source_type: source.to_string(),
                });
            }
        }
    }
    (
        credentials,
        CredentialEvidence {
            signer,
            claim_generator,
            ai_actions,
        },
    )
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
    let u16_at = |i: usize| {
        t.get(i..i + 2).map(|b| {
            if big {
                u16::from_be_bytes([b[0], b[1]])
            } else {
                u16::from_le_bytes([b[0], b[1]])
            }
        })
    };
    let u32_at = |i: usize| {
        t.get(i..i + 4).map(|b| {
            if big {
                u32::from_be_bytes([b[0], b[1], b[2], b[3]])
            } else {
                u32::from_le_bytes([b[0], b[1], b[2], b[3]])
            }
        })
    };
    let Some(ifd) = u32_at(4).map(|o| o as usize) else {
        return (false, false);
    };
    let Some(count) = u16_at(ifd) else {
        return (false, false);
    };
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
        "signer": ev.signer,
        "claim_generator": ev.claim_generator,
        "ai_actions": ev.ai_actions,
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
    let creds = match record["credentials"].as_str() {
        Some("present_unverified") => {
            " · had content credentials (not verified; removed when cleaned)"
        }
        Some("validated") => " · original content credentials validated",
        Some("untrusted") => " · original content credentials signed by an untrusted signer",
        Some("invalid") => " · original content credentials could not be validated",
        _ => "",
    };
    let private = if record["gps_removed"] == true {
        " · location data removed"
    } else {
        ""
    };
    format!("{made}{creds}{private}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use c2pa::assertions::{c2pa_action, Action};
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
        KeyUsagePurpose,
    };

    fn png(red: u8) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            4,
            image::Rgba([red, 2, 3, 255]),
        ))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
        out.into_inner()
    }

    fn signed_png(remote: bool) -> (Vec<u8>, String, String) {
        let mut ca_params = CertificateParams::default();
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "Fixture CA");
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let ca_key = KeyPair::generate().unwrap();
        let ca = ca_params.self_signed(&ca_key).unwrap();

        let mut signer_params = CertificateParams::default();
        signer_params
            .distinguished_name
            .push(DnType::CommonName, "Fixture Signer");
        signer_params
            .distinguished_name
            .push(DnType::OrganizationName, "Fixture Organization");
        signer_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        signer_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::Other(vec![
            1, 3, 6, 1, 5, 5, 7, 3, 36,
        ])];
        signer_params.use_authority_key_identifier_extension = true;
        let key = KeyPair::generate().unwrap();
        let certificate = signer_params.signed_by(&key, &ca, &ca_key).unwrap();
        let signer_pem = certificate.pem();
        let ca_pem = ca.pem();
        let chain = format!("{signer_pem}{ca_pem}");
        let signer = c2pa::create_signer::from_keys(
            chain.as_bytes(),
            key.serialize_pem().as_bytes(),
            c2pa::SigningAlg::Es256,
            None,
        )
        .unwrap();

        let mut builder = c2pa::Builder::from_context(Context::new());
        builder.set_claim_generator_info(c2pa::ClaimGeneratorInfo::new("Fixture Generator"));
        let actions = Actions::new().add_action(
            Action::new(c2pa_action::CREATED)
                .set_source_type(DigitalSourceType::TrainedAlgorithmicMedia),
        );
        builder.add_assertion(Actions::LABEL, &actions).unwrap();
        if remote {
            builder
                .set_remote_url("https://example.invalid/fixture.c2pa")
                .set_no_embed(true);
        }
        let mut dest = Cursor::new(Vec::new());
        builder
            .sign(&*signer, "image/png", &mut Cursor::new(png(1)), &mut dest)
            .unwrap();
        (dest.into_inner(), signer_pem, ca_pem)
    }

    fn idat(bytes: &[u8]) -> std::ops::Range<usize> {
        let mut offset = 8;
        loop {
            let size = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
            let end = offset + size + 12;
            if &bytes[offset + 4..offset + 8] == b"IDAT" {
                return offset..end;
            }
            offset = end;
        }
    }

    #[tokio::test]
    async fn plain_file_has_no_evidence_and_is_not_called_human() {
        let ev = inspect(&png(1), None).await;
        assert_eq!(ev.credentials, "absent");
        assert!(!ev.ai_marker && !ev.gps && !ev.device);
        assert_eq!(ev.format, "png");
        // No credential never means human-made: an upload stays unknown.
        let rec = record(&Source::upload(None), &ev);
        assert_eq!(
            label(Some("upload"), None, &rec),
            "Added by you: where it's from isn't recorded"
        );
        assert!(!is_ai(Some("upload"), None, &rec));
    }

    #[tokio::test]
    async fn unsigned_markers_and_legacy_labels_still_work() {
        let mut b = png(1);
        b.extend_from_slice(b"....jumb....c2pa....trainedAlgorithmicMedia");
        let ev = inspect(&b, None).await;
        assert_eq!(ev.credentials, "absent");
        assert!(ev.ai_marker);
        let mut rec = record(&Source::upload(None), &ev);
        rec["credentials"] = "present_unverified".into();
        assert!(is_ai(Some("upload"), None, &rec));
        assert!(label(Some("upload"), None, &rec).contains("not verified"));
    }

    #[tokio::test]
    async fn signature_and_image_binding_require_an_explicit_signer_pin() {
        let (mut bytes, signer_pem, ca_pem) = signed_png(false);
        assert_eq!(inspect(&bytes, None).await.credentials, "untrusted");

        let pin = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(pin.path(), "malformed bundle").unwrap();
        assert_eq!(
            inspect(&bytes, Some(pin.path())).await.credentials,
            "untrusted"
        );
        std::fs::write(pin.path(), ca_pem).unwrap();
        assert_eq!(
            inspect(&bytes, Some(pin.path())).await.credentials,
            "untrusted"
        );
        std::fs::write(pin.path(), signer_pem).unwrap();
        let ev = inspect(&bytes, Some(pin.path())).await;
        assert_eq!(ev.credentials, "validated");
        let rec = record(&Source::upload(None), &ev);
        assert_eq!(rec["signer"], "Fixture Signer");
        assert_eq!(rec["claim_generator"], "Fixture Generator");
        assert_eq!(rec["ai_actions"][0]["action"], "c2pa.created");
        assert!(rec["ai_actions"][0]["digital_source_type"]
            .as_str()
            .unwrap()
            .ends_with("/trainedAlgorithmicMedia"));
        assert!(is_ai(Some("upload"), None, &rec));
        assert!(label(Some("upload"), None, &rec).contains("validated"));

        // Replace the pixel data with a valid PNG image-data chunk.
        let different_pixels = png(200);
        bytes.splice(
            idat(&bytes),
            different_pixels[idat(&different_pixels)].iter().copied(),
        );
        assert!(crate::images::clean_image(&bytes).is_ok());
        assert_eq!(
            inspect(&bytes, Some(pin.path())).await.credentials,
            "invalid"
        );
        assert_eq!(inspect(&bytes, None).await.credentials, "invalid");
    }

    #[tokio::test]
    async fn a_remote_reference_has_no_embedded_credential() {
        let (bytes, signer_pem, _) = signed_png(true);
        let pin = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(pin.path(), signer_pem).unwrap();
        assert_eq!(
            inspect(&bytes, Some(pin.path())).await.credentials,
            "absent"
        );
    }

    #[test]
    fn expired_validation_deadline_fails_closed() {
        let (bytes, _, _) = signed_png(false);
        let (credentials, _) = verify_credentials(&bytes, "png", None, Instant::now());
        assert_eq!(credentials, "invalid");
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

    #[tokio::test]
    async fn generated_label_names_provider_and_model() {
        let rec = record(
            &Source::generated("OpenRouter", Some("google/gemini-3-image".into())),
            &inspect(&png(1), None).await,
        );
        assert_eq!(
            label(Some("generated"), None, &rec),
            "Made with AI (OpenRouter, google/gemini-3-image)"
        );
    }
}
