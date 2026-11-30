//! Go live: where each website is sent when it's published.
//!
//! Sites are built and previewed here; going live only needs a place to send them:
//! - `ssh`: the owner's own server or host, logged into with Juggernaught's key or
//!   the owner's SSH password (sealed, never shown again, never in chat);
//! - `github`: a repository the site is pushed to (GitHub Pages, Netlify, Vercel,
//!   Cloudflare Pages and the like deploy from there).
//!
//! The owner names the platform and can leave setup notes; the agent reads both so
//! what it builds works where the site actually lives. Domains and DNS stay with
//! whoever hosts the site.

use crate::api::{GoLiveView, HostingInput};
use crate::site::SiteEnv;
use jugg_db::sqlx;
use serde_json::{json, Value};

/// Longest setup notes kept for a site.
pub const MAX_NOTES: usize = 4000;

// ------------------------------------------------------------------ sites

/// The site ids, oldest first, with name and hostname.
pub async fn sites(env: &SiteEnv) -> Vec<(String, String, Option<String>)> {
    sqlx::query_as("SELECT id, name, host FROM sites ORDER BY created_at, id").fetch_all(&env.pool).await.unwrap_or_default()
}

fn site_id(name: &str) -> String {
    let mut s = String::new();
    for c in name.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(30).collect();
    if s.is_empty() || s == crate::site::MAIN { "site".into() } else { s }
}

/// Add a website (its own pages and where it's sent). Returns its id.
pub async fn create_site(env: &SiteEnv, name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() {
        return Err("Give the site a name, like Shop or Events.".into());
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM sites").fetch_one(&env.pool).await.map_err(|e| e.to_string())?;
    if count >= 20 {
        return Err("That's twenty sites; remove one before adding another.".into());
    }
    let base = site_id(&name);
    let mut id = base.clone();
    let mut n = 2;
    while sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sites WHERE id = ?").bind(&id).fetch_one(&env.pool).await.map_err(|e| e.to_string())? > 0 {
        id = format!("{base}-{n}");
        n += 1;
    }
    let now = jugg_core::now_unix();
    sqlx::query("INSERT INTO sites (id, name, created_at, updated_at) VALUES (?,?,?,?)").bind(&id).bind(&name).bind(now).bind(now).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "site.created", &json!({ "site": id, "name": name })).await;
    Ok(id)
}

// ------------------------------------------------------------------ where it's sent

