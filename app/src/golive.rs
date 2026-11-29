//! Go live: put this Juggernaught on the internet under the owner's own domain.
//!
//! Phase A (here): the domain and Cloudflare. Juggernaught does everything it can on
//! its own (availability and registrar lookups, adding the domain to Cloudflare,
//! watching nameservers move) and stops at the steps only the owner can do: making
//! accounts, paying, creating an API token, changing nameservers at their registrar.
//! A background check notices when those are done and carries on.
//!
//! The Cloudflare token is sealed like other provider secrets and never leaves the
//! server. Juggernaught never buys anything: the owner pays on Cloudflare's own page.

use crate::api::{GoLiveStep, GoLiveView};
use crate::site::SiteEnv;
use jugg_db::sqlx;
use serde_json::{json, Value};

const TOKEN_AAD: &[u8] = b"golive:cloudflare_token";
const CF_API: &str = "https://api.cloudflare.com/client/v4";

/// Cloudflare's token page with exactly the permissions Go live needs pre-selected:
/// add the domain (Zone Edit), manage its DNS (DNS Edit), find the account
/// (Account Settings Read).
pub fn token_url() -> String {
    let perms = r#"[{"key":"zone","type":"edit"},{"key":"dns","type":"edit"},{"key":"account_settings","type":"read"}]"#;
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    format!("https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys={}&accountId=%2A&zoneId=all&name={}", enc(perms), enc("Juggernaught Go live"))
}

pub const SIGN_UP_URL: &str = "https://dash.cloudflare.com/sign-up";
/// Cloudflare's own register page (sells at cost); `:account` picks the owner's account.
pub const BUY_URL: &str = "https://dash.cloudflare.com/?to=/:account/domains/register";

/// `https://www.Example.com/` → `example.com`. Only plain ASCII hostnames with a dot.
pub fn normalise_domain(input: &str) -> Result<String, String> {
    let mut d = input.trim().to_ascii_lowercase();
    for p in ["https://", "http://"] {
        if let Some(rest) = d.strip_prefix(p) {
            d = rest.to_string();
        }
    }
    let d = d.split(['/', '?', '#']).next().unwrap_or_default().trim_end_matches('.');
    let d = d.strip_prefix("www.").unwrap_or(d);
    let label_ok = |l: &str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let labels: Vec<&str> = d.split('.').collect();
    if d.len() > 253 || labels.len() < 2 || !labels.iter().all(|l| label_ok(l)) || labels.last().is_some_and(|t| t.chars().all(|c| c.is_ascii_digit())) {
        return Err("That doesn't look like a domain. Type it like yourbusiness.com".into());
    }
    Ok(d.to_string())
}

/// One site's go-live state, plus the account-wide Cloudflare connection.
#[derive(Debug, Default, Clone)]
struct Row {
    site: String,
    name: String,
    domain: Option<String>,
    apex: Option<String>,
    registered: Option<bool>,
    registrar: Option<String>,
    has_token: bool,
    zone_id: Option<String>,
    zone_status: Option<String>,
    nameservers: Vec<String>,
    current_ns: Vec<String>,
    hosting: Option<String>,
    platform: Option<String>,
    server: Option<String>,
    ssh_user: Option<String>,
    ssh_port: Option<i64>,
    web_root: Option<String>,
    host_key: bool,
    dns_status: Option<String>,
    last_deploy_at: Option<i64>,
    last_deploy_error: Option<String>,
    last_error: Option<String>,
    checked_at: Option<i64>,
}

impl Row {
    fn subdomain(&self) -> bool {
        matches!((&self.domain, &self.apex), (Some(d), Some(a)) if d != a)
    }
    fn remote(&self) -> bool {
        matches!(self.hosting.as_deref(), Some("vps") | Some("other"))
    }
}

type Raw = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

async fn load(env: &SiteEnv, site: &str) -> Row {
    let r: Option<Raw> = sqlx::query_as(
        "SELECT id, name, host, apex, registered, registrar, cf_zone_id, zone_status, nameservers, current_ns, hosting, platform, server, ssh_user, ssh_port, web_root FROM sites WHERE id = ?",
    )
    .bind(site)
    .fetch_optional(&env.pool)
    .await
    .ok()
    .flatten();
    let Some((id, name, domain, apex, registered, registrar, zone_id, zone_status, ns, cur, hosting, platform, server, ssh_user, ssh_port, web_root)) = r else { return Row::default() };
    let more: Option<(Option<String>, Option<String>, Option<i64>, Option<String>, Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT host_key, dns_status, last_deploy_at, last_deploy_error, last_error, checked_at FROM sites WHERE id = ?").bind(site).fetch_optional(&env.pool).await.ok().flatten();
    let (host_key, dns_status, last_deploy_at, last_deploy_error, last_error, checked_at) = more.unwrap_or_default();
    let has_token: bool = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM golive WHERE id = 'golive' AND cf_token_enc IS NOT NULL").fetch_one(&env.pool).await.unwrap_or(0) > 0;
    let list = |s: Option<String>| s.and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok()).unwrap_or_default();
    Row {
        site: id,
        name,
        domain,
        apex,
        registered: registered.map(|v| v == 1),
        registrar,
        has_token,
        zone_id,
        zone_status,
        nameservers: list(ns),
        current_ns: list(cur),
        hosting,
        platform,
        server,
        ssh_user,
        ssh_port,
        web_root,
        host_key: host_key.is_some_and(|k| !k.is_empty()),
        dns_status,
        last_deploy_at,
        last_deploy_error,
        last_error,
        checked_at,
    }
}

