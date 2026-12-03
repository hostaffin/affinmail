# REVIEW-mail-imap.md — Read-only deep review of the IMAP layer

Scope: `server/src/mail_imap.rs` (full) plus its call sites in `server/src/jmap.rs`.
No source files were modified.

Key context: IMAP crate is `imap 2.4.1` (`default-features = false, features = ["tls"]`), native-tls 0.2, target Dovecot on `127.0.0.1:993`. IMAP crate has no modified-UTF-7 decoding (grep found none in `imap 2.4.1/src`).

---

## HIGH

### H1. Connection leaked on every error path — sockets/blocking threads never closed on failure
**File:** `server/src/mail_imap.rs:107,129,157,178,203,219,234,248,255,273,284`

**Defect:** Every blocking function ends with `let _ = s.logout();` placed AFTER the fallible `?` operations. When `select`, `uid_search`, `uid_fetch`, `append`, etc. fail, the function returns early via `?` and `logout()` never runs. The `imap::Session`/TCP/TLS socket stays open.

**Scenario:** Repeated login failures, a temporarily-locked mailbox, or a select on a renamed/deleted folder leaves a socket open per request. Under load the spawn_blocking thread pool and file-descriptor limit exhaust, and subsequent IMAP/JMAP requests hang or fail with connection errors.

**Severity:** High — hangs / leaks connections / silently wrong data when connections accumulate.

---

### H2. `delete_b` expunges ALL \Deleted messages, not just the target UID
**File:** `server/src/mail_imap.rs:277-286` (expunge at line 283)

**Defect:** `delete_b` does `uid_store(uid, "+FLAGS (\Deleted)")` then `s.expunge()`. `Session::expunge()` removes every message with `\Deleted` flag in the mailbox (imap crate docs confirm). The crate offers `Session::uid_expunge(uid_set)` (line ~787) which only expunges listed UIDs that carry `\Deleted`. Code uses neither UIDPLUS nor `uid_expunge`.

**Scenario:** User A flags message M1 deleted in another client (phone) but doesn't expunge. User B deletes M2 via AffinMail (`delete_message` → `delete_b`). `expunge()` permanently removes M1 too. Data loss across clients. Triggered via `server/src/jmap.rs` `Email/set destroy` (`delete_message`, line ~701) and `EmailSubmission/set` (delete draft, line ~759).

**Severity:** High — irreversible data loss.

---

### H3. JMAP keyword patch reads the VALUE instead of the property NAME — read/unread/flagged updates silently no-op
**File:** `server/src/jmap.rs:622-641` (the `keywords/` patch branch inside `email_set`)

**Defect:** JMAP `Email/set` update patches are keyed `keywords/$seen`/`keywords/$draft` with boolean/null VALUES (`on ? true : null`, per webmail `jmap.ts:322`). The code does:
```rust
if let Some(flag_name) = v.as_str() {   // v is the VALUE (true / null), not "$seen"
    let imap_flag = match flag_name { ... }
    ...
    handled = true;   // inside the branch
}
```
Since `v` is `true`/`null`, `v.as_str()` is `None`; the flag is never stored. `handled` never becomes true, so the patch reports `unsupported update` / `notUpdated`. Even if reached, `let add = v.as_str().map(|s| s != "$draft").unwrap_or(true);` derives add/remove from the keyword identity, not the boolean — removal would be treated as add.

**Scenario:** Clicking "mark read" or "flag" in the webmail sends `{ "keywords/$seen": true }`; nothing changes on the IMAP server. Client shows success-ish or "unsupported update".

**Severity:** High — core flag mutation is broken.

---

### H4. JMAP `mailboxIds` patch misinterprets keys/values — move produces wrong folder / double-move
**File:** `server/src/jmap.rs:645-674`

**Defect:** A move patch is `{ "mailboxIds/<target>": true }` plus `{ "mailboxIds/<other>": null }` (webmail `moveTo`, `jmap.ts:328`). Code uses only the KEY (`rest = target_folder`) and treats both `true` (add) and `null` (remove) identically: for every key where `target_folder != folder` it fetches from source, appends to target_folder, and deletes source. Removal keys (`null`) therefore trigger spurious moves, and with multiple keys the message ends up in whichever key iterates last — not the requested target. The remove-intent is ignored.

**Scenario:** Move email to Sent (`mailboxIds/Sent: true`, `mailboxIds/Drafts: null`). Depending on map iteration order the draft is duplicated to Drafts or lost; never reliably only in Sent.

**Severity:** High — messages moved to wrong folder or duplicated/lost.

