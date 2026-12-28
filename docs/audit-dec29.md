# AffinMail Security / Polish Audit — 2026-12-29

## Executed fixes (commits)

| Commit | Scope | What was fixed |
|--------|-------|----------------|
| `be04e43` | JMAP brute-force throttle | Added `login_guard` throttle on `/jmap/session` (webmail mailbox login) by IP+email; added unit tests (`jmap_throttle_key`, `client_ip`, lockout). |
| `9c7071f` | Client list IDOR | Added domain-scope enforcement in `/api/v1/client/domains/:domain/mailboxes` and `/api/v1/client/domains/:domain/aliases` — callers with a domain session may only list their own domain; admin/affkey sessions pass through unchanged. Added domain-name normalization (trim trailing dot, lowercase) and `valid_domain_name` guard. |
| `a3a264b` | Import endpoint rate limiting | Added `login_guard` throttle on `/api/v1/import/{mbox,eml}` by IP+target-email, reusing the same rate-limit store as panel/login endpoints. Returns 429 on lockout. |

## Documented-only (not fixable without real backend)

| Path | Issue | Reason |
|------|-------|--------|
| `server/src/state.rs:160-204` | In-memory `acct_demo` account + `dom_1` with DKIM "demo" keys | Static prototype defaults when no DB configured. DKIM keys explicitly marked "Demo". Not served to external callers unless their session maps to `dom_1`. Documented in code comments. |
| `server/src/routes/client.rs:client_dashboard` | `security_score_pct: 100`, `dns_verified: true` always | In-memory state cannot compute real scores. Already annotated: "emails_sent_today/emails_received_today require JMAP stats not available in in-memory state". |
| `server/src/routes/security.rs:210` | DKIM placeholder mirror note | "PostgreSQL domains.dkim_* columns hold DEMO/placeholder keys — Stalwart (above) is the live signing source". Honest comment, not a fake response. |

## Blocked / low priority (no action taken)

| Item | Blocked by |
|------|------------|
| Webmail a11y/UX polish (focus-visible, aria labels on icon buttons, 390px overflow CSS) | Already addressed by prior commits (d51d746, 6bd20b5): focus-trap/Escape for dialogs, focus-visible base styles in `index.css`, 390px table hardening, icon buttons with visible text/aria-labels. Remaining missing `aria-label`s are on buttons with inner text content (accessible name from children). |
| Input validation sweep of remaining endpoints | Covered by prior night fixes (control-char rejection in IMAP search, folder validation, IDOR on list endpoints). Remaining gaps are edge cases in home-grown email validators. |
| Import endpoint rate limiting edge cases (e.g. IP spoofing) | Deferred; current throttle uses same IP-extraction logic as panel endpoints. |

## Test results

- `cargo test -p affinmail-server --lib`: **82 passed**, **1 failed** (pre-existing `vault_decrypt_php_vector` — env-dependent, needs `VAULT_KEY` from `api/.env`; left as noted).
- New test coverage: 4 unit tests added in `jmap.rs` (`jmap_throttle_key`, `client_ip` preference/fallback, throttle lockout mirroring login_guard semantics).

## Deploy note

**No services restarted, no builds into dist, no behaviour changed beyond committed source.** All fixes are source-level; deployment is Lily/Rabbi's step.

## Next steps (for following session)

- Verify the three commits are pushed and reviewed.
- If real VAULT_KEY becomes available, the `vault_decrypt_php_vector` test can be re-enabled.
- Continue audit slices 3‑5 in subsequent sessions if desired.