async fn ensure_row(env: &SiteEnv) -> Result<(), String> {
    sqlx::query("INSERT INTO golive (id, updated_at) VALUES ('golive', ?) ON CONFLICT(id) DO NOTHING").bind(jugg_core::now_unix()).execute(&env.pool).await.map_err(|e| e.to_string())?;
    Ok(())
}

async fn token(env: &SiteEnv) -> Option<String> {
    let enc: Option<Vec<u8>> = sqlx::query_scalar("SELECT cf_token_enc FROM golive WHERE id = 'golive'").fetch_optional(&env.pool).await.ok().flatten().flatten();
    String::from_utf8(jugg_crypto::open(&env.ring, &enc?, TOKEN_AAD).ok()?).ok()
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).user_agent("Juggernaught-OS").build().unwrap_or_default()
}

// ------------------------------------------------------------------ public lookups

/// RDAP: is the domain registered, and with whom? `None` when the registry can't say.
async fn rdap(domain: &str) -> (Option<bool>, Option<String>) {
    let Ok(r) = http().get(format!("https://rdap.org/domain/{domain}")).header("accept", "application/rdap+json").send().await else { return (None, None) };
    match r.status().as_u16() {
        404 => (Some(false), None),
        200 => {
            let v: Value = r.json().await.unwrap_or_default();
            (Some(true), registrar_name(&v))
        }
        _ => (None, None),
    }
}

/// The names a hostname could be registered under, most specific first:
/// `shop.example.co.uk` → `shop.example.co.uk`, `example.co.uk`, `co.uk`.
pub fn parents(host: &str) -> Vec<String> {
    let labels: Vec<&str> = host.split('.').collect();
    (0..labels.len().saturating_sub(1)).map(|i| labels[i..].join(".")).collect()
}

/// For a hostname that may be a subdomain: the registered domain it belongs to,
/// whether it's registered and with whom. Walks up from the full name until the
/// registry knows one; when none is registered, the shortest real candidate (the
/// one the owner would buy) is reported as available.
async fn registered_parent(host: &str) -> (String, Option<bool>, Option<String>) {
    let cands = parents(host);
    let mut unknown = false;
    for c in &cands {
        match rdap(c).await {
            (Some(true), reg) => return (c.clone(), Some(true), reg),
            (Some(false), _) => {}
            (None, _) => unknown = true,
        }
    }
    // Two labels is the usual registrable name (example.com); a public suffix like
    // co.uk is never "available", so stop at the next one up.
    let apex = cands.iter().rev().find(|c| c.split('.').count() >= 2 && !c.starts_with("co.") && !c.starts_with("com.")).cloned().unwrap_or_else(|| host.to_string());
    (apex, if unknown { None } else { Some(false) }, None)
}

/// The registrar's display name from an RDAP domain record (its vCard `fn`).
fn registrar_name(v: &Value) -> Option<String> {
    v["entities"].as_array()?.iter().find(|e| e["roles"].as_array().is_some_and(|r| r.iter().any(|x| x == "registrar"))).and_then(|e| {
        e["vcardArray"][1].as_array()?.iter().find(|p| p[0] == "fn").and_then(|p| p[3].as_str()).map(|s| s.chars().take(80).collect())
    })
}

/// The domain's nameservers as public DNS sees them (DNS over HTTPS).
async fn public_ns(domain: &str) -> Vec<String> {
    let Ok(r) = http().get(format!("https://cloudflare-dns.com/dns-query?name={domain}&type=NS")).header("accept", "application/dns-json").send().await else { return vec![] };
    let v: Value = r.json().await.unwrap_or_default();
    let mut ns: Vec<String> = v["Answer"].as_array().map(|a| a.iter().filter(|x| x["type"] == 2).filter_map(|x| x["data"].as_str()).map(|s| s.trim_end_matches('.').to_ascii_lowercase()).collect()).unwrap_or_default();
    ns.sort();
    ns
}

// ------------------------------------------------------------------ Cloudflare API

struct Cf {
    token: String,
}