---

### H5. No TCP/TLS timeouts on the IMAP connection — a stalled Dovecot blocks forever
**File:** `server/src/mail_imap.rs:29-40` (`connect`, TCP connect at line 35)

**Defect:** `TcpStream::connect` (via `imap::connect`) and subsequent reads/writes have no `set_read_timeout`/`set_write_timeout` (no SO_RCVTIMEO/SO_SNDTIMEO), and `imap::connect` accepts no deadline. A non-responsive Dovecot (network partition, accept backlog full, TLS handshake stall) blocks the `spawn_blocking` thread indefinitely.

**Scenario:** Repeated requests against a wedged IMAP server exhaust the spawn_blocking pool; all subsequent IMAP-backed JMAP calls queue forever → effective server hang for mail operations.

**Severity:** High — hang under server/network failure.

---

## MEDIUM

### M1. Mailbox names not decoded from modified UTF-7; non-ASCII folders become mojibake IDs/names
**File:** `server/src/mail_imap.rs:94-96` (`list_folders_b`); also `list_messages_b:119`, `append_b:240`, `create_folder_b:253`

**Defect:** imap 2.4.1's `Name::name()` returns the raw server string (no UTF-7 decode found anywhere in crate source). IMAP mailbox names for non-ASCII folders are modified-UTF-7 (`&AOQ-...`). Those raw encoded strings are returned as JMAP mailbox id/name and fed back into `select`/`create`/`append` (which actually works server-side since server expects modified UTF-7, but display is broken).

**Scenario:** A folder named "Pësták" is listed as `&APs-tAK-...`; client shows garbage name and id; `role_for` won't recognize inbox/sent/etc. roles for such folders.

**Severity:** Medium — encoding/display corruption for international mailbox names.

### M2. `header_field` does not decode RFC 2047 encoded-words; `from_utf8_lossy` can mangle bodies
**File:** `server/src/mail_imap.rs:69-88`

**Defect:** Header values like `Subject: =?UTF-8?B?...?=` or `From: =?UTF-8?Q?...?=` are returned raw (encoded-words visible). `String::from_utf8_lossy` replaces invalid UTF-8 bytes rather than preserving 8-bit bodies correctly.

**Scenario:** `list_messages`/`Email/get` show subjects and From/To as `=?UTF-8?B?U29tZSBzdWJqZWN0Pw==?=` instead of decoded text.

**Severity:** Medium — non-ASCII headers unreadable.

### M3. `keywords_from_flags` drops `\Answered`, `\Deleted`, and custom keywords from JMAP response
**File:** `server/src/jmap.rs:421-438`

**Defect:** Only `\\Seen`, `\\Flagged`, `\\Draft` are mapped to JMAP `$seen`/`$flagged`/`$draft`. `\Answered` (→ `$answered`), custom keywords, and `\Deleted` state are omitted from the `keywords` object returned to the client.

**Scenario:** A message replied-to (marked `\Answered`) shows no `$answered` in JMAP `Email/get`.

**Severity:** Medium — flag mapping incomplete per the in-scope flag list (\Seen, \Flagged, \Answered, \Deleted, keywords).

### M4. SEARCH uses `TEXT` without `CHARSET UTF-8`; minimal escaping
**File:** `server/src/mail_imap.rs:194-195`

**Defect:** `format!("TEXT \"{esc}\"")` sends a bare quoted string. IMAP search non-ASCII requires `CHARSET UTF-8` prefix; without it the server may misinterpret multi-byte query bytes or fail. Escaping only backslash and quote.

**Scenario:** Searching for "résumé" returns zero results or a server error because bytes are not tagged as UTF-8.

**Severity:** Medium — non-ASCII search broken.

### M5. `quota_get` fetches up to 100k headers per folder to sum sizes — heavy, truncates large mailboxes
**File:** `server/src/jmap.rs:777-804` (`list_messages(..., 100000, 0)` at line 782)

**Defect:** For every folder it opens a connection and pulls headers of up to 100,000 messages just to sum `RFC822.SIZE`. Folders with >100k messages undercount quota; one request opens N connections and transfers megabytes of header data.

**Scenario:** Mailbox with 150k messages reports wrong (too low) used quota; high latency / memory per quota call.

**Severity:** Medium — incorrect quota edge case and resource exhaustion risk.

### M6. `append_b` swallows folder-creation failure and retries blindly
**File:** `server/src/mail_imap.rs:238-249`

