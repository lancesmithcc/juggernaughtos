#![cfg(all(feature = "ssr", unix))]

use jugg_db::sqlx;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn command(config: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_juggernaught"));
    cmd.arg("--config").arg(config).arg("backup").args(args);
    cmd
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn config(root: &Path, offsite: bool) -> PathBuf {
    fs::create_dir_all(root).unwrap();
    let path = root.join("juggernaught.toml");
    let remote = if offsite {
        "rclone_remote = \"test:backups\""
    } else {
        ""
    };
    fs::write(
        &path,
        format!(
            "dev = true\ndata_dir = {:?}\nkeys_dir = {:?}\ntools_dir = {:?}\nlisten_http = \"127.0.0.1:3700\"\nsteward_socket = {:?}\n[backup]\ndir = {:?}\nkeep = 1\nrecovery_public_key = {:?}\n{remote}\n",
            root.join("data"),
            root.join("keys"),
            root.join("tools"),
            root.join("steward.sock"),
            root.join("bundles"),
            root.join("keys/recovery.pub.json"),
        ),
    )
    .unwrap();
    path
}

fn status(config: &Path) -> Value {
    let output = command(config, &["status"]).output().unwrap();
    assert_success(&output);
    serde_json::from_slice(&output.stdout).unwrap()
}

fn bundles(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "jbk"))
        .collect()
}

#[tokio::test]
async fn offsite_retention_and_clean_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let source_cfg = config(&source, true);
    assert_eq!(status(&source_cfg)["offsite"], "never attempted");
    assert!(!source.join("data").exists());
    assert!(!source.join("keys").exists());

    let offline = temp.path().join("offline.json");
    let output = command(&source_cfg, &["init-recovery", "--out"])
        .arg(&offline)
        .output()
        .unwrap();
    assert_success(&output);
    let source_db = source.join("data/juggernaught.db");
    let pool = jugg_db::connect(&source_db).await.unwrap();
    let ring = jugg_crypto::Keyring::load_or_create(source.join("keys")).unwrap();
    let email = b"owner@example.test";
    let aad = b"users:email:owner";
    let encrypted = jugg_crypto::seal(&ring, email, aad).unwrap();
    sqlx::query("INSERT INTO users (id, email_enc, email_bidx, role, created_at) VALUES ('owner', ?, 'test', 'owner', 0)")
        .bind(encrypted)
        .execute(&pool)
        .await
        .unwrap();
    let assets = source.join("data/assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("logo.txt"), b"fixture asset").unwrap();
    for (site, relative_dir) in [("main", "site"), ("shop", "sites/shop")] {
        let dir = source.join("data").join(relative_dir);
        let release = format!("{site}-release");
        let target = Path::new("releases").join(&release);
        fs::create_dir_all(dir.join(&target)).unwrap();
        fs::write(dir.join(&target).join("index.html"), site).unwrap();
        symlink(&target, dir.join("current")).unwrap();
        sqlx::query("INSERT INTO site_deploys (id, status, report_json, content_sha256, created_at, site_id) VALUES (?, 'live', '{}', 'test', 0, ?)")
            .bind(&release)
            .bind(site)
            .execute(&pool)
            .await
            .unwrap();
    }
    pool.close().await;
    drop(ring);

    let local = source.join("bundles");
    fs::create_dir_all(&local).unwrap();
    let old = local.join("juggernaught-1000000000-old.jbk");
    fs::write(&old, b"existing local bundle").unwrap();
    let remote = temp.path().join("remote");
    fs::create_dir(&remote).unwrap();
    let bin = temp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let rclone = bin.join("rclone");
    fs::write(
        &rclone,
        "#!/bin/sh\n[ \"$1\" = copy ] && [ \"$2\" = --immutable ] && [ \"$3\" = -- ] && [ \"$5\" = test:backups ] || exit 8\n[ -f \"$BACKUP_TEST_OLD\" ] || exit 9\n[ \"$BACKUP_TEST_FAIL\" = yes ] && exit 17\n/bin/cp \"$4\" \"$BACKUP_TEST_REMOTE/\"\n",
    )
    .unwrap();
    fs::set_permissions(&rclone, fs::Permissions::from_mode(0o700)).unwrap();
    let create = |fail| {
        command(&source_cfg, &["create"])
            .env("PATH", &bin)
            .env("BACKUP_TEST_OLD", &old)
            .env("BACKUP_TEST_REMOTE", &remote)
            .env("BACKUP_TEST_FAIL", fail)
            .output()
            .unwrap()
    };
    let failure = create("yes");
    assert_eq!(failure.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failure.stderr).contains("exit status: 17"));
    assert_eq!(bundles(&local).len(), 2);
    assert!(old.exists());
    assert!(bundles(&remote).is_empty());
    let failed = status(&source_cfg);
    assert_eq!(failed["offsite"], "failed");
    let attempt = &failed["last_attempt"];
    assert_eq!(attempt["ok"], false);
    assert!(attempt["error"]
        .as_str()
        .unwrap()
        .contains("exit status: 17"));
    assert!(attempt["attempted_at"].as_i64().unwrap() > 0);
    assert!(attempt["bundle_age_secs"].as_i64().unwrap() >= 0);

    let success = create("no");
    assert_success(&success);
    let copied = bundles(&remote).pop().unwrap();
    let retained = bundles(&local);
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].file_name(), copied.file_name());
    assert!(!old.exists());
    let succeeded = status(&source_cfg);
    assert_eq!(succeeded["offsite"], "ok");
    assert_eq!(succeeded["last_attempt"]["ok"], true);
    assert!(succeeded["last_attempt"]["error"].is_null());
    assert!(succeeded["current_bundle_age_secs"].as_i64().unwrap() >= 0);
    let pool = jugg_backup::open_read_only_db(&source_db).await.unwrap();
    let outcomes: Vec<bool> =
        sqlx::query_scalar("SELECT ok FROM backup_offsite_attempts ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(outcomes, [false, true]);
    pool.close().await;

    let restored = temp.path().join("restored");
    let restored_cfg = config(&restored, false);
    let restore = command(&restored_cfg, &["restore"])
        .arg(&copied)
        .arg("--recovery-key")
        .arg(&offline)
        .output()
        .unwrap();
    assert_success(&restore);
    let pool = jugg_db::connect(&restored.join("data/juggernaught.db"))
        .await
        .unwrap();
    let encrypted: Vec<u8> = sqlx::query_scalar("SELECT email_enc FROM users WHERE id = 'owner'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let restored_ring = jugg_crypto::Keyring::load_or_create(restored.join("keys")).unwrap();
    assert_eq!(
        jugg_crypto::open(&restored_ring, &encrypted, aad).unwrap(),
        email
    );
    assert_eq!(
        fs::read(restored.join("data/assets/logo.txt")).unwrap(),
        b"fixture asset"
    );
    assert_eq!(
        fs::read(restored.join("data/site/current/index.html")).unwrap(),
        b"main"
    );
    assert_eq!(
        fs::read(restored.join("data/sites/shop/current/index.html")).unwrap(),
        b"shop"
    );
    assert_eq!(status(&restored_cfg)["offsite"], "not configured");
}