impl Cf {
    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, String> {
        let mut req = http().request(method, format!("{CF_API}{path}")).bearer_auth(&self.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let v: Value = req.send().await.map_err(|e| format!("couldn't reach Cloudflare: {e}"))?.json().await.map_err(|e| format!("Cloudflare sent something unexpected: {e}"))?;
        if v["success"].as_bool() == Some(true) {
            return Ok(v["result"].clone());
        }
        let msgs: Vec<String> = v["errors"].as_array().map(|a| a.iter().map(|e| format!("{} ({})", e["message"].as_str().unwrap_or("error"), e["code"])).collect()).unwrap_or_default();
        Err(if msgs.is_empty() { "Cloudflare said no".into() } else { msgs.join("; ") })
    }

    async fn verify(&self) -> Result<(), String> {
        let r = self.call(reqwest::Method::GET, "/user/tokens/verify", None).await.map_err(|e| {
            tracing::info!(error = %e, "cloudflare token rejected");
            "Cloudflare didn't accept that token. Copy it again from Cloudflare (it's only shown once; if it's gone, create a new one with the link).".to_string()
        })?;
        if r["status"] == "active" { Ok(()) } else { Err("That token isn't active. Create a new one with the link.".into()) }
    }

    async fn account(&self) -> Result<String, String> {
        let r = self.call(reqwest::Method::GET, "/accounts?per_page=5", None).await?;
        r.as_array().and_then(|a| a.first()).and_then(|a| a["id"].as_str()).map(str::to_string).ok_or_else(|| "The token can't see your Cloudflare account. Create it again with the link (it includes Account Settings: Read).".into())
    }

    async fn zone(&self, domain: &str) -> Result<Option<Value>, String> {
        let r = self.call(reqwest::Method::GET, &format!("/zones?name={domain}"), None).await?;
        Ok(r.as_array().and_then(|a| a.first()).cloned())
    }

    async fn add_zone(&self, account: &str, domain: &str) -> Result<Value, String> {
        self.call(reqwest::Method::POST, "/zones", Some(json!({ "name": domain, "account": { "id": account }, "type": "full" }))).await.map_err(|e| format!("Cloudflare couldn't add {domain}: {e}"))
    }

    /// Point `host` at `target` (an IP or a hostname), proxied through Cloudflare.
    /// Replaces an A/AAAA/CNAME record already there for that exact name.
    async fn point(&self, zone: &str, host: &str, target: &str) -> Result<(), String> {
        let kind = record_type(target);
        let existing = self.call(reqwest::Method::GET, &format!("/zones/{zone}/dns_records?name={host}&per_page=20"), None).await?;
        let body = json!({ "type": kind, "name": host, "content": target, "proxied": true, "ttl": 1, "comment": "Juggernaught website" });
        let mut done = false;
        for r in existing.as_array().into_iter().flatten().filter(|r| matches!(r["type"].as_str(), Some("A" | "AAAA" | "CNAME"))) {
            let id = r["id"].as_str().unwrap_or_default();
            if !done && r["type"] == kind {
                self.call(reqwest::Method::PUT, &format!("/zones/{zone}/dns_records/{id}"), Some(body.clone())).await?;
                done = true;
            } else {
                self.call(reqwest::Method::DELETE, &format!("/zones/{zone}/dns_records/{id}"), None).await?;
            }
        }
        if !done {
            self.call(reqwest::Method::POST, &format!("/zones/{zone}/dns_records"), Some(body)).await?;
        }
        Ok(())
    }
}

/// A for IPv4, AAAA for IPv6, otherwise CNAME.
pub fn record_type(target: &str) -> &'static str {
    match target.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(_)) => "A",
        Ok(std::net::IpAddr::V6(_)) => "AAAA",
        Err(_) => "CNAME",
    }
}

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

/// Add a website (its own pages, domain and hosting). Returns its id.
pub async fn create_site(env: &SiteEnv, name: &str, domain: Option<&str>) -> Result<String, String> {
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
    if let Some(d) = domain.filter(|d| !d.trim().is_empty()) {
        set_domain(env, &id, d).await?;
    }
    Ok(id)
}

// ------------------------------------------------------------------ steps the owner takes

pub async fn set_domain(env: &SiteEnv, site: &str, input: &str) -> Result<GoLiveView, String> {
    let domain = normalise_domain(input)?;
    let taken: Option<String> = sqlx::query_scalar("SELECT name FROM sites WHERE host = ? AND id != ?").bind(&domain).bind(site).fetch_optional(&env.pool).await.map_err(|e| e.to_string())?;
    if let Some(other) = taken {
        return Err(format!("{domain} is already used by the site “{other}”."));
    }
    let n = sqlx::query("UPDATE sites SET host = ?, apex = NULL, registered = NULL, registrar = NULL, cf_zone_id = NULL, zone_status = NULL, nameservers = NULL, current_ns = NULL, dns_status = NULL, last_error = NULL, updated_at = ? WHERE id = ?")
        .bind(&domain)
        .bind(jugg_core::now_unix())
        .bind(site)
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    if n == 0 {
        return Err("That site no longer exists.".into());
    }
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.domain_set", &json!({ "site": site, "domain": domain })).await;
    refresh(env, site).await;
    Ok(view(env, site).await)
}

pub async fn save_token(env: &SiteEnv, site: &str, token: &str) -> Result<GoLiveView, String> {
    let token = token.trim();
    if token.len() < 20 || token.len() > 200 || !token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("That doesn't look like a Cloudflare API token. Copy the whole token Cloudflare shows after you click Create Token.".into());
    }
    let cf = Cf { token: token.to_string() };
    cf.verify().await?;
    let account = cf.account().await?;
    let enc = jugg_crypto::seal(&env.ring, token.as_bytes(), TOKEN_AAD).map_err(|e| e.to_string())?;
    ensure_row(env).await?;
    sqlx::query("UPDATE golive SET cf_token_enc = ?, cf_account_id = ?, last_error = NULL, updated_at = ? WHERE id = 'golive'")
        .bind(enc)
        .bind(&account)
        .bind(jugg_core::now_unix())
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.cloudflare_connected", &json!({})).await;
    for (id, _, _) in sites(env).await {
        refresh(env, &id).await;
    }
    Ok(view(env, site).await)
}

