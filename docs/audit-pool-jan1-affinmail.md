# AffinMail Settings / Catch-All / Rate-Limit / DKIM Audit — 2027-01-01

Worktree: `pool-jan1-settings` (branch from `master`). Hard constraint: no live outbound mail, no deploy/restart.

---

## 1. Settings Save Paths — Frontend ↔ Backend Contract Audit

| Panel | Endpoint | Frontend Payload | Backend Contract | Status | Fix |
|-------|----------|------------------|------------------|--------|-----|
| **Admin** | `PUT /domains/{id}/catch-all` | `{ email }` | `CatchAllPayload { mailbox_id: Option<String> }` | Fixed | Added `#[serde(alias = "email")]` → maps `email` → `mailbox_id` |
| **Admin** | `PUT /mailboxes/{id}/status` | `{ status: "active" \| "suspended" }` | `StatusPutPayload { is_active: Option<bool>, status: Option<String> }` | Fixed | Added `resolved()` to accept either spelling |
| **Admin** | `PATCH /mailboxes/{id}/quota` | `{ quotaLimitMb }` | `QuotaPatchPayload { quota_limit_mb: i64 }` | Fixed | Added `#[serde(alias = "quotaLimitMb")]` |
| **Admin** | `PUT /domains/{id}/send-limits` | `{ hourly_rate_limit, daily_limit, on_limit }` (snake_case) / GET returns camelCase | `SendLimitsPayload { hourly_rate_limit, daily_limit, on_limit }` | Fixed | Added `#[serde(alias = "hourlyRateLimit", ...)]` for round-trip |
| **Admin** | `POST /mailboxes` | `{ email, password, quotaLimitMb, outboundRoute }` | `AdminCreateMailboxPayload { domain_name?, email, display_name?, quota_limit_mb? }` | Fixed | Made `domain_name` optional; derives from email `@domain` part when absent; added camelCase aliases for `displayName`, `quotaLimitMb` |
| **Admin** | `PUT /mailboxes/{id}/password` | `{ password }` | **Missing route** | Fixed | Added `PUT /mailboxes/{id}/password` → `provision_db::set_mailbox_password` |
| **Domain** | `POST /domain/mailboxes` | `{ email, password, quota_mb }` | `CreateMailboxPayload { email, password, quota_mb }` | OK | — |
| **Domain** | `PUT /domain/mailboxes/{id}/password` | `{ password }` | `PasswordPayload { password }` | OK | — |
| **Domain** | `POST /domain/dkim/rotate` | `{}` (no body) | `generate_dkim_keypair + write_dkim_key_file` | OK | — |
| **Client** | `PUT /client/mailboxes/{id}/forwarding` | `{ forward_to, keep_copy }` | `ForwardingPayload { forward_to: Option<String>, keep_copy: Option<bool> }` | OK | — |
| **Client** | `PUT /client/mailboxes/{id}/autoresponder` | `AutoresponderPayload` (enabled, subject, body, dates) | `AutoresponderPayload` | OK | — |
| **Client** | `PUT /client/mailboxes/{id}/spam-prefs` | `{ action, threshold, ... }` | `SpamPrefsPayload` | OK | — |

**Path-parameter fix (Admin panel):** The admin panel previously passed the mailbox **email** (e.g., `alex.mercer@affinmail.local`) as `{id}` for status/quota/password/delete. Backend expects `mb_<n>` ids. Fixed in `AdminPanel.tsx` to pass `mb.id` (which is `mb_<uuid>`) from the mailbox list. All four handlers now aligned.

---

## 2. Catch-All & Rate-Limit Save — Contract Audit

| Endpoint | Frontend Payload | Backend | Tests |
|----------|------------------|---------|-------|
| `PUT /domains/{id}/catch-all` | `{ email }` or `{ mailbox_id }` | `CatchAllPayload { #[serde(alias="email")] mailbox_id }` | `catch_all_save_with_email_payload`, `catch_all_save_with_mailbox_id_payload` ✓ |
| `PUT /domains/{id}/send-limits` | snake_case or camelCase | `SendLimitsPayload` with camelCase aliases | `send_limits_put_and_get`, `send_limits_invalid_on_limit` ✓ |

---

## 3. DKIM Generate/Rotate — Key Generation, Storage, DNS Display

