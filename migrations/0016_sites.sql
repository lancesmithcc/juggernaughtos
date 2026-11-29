-- Several websites: each site has its own pages, domain (a domain or a subdomain)
-- and hosting. The first site is "main" and inherits everything Go live knew.
CREATE TABLE sites (
    id                TEXT PRIMARY KEY,
    name              TEXT NOT NULL,
    -- the full hostname visitors use: example.com or shop.example.com
    host              TEXT,
    -- the registered domain it belongs to (for a subdomain, its parent)
    apex              TEXT,
    registered        INTEGER,
    registrar         TEXT,
    cf_zone_id        TEXT,
    zone_status       TEXT,
    nameservers       TEXT,
    current_ns        TEXT,
    -- vps (recommended: Cloudflare + your server) | other (another host over SSH) | here (this Juggernaught)
    hosting           TEXT,
    platform          TEXT,
    -- where the domain points and where files go: an IP or hostname
    server            TEXT,
    ssh_user          TEXT,
    ssh_port          INTEGER,
    web_root          TEXT,
    -- the server's SSH host key, pinned on first connection
    host_key          TEXT,
    dns_status        TEXT,
    last_deploy_at    INTEGER,
    last_deploy_error TEXT,
    last_error        TEXT,
    checked_at        INTEGER,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);

INSERT INTO sites (id, name, host, apex, registered, registrar, cf_zone_id, zone_status, nameservers, current_ns, hosting, last_error, checked_at, created_at, updated_at)
SELECT 'main', 'Main site', domain, domain, registered, registrar, cf_zone_id, zone_status, nameservers, current_ns,
       CASE target WHEN 'home' THEN 'here' WHEN 'vps' THEN 'vps' ELSE NULL END, last_error, checked_at, updated_at, updated_at
FROM golive WHERE id = 'golive';
INSERT OR IGNORE INTO sites (id, name, created_at, updated_at) VALUES ('main', 'Main site', CAST(strftime('%s','now') AS INTEGER), CAST(strftime('%s','now') AS INTEGER));

CREATE TABLE site_pages_new (
    id           TEXT PRIMARY KEY,
    site_id      TEXT NOT NULL DEFAULT 'main',
    slug         TEXT NOT NULL,
    title        TEXT NOT NULL,
    blocks_json  TEXT NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('draft','published','archived')),
    updated_at   INTEGER NOT NULL,
    UNIQUE (site_id, slug)
);
INSERT INTO site_pages_new (id, site_id, slug, title, blocks_json, status, updated_at)
SELECT id, 'main', slug, title, blocks_json, status, updated_at FROM site_pages;
DROP TABLE site_pages;
ALTER TABLE site_pages_new RENAME TO site_pages;

ALTER TABLE site_deploys ADD COLUMN site_id TEXT NOT NULL DEFAULT 'main';

-- Juggernaught's own SSH key for publishing to servers: the owner adds the public
-- half to their server; the private half is sealed and never shown.
ALTER TABLE golive ADD COLUMN ssh_key_enc BLOB;
ALTER TABLE golive ADD COLUMN ssh_public TEXT;