pub async fn forget_token(env: &SiteEnv, site: &str) -> Result<GoLiveView, String> {
    sqlx::query("UPDATE golive SET cf_token_enc = NULL, cf_account_id = NULL, updated_at = ? WHERE id = 'golive'").bind(jugg_core::now_unix()).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.cloudflare_disconnected", &json!({})).await;
    Ok(view(env, site).await)
}

/// Where a site lives: `vps` (recommended: Cloudflare in front of the owner's own
/// server), `other` (another host the owner names, over SSH) or `here` (this box).
pub async fn set_hosting(env: &SiteEnv, site: &str, h: &crate::api::HostingInput) -> Result<GoLiveView, String> {
    use crate::hosting::{valid_root, valid_server, valid_user};
    if !matches!(h.hosting.as_str(), "vps" | "other" | "here") {
        return Err("Choose Cloudflare + your server, another host, or this Juggernaught.".into());
    }
    let clean = |s: &str| s.trim().to_string();
    let (server, user, root, platform) = (clean(&h.server), clean(&h.ssh_user), clean(&h.web_root), clean(&h.platform).chars().filter(|c| !c.is_control()).take(60).collect::<String>());
    let port = h.ssh_port.unwrap_or(22);
    if h.hosting != "here" {
        if !server.is_empty() && !valid_server(&server) {
            return Err("The server should be an IP address (like 203.0.113.7) or a hostname, nothing else.".into());
        }
        if !user.is_empty() && !valid_user(&user) {
            return Err("The SSH user should be a plain login name, like deploy or ubuntu.".into());
        }
        if !root.is_empty() && !valid_root(&root) {
            return Err("The web folder should be a path like /var/www/site or public_html (letters, numbers, / . _ - ~).".into());
        }
        if port == 0 {
            return Err("The SSH port is usually 22.".into());
        }
    }
    let old = load(env, site).await;
    // A different server forgets the pinned key of the old one.
    let forget_key = old.server.as_deref() != Some(server.as_str());
    sqlx::query("UPDATE sites SET hosting = ?, platform = ?, server = ?, ssh_user = ?, ssh_port = ?, web_root = ?, host_key = CASE WHEN ? THEN NULL ELSE host_key END, dns_status = CASE WHEN ? THEN NULL ELSE dns_status END, updated_at = ? WHERE id = ?")
        .bind(&h.hosting)
        .bind(Some(platform).filter(|p| !p.is_empty()))
        .bind(Some(server).filter(|s| !s.is_empty()))
        .bind(Some(user).filter(|s| !s.is_empty()))
        .bind(i64::from(port))
        .bind(Some(root).filter(|s| !s.is_empty()))
        .bind(forget_key)
        .bind(forget_key)
        .bind(jugg_core::now_unix())
        .bind(site)
        .execute(&env.pool)
        .await
        .map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.hosting_set", &json!({ "site": site, "hosting": h.hosting })).await;
    if h.hosting != "here" {
        crate::hosting::public_key(env).await?;
    }
    Ok(view(env, site).await)
}

pub async fn forget_server_key(env: &SiteEnv, site: &str) -> Result<GoLiveView, String> {
    sqlx::query("UPDATE sites SET host_key = NULL WHERE id = ?").bind(site).execute(&env.pool).await.map_err(|e| e.to_string())?;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.server_key_forgotten", &json!({ "site": site })).await;
    Ok(view(env, site).await)
}

/// Point the site's hostname at its server through Cloudflare (proxied, so visitors
/// get Cloudflare's HTTPS and the server's address stays private).
pub async fn point_domain(env: &SiteEnv, site: &str) -> Result<GoLiveView, String> {
    let r = load(env, site).await;
    let host = r.domain.clone().ok_or("Set the domain first.")?;
    let server = r.server.clone().filter(|s| !s.is_empty()).ok_or("Fill in the server's address first.")?;
    let zone = r.zone_id.clone().ok_or("The domain needs to be on Cloudflare first.")?;
    if r.zone_status.as_deref() != Some("active") {
        return Err("Cloudflare hasn't activated the domain yet; that happens when the nameservers have moved.".into());
    }
    let cf = Cf { token: token(env).await.ok_or("Connect Cloudflare first.")? };
    let result = cf.point(&zone, &host, &server).await;
    let status = if result.is_ok() { "pointed" } else { "failed" };
    let _ = sqlx::query("UPDATE sites SET dns_status = ?, last_error = ?, updated_at = ? WHERE id = ?")
        .bind(status)
        .bind(result.as_ref().err())
        .bind(jugg_core::now_unix())
        .bind(site)
        .execute(&env.pool)
        .await;
    let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.dns_pointed", &json!({ "site": site, "host": host, "ok": result.is_ok() })).await;
    result.map_err(|e| format!("Cloudflare couldn't set the record: {e}"))?;
    Ok(view(env, site).await)
}