**Defect:** If `append` fails for a non-folder reason (quota, lock, message too large), `s.create(folder)` runs (error ignored via `let _`) and `append` retries — masking the real error. If `create` itself fails, the second append also fails and the function returns that error, having never created the folder; logout skipped on that path (see H1).

**Scenario:** Append fails due to quota; function retries append after a no-op create, returns confusing "imap append" error instead of the quota cause.

**Severity:** Medium — misleading errors, lost connection on that path.

### M7. `Email/set create` infers new message UID as `max(uid_search(ALL))` — racy and wrong under concurrent delivery
**File:** `server/src/jmap.rs:592-596`

**Defect:** After `append_message`, it re-runs `search_basic(ALL)` and reports `id = folder:max(uids)`. A concurrently delivered message gets a higher UID, so the created draft reports the wrong id (client then 404s on `Email/get`).

**Scenario:** Two users append to the same folder nearly simultaneously; the second append's reported id points to the first message (or a third-party message), not the newly created one.

**Severity:** Medium — wrong message id returned to client.

---

## LOW

### L1. `uid_fetch(uid.to_string(), ...)` passes a bare number as the UID set
**File:** `server/src/mail_imap.rs:171` (`fetch_message_b`) and `228` (`fetch_flags_b`)

**Defect:** `uid_fetch` accepts a UID-set string; a bare `"123"` works with Dovecot but is not the canonical set syntax (`uid_fetch("UID 123", ...)` / `"123"` relies on server leniency).

**Scenario:** With a stricter IMAP server, single-message fetch by bare UID could be rejected. Dovecot accepts it, so currently works.

**Severity:** Low — portability/fragility only.

### L2. Email id `folder:uid` breaks if a folder name contains `:`
**File:** `server/src/jmap.rs:288-294` (`email_get`), `610-613` (`email_set`), `738-742` (`email_submission_set`)

**Defect:** `id.split_once(':')` splits on the first colon. IMAP mailbox names may contain `:`.

**Scenario:** A folder named `Inbox:2026` yields folder="Inbox", uid="2026" → fetch from wrong mailbox / notFound.

**Severity:** Low — rare folder naming.

### L3. No timeout / hang protection on SMTP either
**File:** `server/src/mail_imap.rs:362` (`TcpStream::connect` port 587)

**Defect:** Same absent read/write timeouts as H5 on the submission path.

**Severity:** Low — out of IMAP scope, same class as H5.

---

## CLEAN AREAS

- **UID vs sequence-number confusion:** None. All lookups/mutations use `uid_search`/`uid_fetch`/`uid_store`/`uid_expunge`-capable APIs; no `fetch`/`search` by sequence number or reliance on message sequence numbers after `select`. UIDs are consistent across `search` → `fetch` → `store`.
- **`\Seen` not set by reads:** All fetches use `BODY.PEEK[]` (`fetch_message_b:171`, `list_messages_b:140`), so listing/getting never flips read state.
- **Flag name mapping (`mail_imap.rs:54-67`):** Correctly maps `Seen/Answered/Flagged/Deleted/Draft/Recent` including `Custom`; the `Display` impl in the imap crate adds the leading `\`.
- **Empty mailbox:** `uid_search("ALL")`/`"UNSEEN"` return empty → `(0,0)` / `Vec::new()` handled gracefully (`folder_counts_b:207-221`, `list_messages_b:128-131`).
- **Expunged/missing message:** `fetch_message_b:173-177` and `fetch_flags_b:230-233` handle absent first fetch without panic ("message not found" / empty vec).
- **Folded headers:** `header_field` handles continuation lines starting with space/tab.
- **SMTP dot-stuffing & multiline replies:** Present and correct (`send_b:392-405`, `read_reply:321-340`).

---

## Summary of defects by severity

| Severity | Count | Files |
|----------|-------|-------|
| High | 5 | mail_imap.rs (H1 logout leak, H2 expunge-all, H5 timeouts); jmap.rs (H3 keyword value/name mix-up, H4 mailboxIds move misread) |
| Medium | 7 | mail_imap.rs (M1 UTF-7 names, M2 RFC2047 headers, M4 search charset, M6 append retry); jmap.rs (M3 keywords mapping, M5 quota scan, M7 racy create id) |
| Low | 3 | mail_imap.rs (L1 bare uid set, L3 SMTP timeouts); jmap.rs (L2 folder colon split) |

Recommendation priority: fix H2 (data loss), H3/H4 (broken JMAP mutations), H1/H5 (connection exhaustion/hang), then M1/M2/M3 (encoding/flags), then M5/M6/M7.
