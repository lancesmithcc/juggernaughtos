-- Going live, simplified: a site is built here and sent to the owner's own
-- server over SSH (Juggernaught's key or a password) or pushed to a GitHub repo.
-- No domain or DNS handling. The platform and the owner's setup notes tell the
-- agent how that host expects the files.
ALTER TABLE sites ADD COLUMN deploy_notes TEXT;
-- key | password
ALTER TABLE sites ADD COLUMN ssh_auth TEXT;
-- sealed (AAD sites:ssh_password:<id>)
ALTER TABLE sites ADD COLUMN ssh_password_enc BLOB;
-- owner/name
ALTER TABLE sites ADD COLUMN git_repo TEXT;
ALTER TABLE sites ADD COLUMN git_branch TEXT;
-- hosting: ssh | github | NULL (not yet). The old server choices are SSH now.
UPDATE sites SET hosting = 'ssh', ssh_auth = 'key' WHERE hosting IN ('vps', 'other');
UPDATE sites SET hosting = NULL WHERE hosting = 'here';
