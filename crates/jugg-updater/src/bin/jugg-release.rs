//! Release signing, for whoever cuts a release (the key stays off servers and CI
//! runners that build untrusted code):
//!
//! * `jugg-release keygen <release.key> <release.pub>`: a new ML-DSA-65 key
//!   (PKCS#8, mode 0600) and its public half (base64, pinned into `install.sh`).
//! * `jugg-release manifest <release.key> <out-dir> <version> <url-base> <archive>...`:
//!   a stable-channel `manifest.json` naming each archive (name from the file
//!   name without `.tar.gz`), its size and SHA-256, valid for a year, and
//!   `manifest.sig` beside it.

use base64::Engine;
use std::path::Path;

fn main() {
    if let Err(e) = run() {
        eprintln!("jugg-release: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keygen") if args.len() == 3 => {
            let (key, public) = (Path::new(&args[1]), Path::new(&args[2]));
            if key.exists() {
                return Err(format!("{} already exists; never overwrite a release key", key.display()));
            }
            let s = jugg_crypto::Signer::load_or_create(key).map_err(|e| e.to_string())?;
            std::fs::write(public, format!("{}\n", base64::engine::general_purpose::STANDARD.encode(s.public_key()))).map_err(|e| e.to_string())?;
            println!("wrote {} (keep it offline) and {}", key.display(), public.display());
            Ok(())
        }
        Some("manifest") if args.len() >= 6 => {
            let key = Path::new(&args[1]);
            if !key.exists() {
                return Err(format!("{} not found", key.display()));
            }
            let s = jugg_crypto::Signer::load_or_create(key).map_err(|e| e.to_string())?;
            let (out, version, base) = (Path::new(&args[2]), &args[3], args[4].trim_end_matches('/'));
            let mut components = Vec::new();
            for a in &args[5..] {
                let p = Path::new(a);
                let bytes = std::fs::read(p).map_err(|e| format!("{a}: {e}"))?;
                let file = p.file_name().and_then(|n| n.to_str()).ok_or("bad archive name")?;
                let name = file.strip_suffix(".tar.gz").unwrap_or(file).to_string();
                components.push(jugg_updater::Component {
                    name,
                    version: version.clone(),
                    url: format!("{base}/{file}"),
                    sha256: jugg_crypto::sha256_hex(&bytes),
                    size: bytes.len() as u64,
                    upstream_commit: None,
                    security: false,
                });
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            let m = jugg_updater::Manifest { channel: "stable".into(), issued_at: now, expires_at: now + 365 * 86_400, components };
            let json = serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
            std::fs::write(out.join("manifest.json"), &json).map_err(|e| e.to_string())?;
            std::fs::write(out.join("manifest.sig"), s.sign(&json).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            println!("wrote {0}/manifest.json and {0}/manifest.sig", out.display());
            Ok(())
        }
        _ => Err("usage: jugg-release keygen <release.key> <release.pub> | jugg-release manifest <release.key> <out-dir> <version> <url-base> <archive>...".into()),
    }
}
