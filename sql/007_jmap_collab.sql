-- AffinMail: JMAP Calendars + Contacts storage
-- Migration: 007_jmap_collab.sql
-- Four account-scoped tables backing Calendar/get, CalendarEvent/*,
-- AddressBook/get and ContactCard/*. The full JMAP object is stored as JSONB;
-- the parent id / updated_at are lifted into columns for indexing and state.
-- Accounts are keyed by mail_users.email (that table lives outside migrations).

-- 1. Calendars
CREATE TABLE IF NOT EXISTS calendars (
    account_email TEXT NOT NULL,
    id            TEXT NOT NULL,
    name          TEXT NOT NULL DEFAULT 'Calendar',
    color         TEXT,
    is_default    BOOLEAN NOT NULL DEFAULT FALSE,
    object        JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE INDEX IF NOT EXISTS idx_calendars_account ON calendars(account_email);
CREATE INDEX IF NOT EXISTS idx_calendars_updated ON calendars(account_email, updated_at);

-- 2. Calendar events (JSCalendar Event object)
CREATE TABLE IF NOT EXISTS calendar_events (
    account_email TEXT NOT NULL,
    id            TEXT NOT NULL,
    calendar_id   TEXT,
    object        JSONB NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE INDEX IF NOT EXISTS idx_calendar_events_account ON calendar_events(account_email);
CREATE INDEX IF NOT EXISTS idx_calendar_events_calendar ON calendar_events(account_email, calendar_id);
CREATE INDEX IF NOT EXISTS idx_calendar_events_updated ON calendar_events(account_email, updated_at);

-- 3. Address books
CREATE TABLE IF NOT EXISTS address_books (
    account_email TEXT NOT NULL,
    id            TEXT NOT NULL,
    name          TEXT NOT NULL DEFAULT 'Contacts',
    is_default    BOOLEAN NOT NULL DEFAULT FALSE,
    object        JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE INDEX IF NOT EXISTS idx_address_books_account ON address_books(account_email);
CREATE INDEX IF NOT EXISTS idx_address_books_updated ON address_books(account_email, updated_at);

-- 4. Contacts (JSContact Card object)
CREATE TABLE IF NOT EXISTS contacts (
    account_email   TEXT NOT NULL,
    id              TEXT NOT NULL,
    address_book_id TEXT,
    object          JSONB NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE INDEX IF NOT EXISTS idx_contacts_account ON contacts(account_email);
CREATE INDEX IF NOT EXISTS idx_contacts_book ON contacts(account_email, address_book_id);
CREATE INDEX IF NOT EXISTS idx_contacts_updated ON contacts(account_email, updated_at);
