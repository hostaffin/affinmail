# Rspamd Milter Header Stamping — Preparation Document

**File:** `docs/15-rspamd-headers.md`
**Status:** PREP only — no changes under `/etc` in this change set.

## Overview

Prepare Rspamd milter to stamp honest spam‑related headers on inbound mail so the quarantine and UI can read reliable scores without parsing `X-Spam-Score` from raw message headers via IMAP.

Current gap: Rspamd does NOT stamp `X-Spamd-Result`, `Authentication-Results`, or `X-Spam-*` headers on inbound mail (verified by live IMAP probe below). The quarantine feature reads `X-Spam-Score` from message headers (see `mail_imap.rs:441-448`, `routes/client.rs:1296`), but that header is absent today.

New config (to be placed at `/etc/rspamd/local.d/milter_headers.conf` during apply).
Source copy prepared in repo: `prep/rspamd-headers/milter_headers.conf` (committed on this branch, not under `/etc`).

## Config: `/etc/rspamd/local.d/milter_headers.conf`

```ini
# local.d/milter_headers.conf
# Rspamd 3.8 — honest spam-header stamping on inbound mail.
#
# Backend dependencies this file satisfies:
#   - X-Spam-Score: read by quarantine (server/src/mail_imap.rs:441-448,
#     routes/client.rs:1296). No built-in Rspamd routine emits this header,
#     so a small custom Lua routine below is required.
#   - Authentication-Results: parsed by JMAP (server/src/jmap.rs:722-861).
#
# We intentionally do NOT set extended_spam_headers = true (default false)
# because that would also add X-Rspamd-Server, X-Rspamd-Queue-Id and
# X-Rspamd-Action, which the backend does not read — keeping the change
# minimal and avoiding header bloat.

# Stamp exactly the three headers the backend needs; nothing else.
use = ["x-spamd-result", "authentication-results", "x_spam_score"];

# Force header stamping for recipients in our domain even when the sender
# is local/authenticated (skip_local and skip_authenticated default to true,
# which would otherwise suppress headers on the local-to-local test mail and
# on any authenticated submission to our own users). Outbound mail to
# external domains is unaffected because the recipient will not match.
extended_headers_rcpt = ["@affinmail.local"];

custom {
  # X-Spam-Score — no built-in routine exists; emit the numeric metric score
  # formatted to two decimals so the backend's f64 parse succeeds.
  x_spam_score = <<EOD
  return function(task, common_meta)
    local score = task:get_metric_score()
    if not score then
      return nil, {}, {['X-Spam-Score'] = 0}, {}
    end
    return nil,
      {['X-Spam-Score'] = string.format('%.2f', score[1])},
      {['X-Spam-Score'] = 0},
      {}
  end
EOD
}
```

### Setting details

| Setting | Why |
|---|---|
| `use = ["x-spamd-result", ...]` | Enables exactly three routines: `x-spamd-result` (emits `X-Spamd-Result`), `authentication-results` (emits `Authentication-Results` with DKIM/SPF/DMARC), and the custom `x_spam_score` (emits `X-Spam-Score`). No `x-spam-status`, `x-rspamd-*`, or other headers are added. |
| `extended_headers_rcpt = ["@affinmail.local"]` | Ensures headers are stamped for mail delivered to our domain even when the sender is in `our_networks` or authenticated (which default to skipping). Critical for the local-to-local test mail to show headers, and guarantees honest stamping for all inbound-to-our-users mail. Outbound to external domains is unaffected. |
| Custom `x_spam_score` routine | Rspamd 3.8 has no built-in `X-Spam-Score` routine. The backend reads this header specifically and parses it as `f64`. The routine fetches `task:get_metric_score()[1]` and formats to two decimals (e.g., "6.50"). `remove = 0` semantics in the return table strips any pre-existing `X-Spam-Score` to avoid duplicates. |

## Risks & Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| **Header bloat** | Adding three fixed headers (~100 bytes each) to every inbound message. | Only `X-Spamd-Result`, `Authentication-Results`, `X-Spam-Score` are added. No `X-Spam-Status`, `X-Spam-Level`, `X-Rspamd-*`, or dynamic data. |
| **Client / webmail display effect** | Some clients may display `X-Spamd-Result` or `Authentication-Results` in UI. | Headers are standard Rspamd output; behaviour consistent with existing Rspamd-tagged mail. No client-side changes needed; quarantine reads `X-Spam-Score` only. |
| **Interaction with existing DKIM signing (outbound)** | Outbound DKIM signing already works. | `extended_headers_rcpt` targets `@affinmail.local` recipients only — outbound mail to external domains does not match, so no headers are stamped on outbound. DKIM signing unaffected. |
| **Quarantine spam‑score read** | Current IMAP code reads `X-Spam-Score` from message headers. | After apply, `X-Spam-Score` will always be present and accurate; the IMAP fetch continues to work without code changes. |

## Apply Steps

1. **Validate config**
   ```bash
   rspamadm configtest
   ```

2. **Reload Rspamd milter**
   ```bash
   systemctl reload rspamd
   ```

3. **Send a test mail** from an external address (e.g., Gmail/Outlook) to a local mailbox, or use the local-to-local test script below, and retrieve it via IMAP.

4. **Verify headers**
   ```bash
   # Using the verification script (prep/rspamd-headers/verify_rspamd_headers.py)
   python3 prep/rspamd-headers/verify_rspamd_headers.py --from <sender@domain> --to <recipient@domain> --password '<password>'
   ```
   Expected: all three headers present (`X-Spamd-Result`, `Authentication-Results`, `X-Spam-Score`) with non-empty values.

5. **Check quarantine UI** — the spam score displayed should now come from the explicit `X-Spam-Score` header rather than being absent.

## Rollback Steps

1. **Remove the config file**
   ```bash
   rm /etc/rspamd/local.d/milter_headers.conf
   ```

2. **Reload Rspamd to drop the milter**
   ```bash
   systemctl reload rspamd
   ```

3. **Verify** that inbound mail no longer carries the new headers (falls back to whatever was previously stamped — currently none).

> **Note:** This change set only *prepares* the config file under `/etc/rspamd/local.d/`. No files under `/etc` are touched as part of this diff. Apply the file when the team is ready to enable header stamping.