/// Look again at everything that can change outside: registration (of the domain,
/// or the parent of a subdomain), the Cloudflare zone, the nameservers. Adds the
/// registered domain to Cloudflare when it isn't there yet. Returns whether
/// anything moved forward.
pub async fn refresh(env: &SiteEnv, site: &str) -> bool {
    let before = load(env, site).await;
    let Some(host) = before.domain.clone() else { return false };
    let (apex, registered, registrar) = registered_parent(&host).await;
    let current_ns = public_ns(&apex).await;
    let mut zone_id = before.zone_id.clone();
    let mut zone_status = before.zone_status.clone();
    let mut nameservers = before.nameservers.clone();
    let mut error = None;
    if let Some(tok) = token(env).await {
        let cf = Cf { token: tok };
        let zone = match cf.zone(&apex).await {
            Ok(Some(z)) => Some(z),
            // Only add a registered domain: an unregistered one can't be activated.
            Ok(None) if registered == Some(true) => {
                let account: Option<String> = sqlx::query_scalar("SELECT cf_account_id FROM golive WHERE id = 'golive'").fetch_optional(&env.pool).await.ok().flatten().flatten();
                match account {
                    Some(a) => match cf.add_zone(&a, &apex).await {
                        Ok(z) => {
                            let _ = jugg_db::audit::append(&env.pool, Some(&env.signer), "owner", "golive.zone_added", &json!({ "domain": apex })).await;
                            Some(z)
                        }
                        Err(e) => {
                            error = Some(e);
                            None
                        }
                    },
                    None => None,
                }
            }
            Ok(None) => None,
            Err(e) => {
                error = Some(e);
                None
            }
        };
        if let Some(z) = zone {
            zone_id = z["id"].as_str().map(str::to_string);
            zone_status = z["status"].as_str().map(str::to_string);
            nameservers = z["name_servers"].as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect()).unwrap_or_default();
        }
    }
    let _ = sqlx::query(
        "UPDATE sites SET apex = ?, registered = COALESCE(?, registered), registrar = COALESCE(?, registrar), cf_zone_id = ?, zone_status = ?, nameservers = ?, current_ns = ?, last_error = ?, checked_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&apex)
    .bind(registered.map(i64::from))
    .bind(registrar)
    .bind(&zone_id)
    .bind(&zone_status)
    .bind(serde_json::to_string(&nameservers).unwrap_or_default())
    .bind(serde_json::to_string(&current_ns).unwrap_or_default())
    .bind(&error)
    .bind(jugg_core::now_unix())
    .bind(jugg_core::now_unix())
    .bind(site)
    .execute(&env.pool)
    .await;
    let after = load(env, site).await;
    (before.registered != Some(true) && after.registered == Some(true)) || (before.zone_status.as_deref() != Some("active") && after.zone_status.as_deref() == Some("active"))
}

// ------------------------------------------------------------------ what the owner sees

fn step(key: &str, title: &str, status: &str, detail: String) -> GoLiveStep {
    GoLiveStep { key: key.into(), title: title.into(), status: status.into(), detail }
}

fn steps(r: &Row) -> Vec<GoLiveStep> {
    let mut out = Vec::new();
    let Some(domain) = &r.domain else {
        out.push(step("domain", "Your domain", "active", "Type the domain (or subdomain, like shop.yourbusiness.com) this site will use, or one you'd like to buy.".into()));
        out.push(step("cloudflare", "Connect Cloudflare", "todo", String::new()));
        out.push(step("dns", "Domain on Cloudflare", "todo", String::new()));
        out.push(step("where", "Where it lives", "todo", String::new()));
        out.push(step("point", "Point the domain", "todo", String::new()));
        return out;
    };
    let apex = r.apex.clone().unwrap_or_else(|| domain.clone());
    let sub = if r.subdomain() { format!(" (a subdomain of {apex})") } else { String::new() };
    match r.registered {
        Some(false) => out.push(step("domain", "Your domain", "needs_you", format!("{apex} is available. Buy it on Cloudflare (sold at cost, about $10 a year for .com); I'll notice when it's yours."))),
        Some(true) => out.push(step("domain", "Your domain", "done", match &r.registrar {
            Some(reg) => format!("{domain}{sub} · registered with {reg}"),
            None => format!("{domain}{sub}"),
        })),
        None => out.push(step("domain", "Your domain", "done", format!("{domain}{sub} · couldn't confirm who it's registered with; carrying on"))),
    }
    let bought = r.registered != Some(false);
    if !r.has_token {
        out.push(step("cloudflare", "Connect Cloudflare", if bought { "needs_you" } else { "todo" }, "Free Cloudflare account and one API token, so I can set up your domain's DNS.".into()));
    } else {
        out.push(step("cloudflare", "Connect Cloudflare", "done", "Connected. The token is stored encrypted on this box.".into()));
    }
    let dns = match (r.has_token, r.zone_status.as_deref()) {
        (false, _) => step("dns", "Domain on Cloudflare", "todo", String::new()),
        (true, Some("active")) => step("dns", "Domain on Cloudflare", "done", format!("{apex} is active on Cloudflare.")),
        (true, Some(_)) if !r.nameservers.is_empty() => {
            let moved = !r.current_ns.is_empty() && r.current_ns.iter().all(|n| r.nameservers.iter().any(|c| c.eq_ignore_ascii_case(n)));
            if moved {
                step("dns", "Domain on Cloudflare", "waiting", "Your nameservers point at Cloudflare. Cloudflare usually confirms within an hour; I'm checking.".into())
            } else {
                step("dns", "Domain on Cloudflare", "needs_you", format!("At {}, replace the nameservers of {apex} with Cloudflare's two below. It can take a few hours to switch; I'll keep checking.", r.registrar.clone().unwrap_or_else(|| "your registrar".into())))
            }
        }
        (true, _) if !bought => step("dns", "Domain on Cloudflare", "todo", "After you buy the domain.".into()),
        (true, _) => step("dns", "Domain on Cloudflare", "waiting", format!("Adding {apex} to Cloudflare…")),
    };
    let dns_done = dns.status == "done";
    out.push(dns);
    // Where the site lives. Not gated on DNS: the server can be set up meanwhile.
    let configured = r.remote() && r.server.is_some() && r.ssh_user.is_some() && r.web_root.is_some();
    let where_ = match r.hosting.as_deref() {
        None => step("where", "Where it lives", "needs_you", "Recommended: Cloudflare in front of your own server (a VPS from about €5 a month). Or another host you already use, or this Juggernaught.".into()),
        Some("here") => step("where", "Where it lives", "done", "Served by this Juggernaught.".into()),
        Some(h) if !configured => step("where", "Where it lives", "needs_you", if h == "vps" { "Fill in your server's address, SSH user and web folder, and add Juggernaught's key to the server.".into() } else { "Fill in the host's name, its SSH address, user and web folder, and add Juggernaught's key there.".into() }),
        Some(_) => match (&r.last_deploy_at, &r.last_deploy_error) {
            (_, Some(e)) => step("where", "Where it lives", "needs_you", format!("Sending files to {} failed last time: {e}", r.server.clone().unwrap_or_default())),
            (Some(_), None) => step("where", "Where it lives", "done", format!("{}{} · {}@{}:{}", r.platform.clone().map(|p| format!("{p} · ")).unwrap_or_default(), if r.hosting.as_deref() == Some("vps") { "Your server" } else { "Your host" }, r.ssh_user.clone().unwrap_or_default(), r.server.clone().unwrap_or_default(), r.web_root.clone().unwrap_or_default())),
            (None, None) => step("where", "Where it lives", "active", format!("Ready to send files to {}. Press Test connection, then publish.", r.server.clone().unwrap_or_default())),
        },
    };
    out.push(where_);
    let point = match (r.hosting.as_deref(), r.dns_status.as_deref()) {
        (Some("here"), _) => step("point", "Point the domain", "done", "This Juggernaught answers for the domain once it's online.".into()),
        (_, Some("pointed")) => step("point", "Point the domain", "done", format!("{domain} points at {} through Cloudflare (HTTPS on).", r.server.clone().unwrap_or_default())),
        (Some(_), _) if r.server.is_some() && dns_done => step("point", "Point the domain", "active", format!("One click: I add the DNS record for {domain} on Cloudflare.")),
        (Some(_), _) if r.server.is_some() => step("point", "Point the domain", "todo", "After the domain is active on Cloudflare (or add the record yourself; see below).".into()),
        _ => step("point", "Point the domain", "todo", String::new()),
    };
    out.push(point);
    out
}

