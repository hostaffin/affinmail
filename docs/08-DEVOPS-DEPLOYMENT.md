# AffinMail: DevOps, Infrastructure & Deployment Playbook (Zero Docker Native Bare-Metal)

---

## 1. Infrastructure Architecture & Sizing

### 1.1 Multi-Architecture Hardware Blueprint (x86_64 & ARM64)
AffinMail is engineered for **Zero Docker Dependency** with 100% native execution across both CPU architectures:

| Architecture | Recommended VPS / Instance | CPU Specification | RAM / NVMe | Monthly Est. |
| :--- | :--- | :--- | :--- | :--- |
| **x86_64 (AMD/Intel)** | Hetzner Cloud CPX21 | 3 vCPUs (AMD EPYC) | 4 GB RAM / 80 GB NVMe | ~€7.00 |
| **ARM64 (AArch64)** | Hetzner Cloud CAX21 | 4 vCPUs (Ampere Altra ARM64) | 8 GB RAM / 80 GB NVMe | ~€6.00 |
| **Cloud Alternative** | AWS Graviton (t4g.small / c7g) | 2 vCPUs (Graviton3/4) | 4-8 GB RAM / EBS gp3 | ~$15.00 |

* **ARM64 Efficiency Advantage:** ARM instances (Ampere Altra / Graviton) deliver up to 35% better price-to-performance and lower thermals for Rust and Tokio async I/O.
* **Network & Supported OS:** 1 Gbit/s unmetered port, Dedicated Clean IPv4 + /64 IPv6. First-class native support for **AlmaLinux 8 / 9**, **Rocky Linux 8 / 9**, **Ubuntu 22.04 / 24.04 LTS**, and **Debian 12** (both ARM64 & x86_64).

### 1.2 Memory Allocation Budget (Native Bare-Metal vs Docker)
| Component | Native Idle RAM | Peak Concurrency (5,000 users) |
| :--- | :--- | :--- |
| **Postfix / Dovecot / Rspamd (Mail Core)** | ~50 MB | ~350 MB |
| **PostgreSQL 18 (Native)** | ~45 MB | ~350 MB |
| **Redis 8 (Native In-Memory)** | ~15 MB | ~80 MB |
| **Caddy 2 Reverse Proxy (Native Binary)** | ~20 MB | ~60 MB |
| **AffinMail API (Rust, on loopback)** | ~30 MB | ~100 MB |
| **React Webmail SPA** | 0 MB (Served statically by Caddy) | 0 MB |
| **OS & Kernel Page Cache** | ~160 MB | Remaining RAM for disk cache |
| **Total Stack Footprint** | **~320 MB (Runs comfortably on 1GB VPS!)** | **~ 1.2 GB** |

---

## 2. Native Bare-Metal Systemd Architecture (Zero Docker)

AffinMail runs as isolated, native Linux services managed directly by `systemd`. This eliminates Docker bridge networking latency, removes container daemon overhead, and avoids kernel cgroup or podman-docker conflicts on AlmaLinux/Rocky Linux.

### 2.1 Systemd Services Blueprint

#### 1. AffinMail API Service: `/etc/systemd/system/affinmail-api.service`
```ini
[Unit]
Description=AffinMail Rust backend (API)
After=network.target postgresql.service
Wants=postgresql.service

[Service]
Type=simple
User=muse
WorkingDirectory=/var/www/affinmail
EnvironmentFile=/etc/affinmail/backend.env
ExecStart=/var/www/affinmail/target/release/affinmail-server
Restart=on-failure
RestartSec=3
ProtectSystem=full
ReadWritePaths=/var/www/affinmail

[Install]
WantedBy=multi-user.target
```

> **Note:** The live `affinmail-api.service` unit at `/etc/systemd/system/affinmail-api.service` is the authoritative reference; the repo copy in `deploy/systemd/affinmail-api.service` is kept byte-identical to it. There is no running `stalwart.service` on this host; the mail core is Postfix + Dovecot + Rspamd (see `/usr/lib/systemd/system/postfix.service`, `/usr/lib/systemd/system/dovecot.service`, `rspamd.service`).

#### 2. Web Server & Reverse Proxy: Caddy (NO affinmail-caddy.service)
> **There is deliberately no `affinmail-caddy.service`.** The AffinMail vhosts (`affinmail.hostaffin.com` on ports 443, 2083, 2087) are served by the existing `caddy.service` (`/etc/caddy/Caddyfile`, live content verified via pattern grep). A standalone Caddy service would fight it for the same ports. See `deploy/README.md`.

