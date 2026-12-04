# AffinMail: Complete 7-Layer Technical Architecture Specification

---

## 1. System Overview & Architecture Philosophy

AffinMail is engineered with a strict 7-layer decoupled architecture. Each layer maintains single-responsibility boundaries, enabling independent scaling, rapid debugging, zero-downtime maintenance, and strict security segmentation.

```mermaid
flowchart TD
    subgraph L1["Layer 1: Network Ingress & Edge Proxy"]
        DNS["External DNS (MX, SPF, DKIM, DMARC)"]
        Caddy["Caddy 2 Reverse Proxy (Auto TLS / HTTP/3)"]
        Firewall["Firewall (Ports: 25, 465, 587, 993, 143, 443)"]
    end

    subgraph L2["Layer 2: Core Mail & Security Engine"]
        SMTP_In["Inbound SMTP (Port 25 + STARTTLS)"]
        SMTP_Sub["Submission Daemon (Ports 465 / 587)"]
        IMAP["IMAP4rev2 / POP3 Daemons (Ports 993 / 143)"]
        Spam["Spam Filter: Rspamd (milter 127.0.0.1:11332)"]
        SecEngine["Security Engine: SPF + DKIM + DMARC via Rspamd"]
        SieveEngine["Sieve Filter & Vacation (Dovecot ManageSieve)"]
    end

    subgraph L3["Layer 3: Outbound Delivery & SmartHost Relay Layer"]
        Router["Postfix Outbound Router + SmartHost Routing (affinmail-api)"]
        RateLimiter["Redis Leaky-Bucket Rate Limiter (Per-mailbox limit)"]
        DirectOut["Direct Outbound Delivery (Port 25 + TLS 1.3)"]
        RelayOut["SmartHost Relay (Amazon SES / SendGrid / Custom Relay)"]
    end

    subgraph L4["Layer 4: Enterprise Persistence & Storage Tier"]
        PG["PostgreSQL 16 (Accounts, Sieve, GIN Full-Text Index)"]
        Redis["Redis 7 (Rate Limits, Transient Sessions, Connection Pools)"]
        BlobStore["NVMe SSD / S3 / Hetzner Storage Box (Raw .eml & Attachments)"]
    end

    subgraph L5["Layer 5: JMAP & Management API Tier"]
        JMAP["JMAP Server (RFC 8620 Core / RFC 8621 Mail JSON over HTTP)"]
        WS["WebSocket Gateway (Real-Time Inbound Event Streaming)"]
        AdminREST["Hostaffin Admin REST API (Domains, Mailboxes, Quotas, SSO)"]
    end

    subgraph L6["Layer 6: AffinMail Webmail Client (React + DaisyUI)"]
        ReactApp["React 19 SPA (Vite / Next.js)"]
        DaisyUI["DaisyUI 5 + Tailwind CSS v4 (Strict Light & Dark Themes)"]
        TipTap["TipTap WYSIWYG Editor (Docked Compose, Image Paste, Drag & Drop)"]
        QueryCache["TanStack Query (Optimistic UI & Cache Management)"]
    end

    subgraph L7["Layer 7: Hostaffin Billing Platform Integration"]
        Driver["AffinMail Server Module (20 WHMCS Standard Lifecycle Methods)"]
        SSOEngine["1-Click SSO JWT Token Handshake"]
        DNSWidget["Client Area Interactive DNS Copy Widget"]
    end

    %% Wiring
    DNS --> Firewall --> Caddy
    Firewall --> SMTP_In & SMTP_Sub & IMAP_Daemon
    Caddy -->|/jmap, /api, /ws| L5
    Caddy -->|Webmail Route| L6

    SMTP_In --> SpamDefense --> SecEngine --> SieveEngine --> L4
    SMTP_Sub --> RateLimiter --> Router
    Router -->|Corporate Mail| DirectOut
    Router -->|Bulk / Newsletter| RelayOut

    L2 <--> L4
    L5 <--> L4
    L6 <-->|JMAP JSON & WebSockets| L5
    L7 -->|REST API Provisioning| AdminREST
```

