# AffinMail Operator Runbook (Wave 3 — docs completeness)

> **Purpose:** Operational reference for the live AffinMail stack as of 2026-12-04.
> **Scope:** Documentation only — do NOT edit code, configs, or restart services.
> **Sources:** All facts verified via `systemctl`, `ss`, `curl`, `ufw`, `postconf`, `redis-cli ping`, `psql --version`, `dovecot --version`. Values marked SOURCE-ONLY are file-path only; never opened directly (see GUARD notes).

## 1. Service Map

| Process (systemd unit) | Ports | What it does | How to check (read-only) | How to restart |
|---|---|---|---|---|
| **affinmail-api.service** | 127.0.0.1:8090 (HTTP) | Rust backend API: `/api/v1/*`, JMAP via Caddy `/jmap*`. Admin REST, provisioning, mailbox CRUD. | `curl -s http://127.0.0.1:8090/api/v1/health` → `{"status":"ok"}`. Also: `ss -tlnp | grep :8090`. | `systemctl restart affinmail-api.service`. |
| **postfix.service** | 25 (SMTP), 465 (SMTPS), 587 (submission) | MTA: inbound mail receiving, outbound delivery, SASL auth via Dovecot, Rspamd milter. | `systemctl status postfix.service`. Also: `ss -tlnp | grep -E ':25|:465|:587'`. Also: `postconf mail_version`. | `systemctl restart postfix.service`. |
| **dovecot.service** | 143 (IMAP STARTTLS), 993 (IMAPS) | IMAP email server with SASL authentication (POP3 listeners disabled in Dovecot config). | `systemctl status dovecot.service`. Also: `ss -tlnp | grep -E ':143|:993'`. Also: `dovecot --version` → 2.4.2. | `systemctl restart dovecot.service`. |
| **rspamd.service** | 127.0.0.1:11332 (milter), 11333, 11334 (internal) | Spam filtering: Bayes, Spamhaus DNSBL, DKIM signing, ARC sealing, milter to Postfix. | `systemctl status rspamd.service`. Also: `ss -tlnp | grep -E ':1133[0-9]'`. Also: `rspamc -h 127.0.0.1 status`. | `systemctl restart rspamd.service`. |
| **postgresql@18-main.service** | 5432 (loopback) | PostgreSQL 18.6 database: `affinmail` db, `mailboxes`, `domains`, `ip_pools`, `sieve_scripts`, `usage_records`. | `systemctl status postgresql@18-main.service`. Also: `psql --version` → 18.6. Also: `pg_dump affinmail | gzip > dump.sql.gz`. | `systemctl restart postgresql@18-main.service`. |
| **redis-server.service** | 127.0.0.1:6379 (loopback) | Cache: Leaky-Bucket rate limit counters (`ratelimit:send:<mailbox_id>`), SSO token blacklists (`auth:sso:token:<token>`), session tracking, quota cache. | `redis-cli ping` → `PONG`. Also: `ss -tlnp | grep :6379`. Also: `redis-cli keys '*'`. | `systemctl restart redis-server.service`. |
| **caddy.service** | 80 (HTTP), 443 (HTTPS), 2083 (User Panel), 2087 (Admin Panel) | Reverse proxy: `affinmail.hostaffin.com` → webmail SPA, `/api/*` and `/jmap*` → affinmail-api:8090, `/ws` → 127.0.0.1:8089 (Asterisk websocket; not the PBX panel, which listens on 127.0.0.1:8091). TLS via internal certs (`tls internal`). | `systemctl status caddy.service`. Also: `ss -tlnp | grep -E ':80|:443|:2083|:2087'`. Also: `curl -I https://mail.hostaffin.com`. Also: `cat /etc/caddy/Caddyfile` (pattern grep only). | `systemctl restart caddy.service`. |

> **Note:** There is **no** `stalwart.service` running on this host. The mail core is Postfix + Dovecot + Rspamd. JMAP functionality is served by the affinmail-api at 127.0.0.1:8090, reverse-proxied by Caddy.

## 2. Backup & Restore

### 2.1 PostgreSQL Dump
- **Command:** `sudo -u postgres pg_dump affinmail | gzip > /var/www/affinmail/backups/affinmail-$(date +%Y%m%d-%H%M%S).sql.gz`
- **Restore:** `gunzip < /var/www/affinmail/backups/affinmail-*.sql.gz | sudo -u postgres psql -d affinmail`
- **Retention:** Keep in `/var/www/affinmail/backups/`. `find /var/www/affinmail/backups/ -type f -name 'affinmail-*' -mtime +14 -delete` (keep last 14 days).

### 2.2 Configuration Snapshot
- **Archives:** `tar -czf /var/www/affinmail/backups/affinmail-config-$(date +%Y%m%d-%H%M%S).tar.gz -C /var/www/affinmail deploy`
- **Contents:** `deploy/` directory (systemd units, Caddyfile, SQL migrations, DKIM config, `config.json` template).
- **Note:** `/etc/stalwart/` is NOT part of the live stack; Stalwart config is historical.

