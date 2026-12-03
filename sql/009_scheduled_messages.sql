-- AffinMail: Scheduled send store
-- Migration: 009_scheduled_messages.sql
-- One row per scheduled outgoing message. Rows are scoped to the sending
-- mailbox account (account_email = mail_users.email); a mailbox can only ever
-- read or mutate its own rows. The dispatcher claims due pending rows and
-- routes them through the normal SMTP submit + Sent append path, then records
-- the outcome. Accounts are keyed by email because mail_users lives outside
-- the migration set.

CREATE TABLE IF NOT EXISTS scheduled_messages (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    account_email  TEXT NOT NULL,
    sender         TEXT NOT NULL,
    to_addrs       TEXT NOT NULL DEFAULT '',
    cc_addrs       TEXT NOT NULL DEFAULT '',
    bcc_addrs      TEXT NOT NULL DEFAULT '',
    subject        TEXT NOT NULL DEFAULT '',
    body           TEXT NOT NULL DEFAULT '',
    html_body      TEXT,
    -- Mailbox password captured when the message was scheduled, AES-256-GCM
    -- encrypted with VAULT_KEY (same format as mail_users.secret_vault). The
    -- dispatcher has no user session, so it sends with this credential instead
    -- of depending on the mail-users vault (which may be missing or stale).
    password_vault TEXT,
    send_at        TIMESTAMPTZ NOT NULL,
    status         TEXT NOT NULL DEFAULT 'pending'
                   CHECK (status IN ('pending', 'sent', 'failed', 'cancelled')),
    last_error     TEXT,
    -- Lease taken by the dispatcher while a row is being sent. A stale lease
    -- (process died mid-send) is reclaimed after five minutes, so a crash
    -- never drops the message silently.
    locked_at      TIMESTAMPTZ,
    sent_at        TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Additive for stores created before password capture was added.
ALTER TABLE scheduled_messages ADD COLUMN IF NOT EXISTS password_vault TEXT;

CREATE INDEX IF NOT EXISTS idx_scheduled_messages_account
    ON scheduled_messages(account_email, status);
CREATE INDEX IF NOT EXISTS idx_scheduled_messages_due
    ON scheduled_messages(status, send_at)
    WHERE status = 'pending';