---

## 2. Deep Layer-by-Layer Breakdown

### Layer 1: Network Ingress & Edge Proxy
 * **Caddy 2 Reverse Proxy (live Caddyfile at /etc/caddy/Caddyfile):**
   * Serves `affinmail.hostaffin.com` on `:443`, `:2087` (admin panel) and `:2083` (user panel/domain panel).
   * Terminates HTTP/2 for webmail, panel and API traffic.
   * Routes `/api/*` and `/jmap*` to the affinmail-api Rust backend on `127.0.0.1:8090`.
   * Serves the pre-compiled Webmail SPA from `/var/www/affinmail/webmail/dist` and the domain panel from `/var/www/affinmail/webmail/domain-panel`.
   * TLS is provisioned via Caddy internal certs (`tls internal`); no external ACME/LetsEncrypt provider is bound on this host.
 * **Linux Netfilter / UFW Firewall:**
   * Exposes required mail ports:
     * `25/tcp`: Inbound SMTP MX (Postfix, DNSBL filtered via Rspamd milter).
     * `465/tcp`: Implicit TLS SMTP submission (Postfix submissions service).
     * `587/tcp`: STARTTLS SMTP submission (Postfix submission service).
     * `993/tcp`: Implicit TLS IMAP4rev2 (Dovecot).
     * `143/tcp`: STARTTLS IMAP (Dovecot).
     * `80/tcp`, `443/tcp`, `2083/tcp`, `2087/tcp`: HTTP/HTTPS for Webmail, Admin & User panels (Caddy).
   * Enforces fail2ban rate drops on repeated bad auth attempts.

### Layer 2: Core Mail & Security Engine (Postfix + Dovecot + Rspamd)
* **Postfix 3.10.6** (MTA): Handles inbound SMTP (Port 25), submission (Ports 587/465), and outbound routing. Runs as native systemd service `postfix.service`.
* **Dovecot 2.4.2** (IMAP/POP3): Provides IMAP4rev2 (Port 993), IMAP STARTTLS (Port 143), POP3/POP3S. Runs as `dovecot.service`. ManageSieve on Port 4190 is not currently enabled.
* **Rspamd** (Spam Filter / Milter): Runs on loopback ports 11332 (milter), 11333, 11334. Connected to Postfix via `smtpd_milters = inet:127.0.0.1:11332`. Provides Spamhaus DNSBL, Bayesian filtering, DKIM signing, and ARC sealing.
* **Protocol Engines:**
  * Inbound SMTP daemon (Postfix) listening on Port 25 with optional STARTTLS.
  * Authenticated submission (Postfix) on Ports 465 (implicit TLS) and 587 (STARTTLS) with Dovecot SASL.
  * IMAP4rev2 (Dovecot) on Ports 993 (implicit TLS) and 143 (STARTTLS).
  * CalDAV/CardDAV are not currently provided by the live stack.
* **Security & Spam Evaluation Pipeline:**
  * Inbound mail: Postfix -> Rspamd milter (Spamhaus DNSBL, Bayes) -> Dovecot LMTP delivery -> Sieve execution.
  * Outbound mail: Postfix -> Rspamd milter (DKIM signing, ARC) -> SmartHost routing via affinmail-api.

### Layer 3: Outbound Delivery & SmartHost Relay Layer
* **Outbound Router:** Postfix handles all outbound mail submission via Ports 25/587/465. SmartHost routing rules (direct vs SES/SendGrid/custom relay) are maintained by the affinmail-api backend (`/api/v1/domains/{domain}`, `outboundRoute` field: `direct`, `relay_ses`, `relay_sendgrid`, `relay_custom`) and applied at queue time.
* **Multi-IP & Dedicated IP:** Domain-to-IP assignment is tracked in PostgreSQL (`domains.assigned_ip_id`, `ip_pools` table) and exposed through `POST /api/v1/ippools/assign` (affinmail-api). Dedicated IP warm-up schedules (`ip_warmup_schedules` table) and RBL guard tables exist in schema but outbound egress IP rotation is not yet enforced in Postfix at runtime.
* **SmartHost Relay:** External relay hosts (Amazon SES, SendGrid, custom) are configurable per domain via the Admin API; no external relay host is currently configured on this host.
* **Leaky-Bucket Rate Limiter:** Tracks hourly sending frequency per mailbox in Redis (key `ratelimit:send:<mailbox_id>`); enforces per-mailbox caps via the affinmail-api rate-limit middleware (`429` on excess).

