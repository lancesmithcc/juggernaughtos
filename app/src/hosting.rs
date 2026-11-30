//! Sending a published site where it lives: the owner's own server over SSH
//! (Juggernaught's key, or the owner's password via SSH_ASKPASS, never on a
//! command line), or a GitHub repository (the site is force-pushed to a deploy
//! branch with Juggernaught's key added there as a deploy key).
//!
//! Juggernaught makes one SSH key of its own (ed25519, private half sealed in the
//! database, never shown); the owner adds the public half to their server. Each
//! site that's hosted elsewhere names its server, SSH user, port and web folder.
//! The first connection pins the server's host key; after that a different key is
//! refused. Files go over as a tar stream into a temporary folder on the server and
//! are then copied into the web folder; nothing else in that folder is deleted.

use crate::site::SiteEnv;
use jugg_db::sqlx;
use std::path::{Path, PathBuf};
use std::process::Stdio;

const KEY_AAD: &[u8] = b"golive:ssh_key";
const TIMEOUT_SECS: u64 = 300;

/// Where a site lives and how to reach it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub hosting: String,
    pub server: String,
    pub user: String,
    pub port: u16,
    pub root: String,
    pub host_key: Option<String>,
    /// key | password
    pub auth: String,
    pub password: Option<String>,
    /// owner/name, and the branch the site is pushed to.
    pub repo: String,
    pub branch: String,
}

pub fn password_aad(site: &str) -> Vec<u8> {
    format!("sites:ssh_password:{site}").into_bytes()
}

/// `owner/name` on GitHub.
pub fn valid_repo(s: &str) -> bool {
    let mut parts = s.split('/');
    let ok = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.len() <= 100 && !p.starts_with(['.', '-']) && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// A plain branch name (no options, no ranges).
pub fn valid_branch(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && !s.starts_with(['-', '/', '.']) && !s.contains("..") && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// An IP address or hostname (no user, port or path).
pub fn valid_server(s: &str) -> bool {
    !s.is_empty() && s.len() <= 253 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
}

pub fn valid_user(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_') && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.'))
}

/// A web folder: absolute (`/var/www/site`) or in the SSH user's home
/// (`public_html`, `~/domains/example.com/public_html`). Plain characters only.
pub fn valid_root(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.starts_with('-')
        && !s.split('/').any(|p| p == "..")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.' | '~'))
        && s != "/"
        && s != "~"
}

/// The remote folder as the shell sees it: `~/x` becomes `"$HOME"/x`, everything
/// else is single-quoted (validated above, so no quotes inside).
fn shell_path(root: &str) -> String {
    match root.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/'{rest}'"),
        None => format!("'{root}'"),
    }
}

/// The remote command that unpacks a tar stream from stdin into `root`.
pub fn unpack_command(root: &str) -> String {
    let r = shell_path(root);
    format!("set -e; R={r}; T=\"$R/.juggernaught-upload\"; mkdir -p \"$R\"; rm -rf \"$T\"; mkdir -p \"$T\"; tar -x -C \"$T\"; cp -R \"$T\"/. \"$R\"/; rm -rf \"$T\"; echo juggernaught-ok")
}

/// Juggernaught's public SSH key, making the pair the first time.
pub async fn public_key(env: &SiteEnv) -> Result<String, String> {
    if let Some(p) = sqlx::query_scalar::<_, Option<String>>("SELECT ssh_public FROM golive WHERE id = 'golive'").fetch_optional(&env.pool).await.map_err(|e| e.to_string())?.flatten() {
        return Ok(p);
    }
    let dir = run_dir(env)?;
    let file = dir.join(format!("keygen-{}", jugg_core::new_id()));
    let out = tokio::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "juggernaught", "-f"])
        .arg(&file)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("couldn't make an SSH key (is OpenSSH installed?): {e}"))?;
    if !out.status.success() {
        return Err("couldn't make an SSH key".into());
    }
    let private = std::fs::read(&file).map_err(|e| e.to_string())?;
    let public = std::fs::read_to_string(file.with_extension("pub")).map_err(|e| e.to_string())?.trim().to_string();
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_file(file.with_extension("pub"));
    let enc = jugg_crypto::seal(&env.ring, &private, KEY_AAD).map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO golive (id, updated_at) VALUES ('golive', ?) ON CONFLICT(id) DO NOTHING").bind(jugg_core::now_unix()).execute(&env.pool).await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE golive SET ssh_key_enc = ?, ssh_public = ? WHERE id = 'golive'").bind(enc).bind(&public).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.ssh_key_made", &serde_json::json!({})).await;
    Ok(public)
}