#### 3. Complete Stack — Service Map (no single target unit)
The live host does not use an `affinmail.target` unit. Each service is independently enabled and started via its own systemd unit:

| Service | Unit name | Role |
| :--- | :--- | :--- |
| **Postfix** | `postfix.service` | MTA (SMTP 25/465/587) |
| **Dovecot** | `dovecot.service` | IMAP/POP3 (993/143) |
| **Rspamd** | `rspamd.service` | Spam filter / milter / DKIM signing |
| **PostgreSQL** | `postgresql@18-main.service` | Primary database |
| **Redis** | `redis-server.service` | Cache / rate limiting / session state |
| **Caddy** | `caddy.service` | Reverse proxy (ports 80/443/2083/2087) |
| **AffinMail API** | `affinmail-api.service` | Rust backend on 127.0.0.1:8090 |

`deploy/systemd/affinmail.target` exists in the repo as a template but is not installed on this host.

---

## 3. Dual-Port Network & Reverse Proxy Architecture

AffinMail uses Caddy 2 as a native edge reverse proxy with dual-port segregation:
- **Port 2087:** Admin Control Panel (API-automatable cluster admin and management REST API).
- **Port 2083 / 443:** User Panel / Webmail SPA (MCP-automatable, RFC 8620 JMAP daemon, and real-time WebSockets).

### 3.1 Network Port Allocation Matrix

| Port | Protocol | Purpose | Access Control |
| :--- | :--- | :--- | :--- |
| **2087/tcp** | HTTPS / HTTP/3 | Cluster Admin Panel & REST API (API Automatable) | Public (Password / 2FA / Hostaffin SSO) |
| **2083/tcp** | HTTPS / HTTP/3 | User Panel Webmail & JMAP / WebSockets (MCP Automatable) | Public (Client Authentication) |
| **443/tcp** | HTTPS / HTTP/3 | Client Webmail & JMAP fallback | Public (Client Authentication) |
| **80/tcp** | HTTP | ACME HTTP-01 Challenges & HTTPS redirect | Public |
| **25/tcp** | SMTP (Plain / STARTTLS) | Inbound Mail Receiving & Direct Egress | Public MX |
| **465/tcp** | SMTPS (Implicit TLS) | Secure Mail Client Submission | Authenticated Users |
| **587/tcp** | Submission (STARTTLS) | Modern Mail Client Submission | Authenticated Users |
| **993/tcp** | IMAPS (Implicit TLS) | IMAP4rev2 Mailbox Synchronization | Authenticated Users |
| **143/tcp** | IMAP (STARTTLS) | Mailbox Synchronization | Authenticated Users |
| **5432/tcp**| PostgreSQL | Database Engine | **Loopback (127.0.0.1) Only** |
| **6379/tcp**| Redis | Cache & Rate Limiting | **Loopback (127.0.0.1) Only** |
| **8090/tcp**| HTTP | AffinMail API / JMAP internal listener | **Loopback (127.0.0.1) Only** |
| **11332-11334/tcp**| Rspamd | Spam filter / milter / controller | **Loopback (127.0.0.1) Only** |

---

## 4. Automated Backup & Disaster Recovery Playbook

### 4.1 Native Daily Backup Script
```bash
#!/usr/bin/env bash
set -euo pipefail

BACKUP_DIR="/var/www/affinmail/backups"
TIMESTAMP=$(date +%Y%m%d-%H%M%S)
mkdir -p "$BACKUP_DIR"

# 1. Native PostgreSQL Dump
echo "[Backup] Dumping PostgreSQL database..."
sudo -u postgres pg_dump affinmail | gzip > "${BACKUP_DIR}/affinmail-${TIMESTAMP}.sql.gz"

# 2. Configuration Snapshot
echo "[Backup] Archiving configurations..."
tar -czf "${BACKUP_DIR}/affinmail-config-${TIMESTAMP}.tar.gz" \
  -C /var/www/affinmail deploy

# 3. Retention Cleanup (Keep last 14 days)
find "$BACKUP_DIR" -type f -name 'affinmail-*' -mtime +14 -delete
echo "[Backup] Snapshot complete: ${TIMESTAMP}"
```

### 4.2 Disaster Restoration Runbook
```bash
# 1. Stop mail services
systemctl stop postfix dovecot rspamd caddy affinmail-api

# 2. Restore PostgreSQL dump
gunzip < /var/www/affinmail/backups/affinmail-20261123-000000.sql.gz | sudo -u postgres psql -d affinmail

# 3. Restart all services
systemctl start postfix dovecot rspamd caddy affinmail-api
```