/// The DNS record(s) the owner adds by hand when they don't use Cloudflare's API.
fn dns_records(r: &Row) -> Vec<String> {
    let (Some(host), Some(server)) = (&r.domain, &r.server) else { return vec![] };
    let apex = r.apex.clone().unwrap_or_else(|| host.clone());
    let name = if host == &apex { "@".to_string() } else { host.trim_end_matches(&format!(".{apex}")).to_string() };
    let mut v = vec![format!("{} record · name {name} · value {server}{}", record_type(server), if r.has_token { " · proxied (orange cloud)" } else { "" })];
    if host == &apex {
        v.push(format!("CNAME record · name www · value {host}"));
    }
    v
}

pub async fn view(env: &SiteEnv, site: &str) -> GoLiveView {
    let r = load(env, site).await;
    let steps = steps(&r);
    let next = steps.iter().find(|s| s.status == "needs_you").map(|s| s.title.clone());
    let public_key: Option<String> = sqlx::query_scalar("SELECT ssh_public FROM golive WHERE id = 'golive'").fetch_optional(&env.pool).await.ok().flatten().flatten();
    let setup = match (&r.hosting, &public_key) {
        (Some(h), Some(k)) if h == "vps" => crate::hosting::vps_setup(r.domain.as_deref().unwrap_or_default(), r.web_root.as_deref().unwrap_or("/var/www/site"), r.ssh_user.as_deref().unwrap_or("deploy"), k),
        _ => String::new(),
    };
    GoLiveView {
        site: r.site.clone(),
        site_name: r.name.clone(),
        sites: sites(env).await.into_iter().map(|(id, name, host)| (id, name, host.unwrap_or_default())).collect(),
        domain: r.domain.clone(),
        apex: r.apex.clone(),
        registered: r.registered,
        registrar: r.registrar.clone(),
        cloudflare_connected: r.has_token,
        zone_status: r.zone_status.clone(),
        nameservers: r.nameservers.clone(),
        current_ns: r.current_ns.clone(),
        target: r.hosting.clone(),
        platform: r.platform.clone().unwrap_or_default(),
        server: r.server.clone().unwrap_or_default(),
        ssh_user: r.ssh_user.clone().unwrap_or_default(),
        ssh_port: r.ssh_port.and_then(|p| u16::try_from(p).ok()).unwrap_or(22),
        web_root: r.web_root.clone().unwrap_or_default(),
        server_key_pinned: r.host_key,
        public_key: public_key.unwrap_or_default(),
        setup_commands: setup,
        dns_records: dns_records(&r),
        url: env.url_of(site).await,
        error: r.last_error.clone(),
        checked_at: r.checked_at,
        needs_you: next,
        steps,
        token_url: token_url(),
        sign_up_url: SIGN_UP_URL.into(),
        buy_url: BUY_URL.into(),
    }
}