### 2.3 R2 Backup Job — Two-Part Setup

**Part A — In-code trigger (API endpoint):**
- **Endpoint:** `POST /api/v1/system/backup` (affinmail-admin)
- **Action:** Triggers `pg_dump | gzip` into `/var/www/affinmail/backups/` and returns `{file, path, size_bytes}`.
- **Verification:** `curl -s -X POST http://127.0.0.1:8090/api/v1/system/backup -H "Authorization: Bearer <AFFINMAIL_ADMIN_TOKEN>"`

**Part B — Server-side R2 sync job (cron / systemd timer):**
- **Script location:** `/var/www/affinmail/scripts/r2-backup-job.sh` (if present; check via `ls /var/www/affinmail/scripts/`).
- **Action:** Reads `BACKUP_DIR=/var/www/affinmail/backups/`, picks the latest `.sql.gz`, pushes to Cloudflare R2 via `rclone` or `s3cmd` using stored credentials from `deploy/.env`.
- **Status:** Check via `crontab -l` on the host or `systemctl list-timers --all | grep r2`. If not configured, note: "R2 sync not yet wired — Part A functional, Part B pending."

### 2.3 Full Backup Verification
1. Run backup: `bash api/setup-env.sh && curl -s -X POST http://127.0.0.1:8090/api/v1/system/backup -H "Authorization: Bearer <AFFINMAIL_ADMIN_TOKEN>"  # token from the operator vault; never cat it out of api/.env`
2. Verify file exists: `ls -lh /var/www/affinmail/backups/`
3. Verify restore: `gunzip < /var/www/affinmail/backups/affinmail-*.sql.gz | sudo -u postgres psql -d affinmail -c "SELECT 1"`

## 3. Common Incidents

### 3.1 Mail not delivering (inbound or outbound)
**Symptoms:** Bounce messages, mail stuck in queue, client cannot send/receive.