fn one_line(s: &str, max: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Clean setup notes: keeps line breaks, drops other control characters.
pub fn clean_notes(s: &str) -> String {
    s.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(MAX_NOTES).collect()
}

/// Check the form. Returns the cleaned values.
pub fn validate(h: &HostingInput) -> Result<HostingInput, String> {
    use crate::hosting::{valid_branch, valid_repo, valid_root, valid_server, valid_user};
    let mut out = HostingInput {
        hosting: h.hosting.trim().to_string(),
        platform: one_line(&h.platform, 60),
        server: h.server.trim().to_string(),
        ssh_user: h.ssh_user.trim().to_string(),
        ssh_port: Some(h.ssh_port.unwrap_or(22)),
        web_root: h.web_root.trim().to_string(),
        ssh_auth: if h.ssh_auth == "password" { "password".into() } else { "key".into() },
        password: h.password.clone().filter(|p| !p.is_empty()),
        git_repo: h.git_repo.trim().trim_start_matches("https://github.com/").trim_end_matches(".git").trim_end_matches('/').to_string(),
        git_branch: h.git_branch.trim().to_string(),
        notes: clean_notes(&h.notes),
    };
    match out.hosting.as_str() {
        "" => {}
        "ssh" => {
            if !out.server.is_empty() && !valid_server(&out.server) {
                return Err("The server should be an IP address (like 203.0.113.7) or a hostname, nothing else.".into());
            }
            if !out.ssh_user.is_empty() && !valid_user(&out.ssh_user) {
                return Err("The SSH user should be a plain login name, like deploy or ubuntu.".into());
            }
            if !out.web_root.is_empty() && !valid_root(&out.web_root) {
                return Err("The web folder should be a path like /var/www/site or public_html (letters, numbers, / . _ - ~).".into());
            }
            if out.ssh_port == Some(0) {
                return Err("The SSH port is usually 22.".into());
            }
            if out.password.as_ref().is_some_and(|p| p.len() > 200 || p.contains('\n')) {
                return Err("That password is too long or has a line break.".into());
            }
        }
        "github" => {
            if out.git_branch.is_empty() {
                out.git_branch = "gh-pages".into();
            }
            if !out.git_repo.is_empty() && !valid_repo(&out.git_repo) {
                return Err("The repository should look like owner/name (for example yourname/your-site).".into());
            }
            if !valid_branch(&out.git_branch) {
                return Err("The branch should be a plain name like gh-pages or main.".into());
            }
        }
        _ => return Err("Choose a server over SSH or a GitHub repository.".into()),
    }
    Ok(out)
}

/// Save where a site is sent. A password is only replaced when a new one is typed.
pub async fn set_hosting(env: &SiteEnv, site: &str, h: &HostingInput) -> Result<GoLiveView, String> {
    let h = validate(h)?;
    let old: Option<Option<String>> = sqlx::query_scalar("SELECT server FROM sites WHERE id = ?").bind(site).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    let Some(old_server) = old else { return Err("no such site".into()) };
    // A different server forgets the pinned key of the old one.
    let forget_key = old_server.as_deref() != Some(h.server.as_str());
    let some = |s: &str| Some(s.to_string()).filter(|s| !s.is_empty());
    let password = match (&h.password, h.ssh_auth.as_str()) {
        (Some(p), "password") => Some(jugg_crypto::seal(&env.ring, p.as_bytes(), &crate::hosting::password_aad(site)).map_err(|e| e.to_string())?),
        _ => None,
    };
    let clear_password = h.ssh_auth != "password" || h.hosting != "ssh";
    sqlx::query(
        "UPDATE sites SET hosting = ?, platform = ?, server = ?, ssh_user = ?, ssh_port = ?, web_root = ?, ssh_auth = ?, \
         ssh_password_enc = CASE WHEN ? THEN NULL WHEN ? IS NOT NULL THEN ? ELSE ssh_password_enc END, \
         git_repo = ?, git_branch = ?, deploy_notes = ?, host_key = CASE WHEN ? THEN NULL ELSE host_key END, updated_at = ? WHERE id = ?",
    )
    .bind(some(&h.hosting))
    .bind(some(&h.platform))
    .bind(some(&h.server))
    .bind(some(&h.ssh_user))
    .bind(i64::from(h.ssh_port.unwrap_or(22)))
    .bind(some(&h.web_root))
    .bind(&h.ssh_auth)
    .bind(clear_password)
    .bind(password.as_ref())
    .bind(password.as_ref())
    .bind(some(&h.git_repo))
    .bind(some(&h.git_branch))
    .bind(some(&h.notes))
    .bind(forget_key)
    .bind(jugg_core::now_unix())
    .bind(site)
    .execute(&env.pool)
    .await
    .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.hosting_set", &json!({ "site": site, "hosting": h.hosting, "auth": h.ssh_auth, "password_changed": password.is_some() })).await;
    if (h.hosting == "ssh" && h.ssh_auth == "key") || h.hosting == "github" {
        crate::hosting::public_key(env).await?;
    }
    Ok(view(env, site).await)
}

pub async fn forget_server_key(env: &SiteEnv, site: &str) -> Result<GoLiveView, String> {
    sqlx::query("UPDATE sites SET host_key = NULL WHERE id = ?").bind(site).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.server_key_forgotten", &json!({ "site": site })).await;
    Ok(view(env, site).await)
}

type Row = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<String>,
    bool,
    bool,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

pub async fn view(env: &SiteEnv, site: &str) -> GoLiveView {
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, name, hosting, platform, server, ssh_user, ssh_port, web_root, ssh_auth, ssh_password_enc IS NOT NULL, coalesce(host_key, '') != '', \
         git_repo, git_branch, deploy_notes, last_deploy_at, last_deploy_error FROM sites WHERE id = ?",
    )
    .bind(site)
    .fetch_optional(&env.pool)
    .await
    .ok()
    .flatten();
    let Some((id, name, hosting, platform, server, user, port, root, auth, has_password, pinned, repo, branch, notes, deployed, deploy_error)) = row else { return GoLiveView::default() };
    let public_key: Option<String> = sqlx::query_scalar("SELECT ssh_public FROM golive WHERE id = 'golive'").fetch_optional(&env.pool).await.ok().flatten().flatten();
    GoLiveView {
        site: id,
        site_name: name,
        sites: sites(env).await.into_iter().map(|(id, name, host)| (id, name, host.unwrap_or_default())).collect(),
        target: match hosting.as_deref() {
            Some("vps" | "other") => "ssh".into(),
            Some(h @ ("ssh" | "github")) => h.into(),
            _ => String::new(),
        },
        platform: platform.unwrap_or_default(),
        server: server.unwrap_or_default(),
        ssh_user: user.unwrap_or_default(),
        ssh_port: port.and_then(|p| u16::try_from(p).ok()).unwrap_or(22),
        web_root: root.unwrap_or_default(),
        ssh_auth: auth.unwrap_or_else(|| "key".into()),
        has_password,
        server_key_pinned: pinned,
        git_repo: repo.unwrap_or_default(),
        git_branch: branch.unwrap_or_else(|| "gh-pages".into()),
        notes: notes.unwrap_or_default(),
        public_key: public_key.unwrap_or_default(),
        url: env.url_of(site).await,
        last_deploy_at: deployed,
        last_deploy_error: deploy_error,
    }
}