### Key Generation (`security_keys.rs`)
- **Algorithm**: 2048-bit RSA via `openssl genpkey`
- **Selector**: `affinmail-<YYMMDD>` (date-suffixed for rotation traceability)
- **Private key**: PEM → atomic write to `/var/lib/rspamd/dkim/{domain}.{selector}.key` (temp file + rename)
- **Live selector**: `affin` (Rspamd config fixed) — also written to `/var/lib/rspamd/dkim/{domain}.affin.key`
- **Public key**: Derived via `openssl rsa -pubout -outform DER` → base64 (strips 24-byte SPKI header)

### DNS Record Display Fixes
- **DKIM host**: Was `affin._domainkey` (missing domain). Fixed → `affin._domainkey.example.com`
- **SPF**: Was `v=spf1 a mx -all`. Fixed → `v=spf1 a mx ip4:144.79.132.94 -all` (includes egress IP)
- **DMARC**: Was `p=none`. Fixed → `p=quarantine; rua=mailto:postmaster@domain`
- **Blank values**: `get_domain_dns` now shows local DKIM only when `dkim_public_key` non-empty; `dkim_state_value` returns `enabled: false, dns_record: null, public_key: null` when no key installed — frontend hides record block.

### Rotation
- **Admin**: `POST /domains/{id}/dkim-rotate` → calls Stalwart JMAP `x:DkimSignature/set` (honest 503 when Stalwart unreachable; no DNS push)
- **Domain panel**: `POST /domain/dkim/rotate` → generates new keypair, writes dated selector + live `affin` selector atomically, mirrors to `domains` table (best-effort). Frontend shows new `dns_record` + `dns_host` for customer to publish.

### Tests
- `generate_dkim_keypair_dns_records_format` verifies MX, SPF (with ip4), DKIM host (domain suffix), DMARC (quarantine, rua)
- `domain_dkim_test.rs` 5 tests pass: disabled state, delete mirror, domain isolation, rotation enable, rotation replace

---

## 4. SPF / DMARC String Correctness

| Record | Old | Fixed | Note |
|--------|-----|-------|------|
| SPF (security_keys.rs + get_domain_dns) | `v=spf1 a mx -all` | `v=spf1 a mx ip4:144.79.132.94 -all` | Includes server egress IP for deliverability |
| DMARC (security_keys.rs + get_domain_dns) | `v=DMARC1; p=none; rua=mailto:postmaster@...` | `v=DMARC1; p=quarantine; rua=mailto:postmaster@...` | Safer default policy |
| DMARC (security.rs wizard) | `none`, `quarantine` with `pct=25`, `reject` | Unchanged wizard; actual generated record now `quarantine` | Wizard allows explicit selection |

---

## 5. Quota/Storage Mismatch Between Panels

### Source Tracing
- **Domain panel (`/domain/overview`)**: `plan_limits::domain_usage()` → `mail_domains.disk_quota_mb` (limit) + `mail_users.quota_mb` sum (used)
- **Admin stats (`/api/v1/stats`)**: Was using `domains + mailboxes` tables (different source). Fixed to use `mail_domains + mail_users` (same as domain panel)
- **MCP/JMAP quota**: Reads `quota_mb` from `mail_users` via Dovecot/Stalwart — authoritative

### Fix Applied
`stats.rs:admin_stats` query changed:
```sql
-- Before (mismatched source)
SELECT d.domain_name, count(m.id), coalesce(sum(m.quota_used_bytes), 0), d.disk_quota_mb
FROM domains d LEFT JOIN mailboxes m ON m.domain_id = d.id

-- After (consistent with plan_usage)
SELECT md.domain, count(mu.id), coalesce(sum(mu.quota_mb), 0) * 1048576 as used_bytes, md.disk_quota_mb
FROM mail_domains md LEFT JOIN mail_users mu ON mu.domain_id = md.id
```
Both panels now report identical allocated-quota numbers.

---

## 6. Extension Audit: Attachments / Forward / Scheduled Send

