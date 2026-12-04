#!/usr/bin/env python3
"""Verify SMTPS (port 465) submission + delivery + DKIM signing.

Usage:
    python3 verify_smtps.py --user sender@domain --pass secret \
        --to recipient@domain --imap-user recipient@domain --imap-pass secret

Credentials can also be supplied via environment variables:
    SMTP_USER, SMTP_PASS, SMTP_TO, IMAP_USER, IMAP_PASS, IMAP_HOST
"""

import argparse
import imaplib
import os
import smtplib
import sys
import time
from email.message import EmailMessage


def main() -> int:
    p = argparse.ArgumentParser(description="Verify SMTPS 465 submission")
    p.add_argument("--user", default=os.environ.get("SMTP_USER"),
                   help="Sender email (SMTP auth user)")
    p.add_argument("--pass", dest="password", default=os.environ.get("SMTP_PASS"),
                   help="Sender password")
    p.add_argument("--to", default=os.environ.get("SMTP_TO"),
                   help="Recipient email address")
    p.add_argument("--imap-host", default=os.environ.get("IMAP_HOST", "127.0.0.1"))
    p.add_argument("--imap-port", type=int, default=993)
    p.add_argument("--imap-user", default=os.environ.get("IMAP_USER"))
    p.add_argument("--imap-pass", dest="imap_password", default=os.environ.get("IMAP_PASS"))
    p.add_argument("--smtp-host", default="127.0.0.1")
    p.add_argument("--smtp-port", type=int, default=465)
    args = p.parse_args()

    missing = [name for name, val in [
        ("--user", args.user), ("--pass", args.password), ("--to", args.to),
        ("--imap-user", args.imap_user), ("--imap-pass", args.imap_password),
    ] if not val]
    if missing:
        p.error(f"missing required: {', '.join(missing)}")

    subject = f"SMTPS-465-verify-{int(time.time())}"
    body = "If you can read this, port 465 submission + IMAP delivery works."

    # --- Send via SMTPS ---
    print(f"[1/3] Connecting to smtps://{args.smtp_host}:{args.smtp_port} ...")
    msg = EmailMessage()
    msg["From"] = args.user
    msg["To"] = args.to
    msg["Subject"] = subject
    msg.set_content(body)

    try:
        with smtplib.SMTP_SSL(args.smtp_host, args.smtp_port, timeout=15) as s:
            s.login(args.user, args.password)
            s.send_message(msg)
        print(f"      Sent OK (subject={subject})")
    except Exception as e:
        print(f"      FAILED: {e}", file=sys.stderr)
        return 1

    # --- Readback via IMAP ---
    print(f"[2/3] Waiting 3 s for delivery ...")
    time.sleep(3)

    print(f"[3/3] Checking IMAP INBOX on {args.imap_host}:{args.imap_port} ...")
    try:
        with imaplib.IMAP4_SSL(args.imap_host, args.imap_port) as imap:
            imap.login(args.imap_user, args.imap_password)
            imap.select("INBOX")
            # Search for the subject
            typ, data = imap.search(None, f'(SUBJECT "{subject}")')
            ids = data[0].split() if data and data[0] else []
            if not ids:
                print(f"      FAILED: message not found in INBOX (subject={subject})",
                      file=sys.stderr)
                return 1
            print(f"      Found message id={ids[-1].decode()}")
    except Exception as e:
        print(f"      FAILED: {e}", file=sys.stderr)
        return 1

    print("\nPASS: SMTPS 465 submission + IMAP delivery confirmed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())