/// One paragraph for the agent: where the site goes and how it's set up there.
pub fn summary(v: &GoLiveView) -> String {
    let mut s = format!("Site “{}” ({}). Sites: {}.\n", v.site_name, v.site, v.sites.iter().map(|(id, n, _)| format!("{n} ({id})")).collect::<Vec<_>>().join(", "));
    let platform = if v.platform.is_empty() { String::new() } else { format!(" Platform: {}.", v.platform) };
    match v.target.as_str() {
        "ssh" => s.push_str(&format!(
            "Publishing sends the built site over SSH to {}@{}:{} (port {}), logging in with {}.{platform}\n",
            or(&v.ssh_user, "?"),
            or(&v.server, "?"),
            or(&v.web_root, "?"),
            v.ssh_port,
            if v.ssh_auth == "password" { "the owner's saved password" } else { "Juggernaught's SSH key" }
        )),
        "github" => s.push_str(&format!("Publishing pushes the built site to github.com/{} on the {} branch (replacing what's there), with Juggernaught's key as a deploy key.{platform}\n", or(&v.git_repo, "?"), v.git_branch)),
        _ => s.push_str("Not connected yet: the site is built and previewed here only. The owner connects a server or GitHub repository on the Go live page.\n"),
    }
    if !v.notes.is_empty() {
        s.push_str(&format!("Owner's setup notes (make what you build work with this):\n{}\n", v.notes));
    }
    match (&v.last_deploy_error, v.last_deploy_at) {
        (Some(e), _) => s.push_str(&format!("Last send failed: {e}\n")),
        (None, Some(_)) => s.push_str("Last send worked.\n"),
        _ => {}
    }
    s.push_str("The owner changes this on the Go live page (sidebar → Go live). Never ask for a password or key in chat.");
    s
}

fn or<'a>(s: &'a str, d: &'a str) -> &'a str {
    if s.is_empty() { d } else { s }
}

// ------------------------------------------------------------------ agent tool

pub struct GoLiveStatus(pub std::sync::Arc<SiteEnv>);

#[async_trait::async_trait]
impl jugg_tools::Tool for GoLiveStatus {
    fn spec(&self) -> jugg_tools::ToolSpec {
        jugg_tools::ToolSpec {
            name: "go_live_status".into(),
            description: "Where a website is sent when it's published (the owner's server over SSH, or a GitHub repository), on which platform, and the owner's setup notes for it. Read it before building or publishing a site so it works where it lives; send the owner to the Go live page (sidebar) to connect or change it.".into(),
            input_schema: json!({"type":"object","properties":{"site":{"type":"string","description":"which website (name or id); the main site if left out"}}}),
            risk: jugg_core::Risk::Read,
            long_running: false,
        }
    }
    async fn run(&self, args: Value, _ctx: &jugg_tools::ToolContext) -> Result<jugg_tools::ToolOutput, jugg_tools::ToolError> {
        let site = self.0.resolve_site(args["site"].as_str()).await.map_err(jugg_tools::ToolError::Args)?;
        let v = view(&self.0, &site).await;
        Ok(jugg_tools::ToolOutput { summary: summary(&v), files: vec![], data: json!({ "target": v.target, "platform": v.platform }) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(hosting: &str) -> HostingInput {
        HostingInput { hosting: hosting.into(), ..Default::default() }
    }

    #[test]
    fn site_ids_are_plain() {
        assert_eq!(site_id("My Shop!"), "my-shop");
        assert_eq!(site_id("  "), "site");
    }

    #[test]
    fn forms_are_checked_and_cleaned() {
        assert!(validate(&input("ftp")).is_err());
        assert!(validate(&input("")).is_ok(), "not connected yet");
        let mut h = input("ssh");
        h.server = "203.0.113.7; rm".into();
        assert!(validate(&h).is_err());
        h.server = " host.example.com ".into();
        h.ssh_auth = "password".into();
        h.password = Some("pa ss".into());
        h.notes = "Shared host, PHP 8.\u{7}\nUse public_html.".into();
        let ok = validate(&h).unwrap();
        assert_eq!((ok.server.as_str(), ok.ssh_auth.as_str(), ok.notes.as_str()), ("host.example.com", "password", "Shared host, PHP 8.\nUse public_html."));
        let mut g = input("github");
        g.git_repo = "https://github.com/lance/site.git".into();
        let ok = validate(&g).unwrap();
        assert_eq!((ok.git_repo.as_str(), ok.git_branch.as_str()), ("lance/site", "gh-pages"));
        g.git_repo = "not a repo".into();
        assert!(validate(&g).is_err());
    }

    #[test]
    fn summary_tells_the_agent_where_and_how() {
        let v = GoLiveView {
            site: "main".into(),
            site_name: "Main".into(),
            target: "github".into(),
            git_repo: "lance/site".into(),
            git_branch: "gh-pages".into(),
            platform: "GitHub Pages".into(),
            notes: "Custom domain is set in the repo.".into(),
            ..Default::default()
        };
        let s = summary(&v);
        assert!(s.contains("github.com/lance/site") && s.contains("GitHub Pages") && s.contains("Custom domain is set"));
        assert!(summary(&GoLiveView::default()).contains("Not connected yet"));
    }
}
