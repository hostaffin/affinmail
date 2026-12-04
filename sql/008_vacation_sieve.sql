-- AffinMail: JMAP VacationResponse + SieveScript storage
-- Migration: 008_vacation_sieve.sql
-- Account-scoped tables: one vacation row per account email; many scripts, one
-- active at a time.

-- 1. Vacation responses (one row per account, keyed by email from mail_users)
CREATE TABLE IF NOT EXISTS vacation_responses (
    account_email TEXT NOT NULL,
    is_enabled    BOOLEAN NOT NULL DEFAULT FALSE,
    subject       TEXT NOT NULL DEFAULT '',
    text_body     TEXT NOT NULL DEFAULT '',
    html_body     TEXT NOT NULL DEFAULT '',
    from_date     TEXT,
    to_date       TEXT,
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email)
);
CREATE INDEX IF NOT EXISTS idx_vacation_responses_account
    ON vacation_responses(account_email);

-- 2. Sieve scripts (one or more per account; one active at a time)
CREATE TABLE IF NOT EXISTS sieve_scripts (
    id            UUID NOT NULL PRIMARY KEY DEFAULT gen_random_uuid(),
    account_email TEXT NOT NULL,
    name          TEXT NOT NULL DEFAULT '',
    blob_id       TEXT NOT NULL,
    is_active     BOOLEAN NOT NULL DEFAULT FALSE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_sieve_scripts_account
    ON sieve_scripts(account_email);
-- At most one active script per account.
CREATE UNIQUE INDEX IF NOT EXISTS idx_sieve_scripts_one_active
    ON sieve_scripts(account_email) WHERE is_active = TRUE;