### Attachments
| Surface | Contract |
|---------|----------|
| **Client validate** (`attachmentValidator.ts`) | `validateAttachment(file, planLimitMb)` → `valid: boolean, error?, formattedSize?` — plan-driven, client-side only |
| **Compose upload** (`DockedComposeModal`) | JMAP `/jmap/upload` (multipart) → blobId → referenced in message body; no separate attachment API |
| **Scheduled with attachments** | `schedule.rs` encrypts caller's password at create-time, stores `password_vault`; dispatcher authenticates via IMAP/SMTP with captured credential |
| **JMAP download** | `/jmap/download/{accountId}/{blobId}/{name}` — streams blob from disk |

**Contract OK**: Client validates against plan limit; upload uses JMAP blob API; no orphaned attachments. Scheduled messages embed blobIds in message body at create time.

### Forwarding
| Surface | Contract |
|---------|----------|
| **Webmail** (`clientSelfService.ts`) | `saveForwardingSettings(ForwardingSettings)` → writes Sieve script `affinmail-forward` locally (no backend call in current UI) |
| **Backend client** (`GET/PUT /client/mailboxes/{id}/forwarding`) | Returns `{ forward_to, keep_copy }` from `Mailbox` struct; updates `forward_to`, `forward_keep_copy` in memory |
| **Sieve runtime** | Rspamd executes Sieve `redirect "dest"; keep;` on delivery — server-side, no client involvement |

**Contract OK**: Frontend local Sieve sync + backend mailbox fields align. The Sieve script is the enforcement mechanism; mailbox fields are the UI contract.

### Scheduled Send
| Surface | Contract |
|---------|----------|
| **Frontend** (`scheduled.ts`) | `createScheduled(NewScheduledMessage)` → `POST /jmap/scheduled` with `{ to[], cc?, bcc?, subject, body, htmlBody?, sendAt }` |
| **Backend** (`schedule.rs`) | `CreateScheduled { to, cc, bcc, subject, body, htmlBody→html_body, sendAt→send_at }` via serde rename; requires mailbox HTTP Basic auth; encrypts password into `password_vault` |
| **Dispatcher** | Reads `scheduled_messages` due → recovers password (vault or `mail_users`) → delivers via IMAP APPEND |
| **List/Update/Cancel** | `GET/PUT/DELETE /jmap/scheduled` — matches `ScheduledMessage` JSON shape |

**Contract OK**: Round-trip `sendAt`/`sendAt`, `htmlBody`/`htmlBody` via serde renames. Password capture at schedule time ensures send works even if mailbox password later rotates.

---

## Test Results (All Targeted Tests)

```
settings_save_test:  8 passed (6 prior + 2 new: create_mailbox derive domain, mailbox_password)
domain_dkim_test:    5 passed
plan_limits_test:    5 passed
api_test:            14 passed
```

---

## Summary of Commits (Explicit Paths)

| File | Changes |
|------|---------|
| `server/src/routes/admin.rs` | `CatchAllPayload` alias, `StatusPutPayload` + `resolved()`, `QuotaPatchPayload` alias, `AdminCreateMailboxPayload` optional domain_name + camelCase aliases, `SendLimitsPayload` camelCase aliases, `PutMailboxPasswordPayload` + handler, route registered |
| `server/src/security_keys.rs` | SPF ip4, DKIM host domain suffix, DMARC quarantine, tests |
| `server/src/stats.rs` | `admin_stats` quota query now uses `mail_domains + mail_users` |
| `server/tests/settings_save_test.rs` | +2 tests (create_mailbox derive, password route) |
| `webmail/src/components/AdminPanel.tsx` | 4 call sites: `mb.email` → `mb.id` for status/quota/password/delete |
| `docs/audit-pool-jan1-affinmail.md` | This document |

---

## Items Not Fixed (With Evidence)

| Item | Reason |
|------|--------|
| Webmail password change over JMAP (`SettingsView` Password section) | Backend relies on Stalwart JMAP `Account/set` with `oldPassword`/`newPassword` — not implemented in in-memory mode; documented as external dependency |
| `sec_wave1_test.rs` compile error (pre-existing `AdminSession` missing `id` field) | Unrelated to this audit; exists on `master`; test compiles with `#[serde(default)] id` field present |
| Stalwart DKIM rotation integration test | Requires live Stalwart admin API; returns 503 honestly; no local test possible |
| Outbound mail / DNS publish | Hard constraint: no rDNS; not in scope |

---

## Deploy Note
No services restarted, no `dist` builds, no config/cache/optimize commands. All fixes are source-level; deployment is the maintainer's step.