/// One paragraph for the agent (and for notification emails).
pub fn summary(v: &GoLiveView) -> String {
    let mut s = format!("Site “{}” ({}). Sites: {}.\n", v.site_name, v.site, v.sites.iter().map(|(_, n, h)| if h.is_empty() { n.clone() } else { format!("{n} ({h})") }).collect::<Vec<_>>().join(", "));
    for st in &v.steps {
        let mark = match st.status.as_str() {
            "done" => "done",
            "needs_you" => "NEEDS THE OWNER",
            "waiting" => "waiting (checked automatically)",
            "active" => "current step",
            _ => "later",
        };
        s.push_str(&format!("- {} [{mark}] {}\n", st.title, st.detail));
    }
    if !v.nameservers.is_empty() && v.zone_status.as_deref() != Some("active") {
        s.push_str(&format!("Cloudflare nameservers to set at the registrar: {}\n", v.nameservers.join(", ")));
    }
    if let Some(e) = &v.error {
        s.push_str(&format!("Last problem: {e}\n"));
    }
    s.push_str("The owner does these on the Go live page (sidebar → Go live). Never ask for the Cloudflare token or any password in chat: tokens are pasted on that page only, and servers are reached with Juggernaught's own SSH key.");
    s
}

/// Every few minutes, while something outside is pending for any site, look again;
/// tell the owner when it moves forward.
pub async fn watch(st: crate::server::AppState) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(180)).await;
        for (id, _, _) in sites(&st.site).await {
            let r = load(&st.site, &id).await;
            let pending = r.domain.is_some() && (r.registered == Some(false) || (r.has_token && r.zone_status.as_deref() != Some("active")));
            if !pending {
                continue;
            }
            if refresh(&st.site, &id).await {
                let v = view(&st.site, &id).await;
                let line = match v.steps.iter().find(|s| s.status != "done") {
                    Some(s) => format!("Next: {} — {}", s.title, s.detail),
                    None => "Everything's done.".into(),
                };
                notify_owner(&st, "Go live moved forward", &format!("{}: \n{}\n\n{line}\n\nOpen Go live in Juggernaught to continue.", v.site_name, v.steps.iter().filter(|s| s.status == "done").map(|s| format!("✓ {} — {}", s.title, s.detail)).collect::<Vec<_>>().join("\n"))).await;
            }
        }
    }
}

async fn notify_owner(st: &crate::server::AppState, subject: &str, text: &str) {
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), "system", "golive.progress", &json!({ "note": subject })).await;
    let Some(mailer) = &st.mailer else { return };
    let row: Option<(String, Vec<u8>)> = sqlx::query_as("SELECT id, email_enc FROM users WHERE role = 'owner' AND disabled_at IS NULL ORDER BY created_at LIMIT 1").fetch_optional(&st.pool).await.ok().flatten();
    let Some((id, enc)) = row else { return };
    let Some(email) = jugg_crypto::open(&st.ring, &enc, format!("users:email:{id}").as_bytes()).ok().and_then(|b| String::from_utf8(b).ok()) else { return };
    let html = format!("<p>{}</p>", text.replace('&', "&amp;").replace('<', "&lt;").replace('\n', "<br>"));
    let _ = mailer.send(&email, subject, text.to_string(), html).await;
}

// ------------------------------------------------------------------ agent tools

pub struct GoLiveStatus(pub std::sync::Arc<SiteEnv>);
pub struct GoLiveDomain(pub std::sync::Arc<SiteEnv>);

fn spec(name: &str, d: &str, schema: Value, risk: jugg_core::Risk) -> jugg_tools::ToolSpec {
    jugg_tools::ToolSpec { name: name.into(), description: d.into(), input_schema: schema, risk, long_running: false }
}

#[async_trait::async_trait]
impl jugg_tools::Tool for GoLiveStatus {
    fn spec(&self) -> jugg_tools::ToolSpec {
        spec("go_live_status", "Where putting the workspace and website online (Go live) stands: domain, Cloudflare, DNS, hosting. Checks again first. Use it when the owner asks about going live, their domain or hosting, then explain the next step in plain words and send them to the Go live page (sidebar) for anything they must do themselves (accounts, payment, the Cloudflare token).",
            json!({"type":"object","properties":{"site":{"type":"string","description":"which website (name, id or domain); the main site if left out"}}}), jugg_core::Risk::Read)
    }
    async fn run(&self, args: Value, _ctx: &jugg_tools::ToolContext) -> Result<jugg_tools::ToolOutput, jugg_tools::ToolError> {
        let site = self.0.resolve_site(args["site"].as_str()).await.map_err(jugg_tools::ToolError::Args)?;
        refresh(&self.0, &site).await;
        let v = view(&self.0, &site).await;
        Ok(jugg_tools::ToolOutput { summary: summary(&v), files: vec![], data: serde_json::to_value(&v.steps).unwrap_or_default() })
    }
}