### Layer 4: Enterprise Persistence & Dynamic Storage Tier
 * **PostgreSQL 18 (18.6):**
   * Stores domains, mailboxes, aliases, routing configuration, Sieve scripts, message metadata, and full-text search indexes (GIN on `tsv_content`).
 * **Redis 8 (v8.0.5):**
   * In-memory cache for Leaky-Bucket counters, active WebSocket session tracking, transient sessions, and rate limit states.
 * **Blob Storage (Local):**
   * Raw email payloads and attachments are stored under `/var/www/affinmail/data/blobs` (content-addressable SHA-256 with two-level prefix sharding). S3/SFTP backends are specified in schema but not currently active on this host.

### Layer 5: JMAP & Management API Tier
* **JMAP (RFC 8620 Core & RFC 8621 Mail):**
  * Modern JSON-over-HTTP protocol replacing IMAP for web and mobile clients.
  * Allows batched requests, delta updates, and atomic multi-method invocations (`Email/get`, `Email/query`, `Email/set`, `Thread/get`).
* **WebSocket Gateway:**
  * Push notifications for inbound messages, folder changes, and unread count badges.
* **Admin REST API:**
  * Endpoints utilized by the Hostaffin billing driver for automated lifecycle provisioning, quota updates, DKIM key retrieval, and SSO token generation.

### Layer 6: AffinMail Webmail Client (React 19 + DaisyUI 5)
* Single-page application built on React 19, DaisyUI 5, and Tailwind CSS v4.
* Docked compose window supporting minimizing, multiple drafts, TipTap rich text, drag-and-drop attachments, and real-time client-side file-size guard.
* Gmail-standard hotkey engine (`c`, `j`, `k`, `e`, `#`, `s`, `r`, `a`, `/`).
* Optimistic UI updates powered by TanStack Query.

### Layer 7: Hostaffin Billing Platform Integration
* Custom server module located at `app/Modules/Servers/AffinMail/`.
* Implements 20 WHMCS standard lifecycle methods (`createAccount`, `suspendAccount`, `unsuspendAccount`, `terminateAccount`, `changePassword`, `changePackage`, `usageUpdate`, etc.).
* Generates 1-click single-use SSO tokens (JWT, 120s TTL) for passwordless Webmail entry.
* Injects an interactive DNS records table into the customer client area with 1-click copy buttons for MX, SPF, DKIM, and DMARC.

---

## 3. High-Level Data Flow Scenarios

### Inbound Mail Processing Flow
1. Remote MTA contacts AffinMail Port 25.
2. Inbound SMTP evaluates sender IP against Spamhaus DNSBL and IP reputation tables.
3. STARTTLS handshake negotiates TLS 1.3 encryption.
4. DKIM signatures, SPF records, and DMARC policies are evaluated and ARC headers added.
5. Sieve scripts execute user-defined routing (e.g. move to folder, forward, vacation reply).
6. Message body and attachments are stored in Blob Storage; metadata indexed in PostgreSQL.
7. WebSocket event dispatched to active Webmail sessions to display incoming email immediately.

### Outbound Mail Submission Flow
1. User clicks "Send" in Webmail (or submits via Port 465/587).
2. Client checks attachment size against plan limit before transmission.
3. Server verifies authenticated credentials and queries Redis Leaky-Bucket rate counter.
4. SmartHost routing rules check if sender domain/profile uses Direct Delivery or SmartHost Relay.
5. If direct: Mail is signed with domain DKIM key and dispatched to recipient MX.
6. If relay: Mail is wrapped, signed, and forwarded to Amazon SES / configured relay.
