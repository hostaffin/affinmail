#!/usr/bin/env python3
"""Verify Rspamd spam headers are stamped on inbound mail.

Sends a test message between two local mailboxes over SMTP, reads it back over
IMAP, and asserts the Rspamd headers the AffinMail backend relies on are
present. Credentials come from argv or env -- never hard-coded.

Exit 0 = all expected headers present; exit 1 = one or more missing.

Usage:
  python3 verify_rspamd_headers.py \
      --from prepfrom@affinmail.local \
      --to prepto@affinmail.local \
      --password 'TestPass123!' \
      [--imap-host 127.0.0.1] [--imap-port 143] \
      [--smtp-host 127.0.0.1] [--smtp-port 25] \
      [--timeout 30]

Env fallback (if flag omitted): IMAP_HOST, IMAP_PORT, SMTP_HOST, SMTP_PORT,
MAIL_PASSWORD.
"""
import argparse
import email
import imaplib
import os
import smtplib
import sys
import time
import uuid

# Headers AffinMail depends on. X-Spam-Score is read by quarantine
# (server/src/mail_imap.rs, routes/client.rs); Authentication-Results is parsed
# by JMAP (server/src/jmap.rs). X-Spamd-Result is the primary Rspamd stamp.
EXPECTED = ["X-Spamd-Result", "Authentication-Results", "X-Spam-Score"]


def get_arg(args, attr, env):
    val = getattr(args, attr)
    return val if val is not None else os.environ.get(env)


def send_mail(smtp_host, smtp_port, sender, recipient, subject):
    msg_id = f"<verify-{uuid.uuid4().hex[:12]}@rspamd-headers>"
    body = (
        f"From: {sender}\r\n"
        f"To: {recipient}\r\n"
        f"Subject: {subject}\r\n"
        f"Date: {email.utils.formatdate(localtime=True)}\r\n"
        f"Message-ID: {msg_id}\r\n"
        "\r\n"
        "rspamd header verification probe\r\n"
    )
    with smtplib.SMTP(smtp_host, int(smtp_port), timeout=20) as s:
        s.sendmail(sender, [recipient], body)
    return msg_id


def fetch_headers(imap_host, imap_port, user, password, subject):
    """Poll INBOX until a message with our subject shows up (or timeout)."""
    M = imaplib.IMAP4(imap_host, int(imap_port))
    M.login(user, password)
    M.select("INBOX")
    typ, data = M.search(None, 'SUBJECT', f'"{subject}"')
    uids = data[0].split()
    if not uids:
        M.logout()
        return None
    uid = uids[-1]
    typ, msg_data = M.fetch(uid, "(RFC822.HEADER)")
    M.logout()
    for part in msg_data:
        if isinstance(part, tuple):
            return email.message_from_bytes(part[1])
    return None


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--from", dest="sender", required=True)
    p.add_argument("--to", dest="recipient", required=True)
    p.add_argument("--password")
    p.add_argument("--imap-host", default=None)
    p.add_argument("--imap-port", default=None)
    p.add_argument("--smtp-host", default=None)
    p.add_argument("--smtp-port", default=None)
    p.add_argument("--subject", default=None)
    p.add_argument("--timeout", type=int, default=30)
    args = p.parse_args()

    password = get_arg(args, "password", "MAIL_PASSWORD")
    imap_host = get_arg(args, "imap_host", "IMAP_HOST") or "127.0.0.1"
    imap_port = get_arg(args, "imap_port", "IMAP_PORT") or "143"
    smtp_host = get_arg(args, "smtp_host", "SMTP_HOST") or "127.0.0.1"
    smtp_port = get_arg(args, "smtp_port", "SMTP_PORT") or "25"
    subject = args.subject or f"rspamd-verify {uuid.uuid4().hex[:8]}"

    if not password:
        print("ERROR: password required via --password or MAIL_PASSWORD", file=sys.stderr)
        return 2

    send_mail(smtp_host, smtp_port, args.sender, args.recipient, subject)
    print(f"Sent test mail: {subject}")

    deadline = time.time() + args.timeout
    msg = None
    while time.time() < deadline:
        msg = fetch_headers(imap_host, imap_port, args.recipient, password, subject)
        if msg is not None:
            break
        time.sleep(1)

    if msg is None:
        print(f"FAIL: test mail not found in INBOX within {args.timeout}s", file=sys.stderr)
        return 1

    print("Delivered headers (Rspamd-relevant):")
    found = {}
    for name in msg.keys():
        if name.lower().startswith(("x-spamd", "x-spam", "x-rspamd", "authentication-results")):
            print(f"  {name}: {msg[name]}")
            found[name.lower()] = msg[name]

    missing = [h for h in EXPECTED if h.lower() not in found]
    if missing:
        print(f"\nFAIL: missing expected headers: {', '.join(missing)}", file=sys.stderr)
        return 1
    print("\nPASS: all expected Rspamd headers present.")
    return 0


if __name__ == "__main__":
    sys.exit(main())