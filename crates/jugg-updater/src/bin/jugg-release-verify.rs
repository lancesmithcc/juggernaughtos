//! The installer's release check (pinned by SHA-256 inside a signed `install.sh`):
//!
//! `jugg-release-verify <release.pub> <manifest.json> <manifest.sig> <archive> <name> <version|latest>`
//!
//! Verifies the ML-DSA-65 manifest signature with the pinned public key, the
//! manifest's expiry, that it names exactly one `<name>` artifact (of the
//! requested version), and the archive's size and SHA-256. Prints the signed
//! version and exits 0, or prints why and exits 1. Nothing is installed here.

use base64::Engine;

fn main() {
    match run() {
        Ok(version) => println!("{version}"),
        Err(e) => {
            eprintln!("release rejected: {e}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [public, manifest, sig, archive, name, version] = args.as_slice() else {
        return Err("usage: jugg-release-verify <release.pub> <manifest.json> <manifest.sig> <archive> <name> <version|latest>".into());
    };
    let read = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    let key = base64::engine::general_purpose::STANDARD.decode(String::from_utf8_lossy(&read(public)?).trim()).map_err(|_| "the public key isn't base64".to_string())?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let m = jugg_updater::verify_manifest(&read(manifest)?, &read(sig)?, &[key], now).map_err(|e| e.to_string())?;
    let c = jugg_updater::release_component(&m, name, version).map_err(|e| e.to_string())?;
    jugg_updater::verify_artifact(c, &read(archive)?).map_err(|e| e.to_string())?;
    Ok(c.version.clone())
}