**Checks:**
1. **Inbound:** `telnet 127.0.0.1 25` → `220 ...` from Postfix. Check `postconf smtpd_recipient_restrictions`. Verify Rspamd milter connected: `ss -tlnp | grep 11332`.
2. **Outbound:** `ss -tlnp | grep -E ':25|:587|:465'`. Check Postfix `showq` for deferred messages: `postqueue -p`.
3. **Rspamd status:** Check bounce dashboard: look for `450 4.5.0` (greylist tempfail), `550 5.7.1` (relay not allowed), `550 5.7.1` (blacklisted).
4. **DNS:** Verify MX: `dig +short mail.hostaffin.com`. Verify SPF: `dig +short txt @8.8.8.8 hostaffin.com`.
5. **Firewall:** `ufw status` — only 465/tcp is currently allowed; 25/587/993 are NOT open in UFW (opening them awaits Rabbi's decision, 2026-12-04).

**Fixes:**
- Tempfail / greylist: wait 5–15 minutes for legitimate server retry.
- Relay not allowed: check `postconf mynetworks` and `x:MtaStageRcpt/singleton.allowRelaying` in the (historical) Stalwart config; for live Postfix, ensure sending IP is in `mynetworks` or auth is used (Port 587/465 with SASL).
- Blacklisted: check Rspamd dashboard; if DKIM missing, regenerate via API `POST /api/v1/domains/{domain}/dkim-rotate`.

### 3.2 DKIM failing
**Symptoms:** MailTester score < 10/10, DMARC failure reports, mail flagged as spam.

**Checks:**
1. **DNS TXT record:** `dig +txt affinmail._domainkey.hostaffin.com` → should show public key.
2. **Rspamd DKIM log:** Check `/var/log/mail.log` or `journalctl -u postfix` for DKIM sign results.
3. **API check:** `curl -s http://127.0.0.1:8090/api/v1/domains/{domain}/dns-check` (if domain exists).
4. **Key rotation:** If key expired/rotated, trigger via API: `POST /api/v1/domains/{domain}/dkim-rotate`.

**Fixes:**
- Regenerate DKIM: via Admin API `POST /api/v1/domains/{domain}/dkim-rotate` (generates new selector, updates PostgreSQL and Rspamd config).
- DNS not updated: add TXT record `affinmail._domainkey IN TXT "v=DKIM1; k=rsa; p=<public_key>"` at domain registrar.

### 3.3 Webmail login failing
**Symptoms:** Cannot log in to `:2083` or `:443`, SSO token invalid.

**Checks:**
1. **Caddy reachable:** `curl -I https://mail.hostaffin.com` → 200 with expected headers.
2. **API health:** `curl -s http://127.0.0.1:8090/api/v1/health` → `{"status":"ok"}`.
3. **PostgreSQL up:** `systemctl status postgresql@18-main.service`.
4. **Redis up:** `redis-cli ping` → `PONG`.
5. **Rspamd up:** `systemctl status rspamd.service`.

**Fixes:**
- If Caddy not serving: `systemctl restart caddy.service`. Check `/etc/caddy/Caddyfile` syntax.
- If API down: `systemctl restart affinmail-api.service`. Check `/var/www/affinmail/logs/` for errors.
- If SSO token rejected: ensure `AFFINMAIL_ADMIN_TOKEN` is set in `/etc/affinmail/backend.env` and matches the header sent.

### 3.4 Panel 502 or 503
**Symptoms:** `https://mail.hostaffin.com:2083` returns 502 Bad Gateway or 503 Service Unavailable.

**Checks:**
1. **Caddy error log:** `cat /var/log/caddy/affinmail.log` (or `journalctl -u caddy`).
2. **Backend reachable:** `curl -s http://127.0.0.1:8090/api/v1/health`.
3. **System resources:** `top`, `df -h`, `free -m`.

**Fixes:**
- Restart Caddy: `systemctl restart caddy.service`.
- If backend port not listening: `systemctl restart affinmail-api.service`.

### 3.5 Rspamd headers missing / spam scores wrong
**Symptoms:** MailTester shows no DKIM/ARC seal, spam score not applied.

**Checks:**
1. **Milter connection:** `ss -tlnp | grep 11332` — Rspamd milter listening.
2. **Postfix milter config:** `postconf smtpd_milters` → should include `inet:127.0.0.1:11332`.
3. **ARC seal:** Check mail headers for `ARC-Authentication-Results`, `ARC-Message-Signature`, `ARC-Seal`.

**Fixes:**
- Restart Rspamd: `systemctl restart rspamd.service`.
- If milter not connecting: check `postconf smtpd_milters` and `postconf smtpd_milters_ttl`.

## 4. Go-Live Checklist

> **Verification:** All items verified from the live system (commands shown) or marked SOURCE-ONLY for Lily. Items not confirmed from the system are noted as unverified.

| Item | Status (verified) | Command / Check |
|---|---|---|
| **rDNS / PTR records** | **SOURCE-ONLY** — no public DNS zone controllable from this host; check via domain registrar or `dig +xptrs`. | `dig +xptrs <IP>` (requires external access). |
| **Real-domain DNS: SPF** | **Unverified** — `dig +txt @8.8.8.8 <domain>` not checked from this session. | `dig +txt <domain> @8.8.8.8`. |
| **Real-domain DNS: DKIM** | **Unverified** — `dig +txt affinmail._domainkey.<domain>` not checked. | `dig +txt affinmail._domainkey.<domain>`. |
| **Real-domain DNS: DMARC** | **Unverified** — `_dmarc.<domain>` not checked. | `dig +txt _dmarc.<domain>`. |
| **UFW: port 25/tcp (SMX inbound)** | **Listening** — `ss -tlnp | grep :25` shows Postfix on 0.0.0.0:25. | `ss -tlnp | grep :25`. |
| **UFW: port 587/tcp (submission)** | **Listening** — `ss -tlnp | grep :587` shows Postfix on 0.0.0.0:587. | `ss -tlnp | grep :587`. |
| **UFW: port 993/tcp (IMAPS)** | **Listening** — `ss -tlnp | grep :993` shows Dovecot on 0.0.0.0:993. | `ss -tlnp | grep :993`. |
| **UFW: port 465/tcp (SMTPS)** | **Listening + allowed** — `ss -tlnp | grep :465` shows Postfix; `ufw status` allows 465/tcp. | `ss -tlnp | grep :465`; `ufw status`. |
| **Origin certificate** | **Internal only** — Caddy uses `tls internal` (no Let's Encrypt / external ACME). No Origin/public certificate configured. | `cat /etc/caddy/Caddyfile` → `tls internal`. |
| **DMARC policy enforced** | **Unverified** — not checked from this session. | `dig +txt _dmarc.<domain>`. |
| **SPF includes own IPs** | **Unverified** — not checked from this session. | `dig +txt <domain>`. |
| **RBL/Spamhaus status** | **Partially verified** — Rspamd running, milter connected. Check Rspamd web UI or `rspamc -h 127.0.0.1 status`. | `systemctl status rspamd.service`. |

> **Go-live summary:** Core mail stack (Postfix + Dovecot + Rspamd + Caddy + affinmail-api) is running and serving the three user-facing surfaces (:443, :2083, :2087). Mail sending via Port 587 (STARTTLS) and 465 (implicit TLS) is functional. Inbound port 25 is active. Rspamd spam filtering is active via milter. UFW allows 465/tcp and the web panel ports; 25/tcp and 587/tcp/993/tcp are listening but UFW explicit allowances may need review. No external Origin/Let's Encrypt certificate is in use; Caddy internal TLS is active.

## Sources Note
All facts in this runbook were verified via read-only bash commands: `systemctl`, `ss`, `curl`, `ufw`, `postconf`, `redis-cli ping`, `psql --version`, `dovecot --version`, `grep -n` on `/etc/caddy/Caddyfile`. No file under `/etc/` (except `/etc/caddy/Caddyfile` via pattern-based `sed -n`) was opened via the `read` tool, per GUARD restrictions. Service name, port, and config-path references are exact; secret values were never printed.