#[async_trait::async_trait]
impl jugg_tools::Tool for GoLiveDomain {
    fn spec(&self) -> jugg_tools::ToolSpec {
        spec("go_live_set_domain", "Set the domain (or subdomain, like shop.yourbusiness.com) a website goes live on, then check whether it's registered and where. Only with a domain the owner gave you. To start another website, pass new_site with its name.",
            json!({"type":"object","required":["domain"],"properties":{"domain":{"type":"string","description":"e.g. yourbusiness.com or shop.yourbusiness.com"},"site":{"type":"string","description":"which existing website; the main site if left out"},"new_site":{"type":"string","description":"make a new website with this name for the domain"}}}), jugg_core::Risk::Modify)
    }
    async fn run(&self, args: Value, _ctx: &jugg_tools::ToolContext) -> Result<jugg_tools::ToolOutput, jugg_tools::ToolError> {
        let domain = args["domain"].as_str().unwrap_or_default();
        let site = match args["new_site"].as_str().filter(|n| !n.trim().is_empty()) {
            Some(name) => create_site(&self.0, name, None).await.map_err(jugg_tools::ToolError::Args)?,
            None => self.0.resolve_site(args["site"].as_str()).await.map_err(jugg_tools::ToolError::Args)?,
        };
        let v = set_domain(&self.0, &site, domain).await.map_err(jugg_tools::ToolError::Args)?;
        Ok(jugg_tools::ToolOutput { summary: summary(&v), files: vec![], data: serde_json::to_value(&v.steps).unwrap_or_default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_normalised_and_checked() {
        assert_eq!(normalise_domain(" https://www.Northwind-Climbing.co.uk/about ").unwrap(), "northwind-climbing.co.uk");
        assert_eq!(normalise_domain("example.com.").unwrap(), "example.com");
        for bad in ["", "localhost", "exa mple.com", "-bad.com", "1.2.3.4", "a/../b.com", "ex_ample.com", "example.com:8080"] {
            assert!(normalise_domain(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn token_link_preselects_permissions() {
        let u = token_url();
        assert!(u.starts_with("https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys="));
        let q = url::form_urlencoded::parse(u.split_once('?').unwrap().1.as_bytes()).collect::<std::collections::HashMap<_, _>>();
        let perms: Value = serde_json::from_str(&q["permissionGroupKeys"]).unwrap();
        let keys: Vec<&str> = perms.as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["zone", "dns", "account_settings"]);
        assert_eq!(q["accountId"], "*");
        assert_eq!(q["zoneId"], "all");
    }

    #[test]
    fn subdomains_walk_up_to_their_domain() {
        assert_eq!(parents("shop.example.co.uk"), ["shop.example.co.uk", "example.co.uk", "co.uk"]);
        assert_eq!(parents("example.com"), ["example.com"]);
        assert_eq!(normalise_domain("Shop.Example.com").unwrap(), "shop.example.com");
        let r = Row { domain: Some("shop.example.com".into()), apex: Some("example.com".into()), registered: Some(true), ..Default::default() };
        assert!(steps(&r)[0].detail.contains("subdomain of example.com"));
        assert_eq!(steps(&r)[1].status, "needs_you", "a registered parent unlocks Connect Cloudflare");
        assert_eq!(record_type("203.0.113.7"), "A");
        assert_eq!(record_type("2001:db8::1"), "AAAA");
        assert_eq!(record_type("host.example.net"), "CNAME");
        let pointed = Row { server: Some("203.0.113.7".into()), hosting: Some("vps".into()), has_token: true, ..r };
        assert_eq!(dns_records(&pointed), ["A record · name shop · value 203.0.113.7 · proxied (orange cloud)"]);
    }

    #[test]
    fn registrar_from_rdap() {
        let v = json!({"entities":[{"roles":["registrar"],"vcardArray":["vcard",[["version",{},"text","4.0"],["fn",{},"text","Namecheap, Inc."]]]}]});
        assert_eq!(registrar_name(&v).as_deref(), Some("Namecheap, Inc."));
        assert_eq!(registrar_name(&json!({})), None);
    }

    #[test]
    fn steps_follow_the_owner() {
        let base = Row { domain: Some("example.com".into()), registered: Some(true), ..Default::default() };
        let s = steps(&base);
        assert_eq!(s[1].status, "needs_you", "connect Cloudflare next");
        let buying = Row { registered: Some(false), ..base.clone() };
        assert_eq!(steps(&buying)[0].status, "needs_you");
        let pending = Row { has_token: true, zone_status: Some("pending".into()), nameservers: vec!["ada.ns.cloudflare.com".into(), "bob.ns.cloudflare.com".into()], current_ns: vec!["ns1.registrar.com".into()], ..base.clone() };
        assert_eq!(steps(&pending)[2].status, "needs_you", "change nameservers");
        let moved = Row { current_ns: vec!["ada.ns.cloudflare.com".into(), "bob.ns.cloudflare.com".into()], ..pending.clone() };
        assert_eq!(steps(&moved)[2].status, "waiting");
        let active = Row { zone_status: Some("active".into()), ..moved };
        let s = steps(&active);
        assert_eq!((s[2].status.as_str(), s[3].status.as_str()), ("done", "needs_you"), "choose where it lives");
        let hosted = Row { hosting: Some("vps".into()), server: Some("203.0.113.7".into()), ssh_user: Some("deploy".into()), web_root: Some("/var/www/site".into()), ..active };
        let s = steps(&hosted);
        assert_eq!((s[3].status.as_str(), s[4].status.as_str()), ("active", "active"), "test the server; point the domain");
    }
}