fn run_dir(env: &SiteEnv) -> Result<PathBuf, String> {
    let d = env.cfg.data_dir.join("run").join("ssh");
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    Ok(d)
}

/// A private file that's removed when dropped.
struct TempFile(PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(|e| e.to_string())?;
        f.write_all(bytes).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

type TargetRow = (Option<String>, Option<String>, Option<String>, Option<i64>, Option<String>, Option<String>, Option<String>, Option<Vec<u8>>, Option<String>, Option<String>);

pub async fn target(env: &SiteEnv, site: &str) -> Option<Target> {
    let row: TargetRow = sqlx::query_as("SELECT hosting, server, ssh_user, ssh_port, web_root, host_key, ssh_auth, ssh_password_enc, git_repo, git_branch FROM sites WHERE id = ?")
        .bind(site)
        .fetch_optional(&env.pool)
        .await
        .ok()
        .flatten()?;
    let (hosting, server, user, port, root, host_key, auth, password, repo, branch) = row;
    let password = password.and_then(|enc| jugg_crypto::open(&env.ring, &enc, &password_aad(site)).ok()).and_then(|p| String::from_utf8(p).ok());
    Some(Target {
        hosting: match hosting.as_deref() {
            Some("vps" | "other") => "ssh".into(),
            other => other.unwrap_or_default().to_string(),
        },
        server: server.unwrap_or_default(),
        user: user.unwrap_or_default(),
        port: port.and_then(|p| u16::try_from(p).ok()).unwrap_or(22),
        root: root.unwrap_or_default(),
        host_key,
        auth: auth.unwrap_or_else(|| "key".into()),
        password,
        repo: repo.unwrap_or_default(),
        branch: branch.unwrap_or_else(|| "gh-pages".into()),
    })
}

impl Target {
    /// Sent to the owner's server over SSH, with everything needed to do it.
    pub fn remote(&self) -> bool {
        self.hosting == "ssh" && valid_server(&self.server) && valid_user(&self.user) && valid_root(&self.root) && (self.auth != "password" || self.password.is_some())
    }

    /// Pushed to a GitHub repository.
    pub fn github(&self) -> bool {
        self.hosting == "github" && valid_repo(&self.repo) && valid_branch(&self.branch)
    }
}

/// Juggernaught's private key in a 0600 file (removed when dropped).
async fn key_file(env: &SiteEnv, dir: &Path, n: &str) -> Result<TempFile, String> {
    let enc: Option<Vec<u8>> = sqlx::query_scalar("SELECT ssh_key_enc FROM golive WHERE id = 'golive'").fetch_optional(&env.pool).await.map_err(|e| e.to_string())?.flatten();
    let key = jugg_crypto::open(&env.ring, &enc.ok_or("Juggernaught's SSH key hasn't been made yet; open Go live first.")?, KEY_AAD).map_err(|_| "couldn't open the SSH key".to_string())?;
    let f = TempFile(dir.join(format!("id-{n}")));
    write_private(&f.0, &key)?;
    Ok(f)
}

/// Run `command` on the site's server (stdin from `input`, if any). Pins the host
/// key on first use. Returns stdout.
async fn ssh(env: &SiteEnv, site: &str, t: &Target, command: &str, input: Option<&Path>) -> Result<String, String> {
    let dir = run_dir(env)?;
    let n = jugg_core::new_id();
    let known = TempFile(dir.join(format!("known-{n}")));
    let pinned = t.host_key.clone().filter(|k| !k.trim().is_empty());
    write_private(&known.0, pinned.as_deref().unwrap_or("").as_bytes())?;
    let mut cmd = tokio::process::Command::new("ssh");
    // Kept alive until ssh is done: the key, or the password and the helper that reads it.
    let mut _secrets: Vec<TempFile> = Vec::new();
    if t.auth == "password" {
        let pw = t.password.as_deref().ok_or("No password is saved for this server.")?;
        let pw_file = TempFile(dir.join(format!("pw-{n}")));
        write_private(&pw_file.0, pw.as_bytes())?;
        let helper = TempFile(dir.join(format!("askpass-{n}")));
        write_private(&helper.0, format!("#!/bin/sh\nexec cat '{}'\n", pw_file.0.display()).as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&helper.0, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        }
        cmd.env("SSH_ASKPASS", &helper.0).env("SSH_ASKPASS_REQUIRE", "force").env("DISPLAY", ":0");
        cmd.args(["-o", "BatchMode=no", "-o", "PubkeyAuthentication=no", "-o", "PreferredAuthentications=password,keyboard-interactive", "-o", "NumberOfPasswordPrompts=1"]);
        _secrets.push(pw_file);
        _secrets.push(helper);
    } else {
        let key = key_file(env, &dir, &n).await?;
        cmd.arg("-i").arg(&key.0).args(["-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes"]);
        _secrets.push(key);
    }
    cmd.args(["-p", &t.port.to_string(), "-o", "ConnectTimeout=15", "-o", "LogLevel=ERROR"])
        .arg("-o").arg(format!("UserKnownHostsFile={}", known.0.display()))
        .arg("-o").arg(if pinned.is_some() { "StrictHostKeyChecking=yes" } else { "StrictHostKeyChecking=accept-new" })
        .arg(format!("{}@{}", t.user, t.server))
        .arg(command)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = match input {
        Some(dir_to_send) => {
            let mut tar = tokio::process::Command::new("tar")
                .arg("-C").arg(dir_to_send)
                .args(["-cf", "-", "."])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| format!("couldn't pack the site: {e}"))?;
            let out: Stdio = tar.stdout.take().ok_or("couldn't pack the site")?.try_into().map_err(|_| "couldn't pack the site".to_string())?;
            cmd.stdin(out);
            let child = cmd.spawn().map_err(|e| format!("couldn't start ssh: {e}"))?;
            let r = tokio::time::timeout(std::time::Duration::from_secs(TIMEOUT_SECS), child.wait_with_output()).await;
            let _ = tar.wait().await;
            r
        }
        None => {
            cmd.stdin(Stdio::null());
            let child = cmd.spawn().map_err(|e| format!("couldn't start ssh: {e}"))?;
            tokio::time::timeout(std::time::Duration::from_secs(60), child.wait_with_output()).await
        }
    };
    let out = output.map_err(|_| "the server took too long".to_string())?.map_err(|e| e.to_string())?;
    // First contact: keep the key the server showed, so a different one later is refused.
    if pinned.is_none() {
        if let Ok(k) = std::fs::read_to_string(&known.0) {
            if !k.trim().is_empty() {
                let _ = sqlx::query("UPDATE sites SET host_key = ? WHERE id = ?").bind(k.trim()).bind(site).execute(&env.pool).await;
            }
        }
    }
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() {
        return Err(explain(&stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// SSH errors in plain words.
pub fn explain(stderr: &str) -> String {
    let e = stderr.to_ascii_lowercase();
    if e.contains("host key verification failed") || e.contains("remote host identification has changed") {
        "the server's identity changed since the first connection. If you rebuilt the server, press Forget server key on Go live; otherwise don't continue".into()
    } else if e.contains("permission denied") && e.contains("password") {
        "the server refused the password (check the user and password)".into()
    } else if e.contains("permission denied") {
        "the server refused the key. Add Juggernaught's public key (shown on Go live) to ~/.ssh/authorized_keys for that user".into()
    } else if e.contains("could not resolve") || e.contains("name or service not known") {
        "that server address can't be found".into()
    } else if e.contains("connection refused") {
        "the server refused the connection (is SSH on that port?)".into()
    } else if e.contains("timed out") || e.contains("no route") {
        "couldn't reach the server (check the address and that port is open)".into()
    } else {
        let line = stderr.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("the server said no");
        line.chars().take(200).collect()
    }
}

/// Check the server: can we log in, and can we write to the web folder?
pub async fn test(env: &SiteEnv, site: &str) -> Result<String, String> {
    let t = target(env, site).await.ok_or("no such site")?;
    if t.hosting == "github" {
        if !t.github() {
            return Err("Fill in the repository (owner/name) and branch first.".into());
        }
        git(env, &t, &["ls-remote", "--heads", &repo_url(&t.repo)], None).await?;
        return Ok(format!("Connected to github.com/{}. Publishing pushes the site to the {} branch (replacing what's there).", t.repo, t.branch));
    }
    if !t.remote() {
        return Err("Fill in the server, SSH user and web folder first.".into());
    }
    let r = shell_path(&t.root);
    let out = ssh(env, site, &t, &format!("mkdir -p {r} && test -w {r} && echo juggernaught-ok"), None).await?;
    if out.contains("juggernaught-ok") {
        Ok(format!("Connected to {} as {} and the web folder {} is writable.", t.server, t.user, t.root))
    } else {
        Err("Logged in, but couldn't write to the web folder.".into())
    }
}

/// After a publish: send the release folder to the site's server. `None` when the
/// site is served from this box.
pub async fn upload(env: &SiteEnv, site: &str, dir: &Path) -> Option<Result<String, String>> {
    let t = target(env, site).await?;
    let r = match t.hosting.as_str() {
        "github" if t.github() => push(env, &t, dir).await,
        "github" => Err("the repository isn't filled in yet (Go live)".into()),
        "ssh" if t.remote() => ssh(env, site, &t, &unpack_command(&t.root), Some(dir)).await.and_then(|out| {
            if out.contains("juggernaught-ok") { Ok(format!("{}:{}", t.server, t.root)) } else { Err("the server didn't confirm the files arrived".into()) }
        }),
        "ssh" => Err("the server details aren't filled in yet (Go live)".into()),
        _ => return None,
    };
    let _ = sqlx::query("UPDATE sites SET last_deploy_at = CASE WHEN ? THEN ? ELSE last_deploy_at END, last_deploy_error = ? WHERE id = ?")
        .bind(r.is_ok())
        .bind(jugg_core::now_unix())
        .bind(r.as_ref().err())
        .bind(site)
        .execute(&env.pool)
        .await;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "site.sent_to_server", &serde_json::json!({ "site": site, "server": t.server, "ok": r.is_ok() })).await;
    Some(r)
}

fn repo_url(repo: &str) -> String {
    format!("git@github.com:{repo}.git")
}

/// Run git with Juggernaught's key (and a throwaway known_hosts), in `cwd`.
async fn git(env: &SiteEnv, _t: &Target, args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
    let dir = run_dir(env)?;
    let n = jugg_core::new_id();
    let key = key_file(env, &dir, &n).await?;
    let known = TempFile(dir.join(format!("known-{n}")));
    write_private(&known.0, b"")?;
    let ssh = format!(
        "ssh -i '{}' -o IdentitiesOnly=yes -o BatchMode=yes -o UserKnownHostsFile='{}' -o StrictHostKeyChecking=accept-new -o ConnectTimeout=15 -o LogLevel=ERROR",
        key.0.display(),
        known.0.display()
    );
    let mut cmd = tokio::process::Command::new("git");
    cmd.args(args)
        .env("GIT_SSH_COMMAND", ssh)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(c) = cwd {
        cmd.current_dir(c);
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(TIMEOUT_SECS), cmd.output()).await.map_err(|_| "GitHub took too long".to_string())?.map_err(|e| format!("couldn't run git: {e}"))?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
        return Err(if e.contains("permission denied") || e.contains("could not read from remote") {
            "GitHub refused Juggernaught's key. Add the public key (shown on Go live) to the repository as a deploy key with write access".into()
        } else if e.contains("repository not found") {
            "that repository wasn't found (check owner/name, and that the deploy key is on it)".into()
        } else {
            String::from_utf8_lossy(&out.stderr).lines().find(|l| !l.trim().is_empty()).unwrap_or("git failed").chars().take(200).collect()
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Push the release folder to the repository's deploy branch (replacing what's there).
async fn push(env: &SiteEnv, t: &Target, dir: &Path) -> Result<String, String> {
    let work = run_dir(env)?.join(format!("git-{}", jugg_core::new_id()));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let _cleanup = TempDir(work.clone());
    let git_dir = format!("--git-dir={}", work.join("repo").display());
    let tree = format!("--work-tree={}", dir.display());
    git(env, t, &["init", "-q", "--bare", &work.join("repo").to_string_lossy()], None).await?;
    git(env, t, &[&git_dir, &tree, "add", "-A"], Some(dir)).await?;
    git(env, t, &[&git_dir, &tree, "-c", "user.name=Juggernaught", "-c", "user.email=publish@juggernaught.invalid", "commit", "-q", "-m", "Publish from Juggernaught"], Some(dir)).await?;
    git(env, t, &[&git_dir, "push", "-q", "-f", &repo_url(&t.repo), &format!("HEAD:refs/heads/{}", t.branch)], Some(dir)).await?;
    Ok(format!("github.com/{} ({})", t.repo, t.branch))
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_server_details_pass() {
        assert!(valid_server("203.0.113.7") && valid_server("vps.example.com") && valid_server("2001:db8::1"));
        for bad in ["", "-oProxyCommand=x", "a b", "host;rm", "user@host"] {
            assert!(!valid_server(bad), "{bad}");
        }
        assert!(valid_user("deploy") && valid_user("www-data") && !valid_user("Root;") && !valid_user("-x"));
        assert!(valid_root("/var/www/site") && valid_root("public_html") && valid_root("~/domains/example.com/public_html"));
        for bad in ["", "/", "~", "../etc", "/var/www/../../etc", "a'b", "a b", "-rf", "$(id)"] {
            assert!(!valid_root(bad), "{bad}");
        }
    }

    #[test]
    fn unpack_quotes_the_folder() {
        let c = unpack_command("/var/www/site");
        assert!(c.starts_with("set -e; R='/var/www/site';") && c.ends_with("echo juggernaught-ok"));
        assert!(unpack_command("~/public_html").contains("R=\"$HOME\"/'public_html'"));
    }

    #[test]
    fn repos_and_branches_are_plain() {
        assert!(valid_repo("lance/dilly-site") && valid_repo("Org_1/site.github.io"));
        for bad in ["", "lance", "a/b/c", "-x/y", "a/.git", "a b/c", "a/b;rm"] {
            assert!(!valid_repo(bad), "{bad}");
        }
        assert!(valid_branch("gh-pages") && valid_branch("deploy/site"));
        for bad in ["", "-f", "a..b", "/x", "a b", "x;y"] {
            assert!(!valid_branch(bad), "{bad}");
        }
    }

    #[test]
    fn ssh_errors_in_plain_words() {
        assert!(explain("user@1.2.3.4: Permission denied (publickey).").contains("authorized_keys"));
        assert!(explain("Host key verification failed.").contains("identity changed"));
        assert!(explain("ssh: Could not resolve hostname nope: nodename nor servname").contains("can't be found"));
    }
}
