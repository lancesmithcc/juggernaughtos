//! The release path end to end: keygen → signed manifest → the installer's verifier
//! accepts the real archive and refuses tampered bytes, a bad signature, another
//! key, a wrong version and an unknown artifact.

use std::process::Command;

fn bin(name: &str) -> Command {
    Command::new(env!("CARGO_BIN_EXE_jugg-release").replace("jugg-release", name))
}

#[test]
fn signed_release_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let p = |f: &str| d.path().join(f).to_string_lossy().to_string();
    let archive = p("juggernaught-linux-x86_64.tar.gz");
    std::fs::write(&archive, b"pretend tarball bytes").unwrap();

    assert!(bin("jugg-release").args(["keygen", &p("release.key"), &p("release.pub")]).status().unwrap().success());
    assert!(!bin("jugg-release").args(["keygen", &p("release.key"), &p("other.pub")]).status().unwrap().success(), "never overwrites a key");
    assert!(bin("jugg-release").args(["manifest", &p("release.key"), &p("out"), "v1.2.3", "https://example.invalid/r", &archive]).status().unwrap().success());

    let verify = |public: &str, archive: &str, version: &str| {
        bin("jugg-release-verify").args([public, &p("out/manifest.json"), &p("out/manifest.sig"), archive, "juggernaught-linux-x86_64", version]).output().unwrap()
    };
    let ok = verify(&p("release.pub"), &archive, "latest");
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
    assert_eq!(String::from_utf8_lossy(&ok.stdout).trim(), "v1.2.3");
    assert!(verify(&p("release.pub"), &archive, "v1.2.3").status.success());
    assert!(!verify(&p("release.pub"), &archive, "v9.9.9").status.success(), "wrong version");

    let tampered = p("tampered.tar.gz");
    std::fs::write(&tampered, b"pretend tarball bytez").unwrap();
    assert!(!verify(&p("release.pub"), &tampered, "latest").status.success(), "tampered archive");

    // Another key can't vouch for it.
    let other = tempfile::tempdir().unwrap();
    let op = |f: &str| other.path().join(f).to_string_lossy().to_string();
    assert!(bin("jugg-release").args(["keygen", &op("k"), &op("k.pub")]).status().unwrap().success());
    assert!(!verify(&op("k.pub"), &archive, "latest").status.success(), "untrusted key");

    // A manifest changed after signing is refused.
    let m = std::fs::read_to_string(p("out/manifest.json")).unwrap().replace("v1.2.3", "v1.2.4");
    std::fs::write(p("out/manifest.json"), m).unwrap();
    assert!(!verify(&p("release.pub"), &archive, "latest").status.success(), "edited manifest");

    // Unknown artifact name.
    let out = bin("jugg-release-verify").args([&p("release.pub"), &p("out/manifest.json"), &p("out/manifest.sig"), &archive, "something-else", "latest"]).output().unwrap();
    assert!(!out.status.success());
}
