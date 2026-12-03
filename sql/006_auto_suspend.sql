-- AffinMail F-052: Auto-Suspension on Bounce/Spam
-- Migration: 006_auto_suspend.sql
-- Targets mail_domains table (the table the Rust code uses)

-- 1. Add outbound suspension tracking columns to mail_domains
ALTER TABLE mail_domains
    ADD COLUMN IF NOT EXISTS outbound_suspended BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS suspend_reason TEXT,
    ADD COLUMN IF NOT EXISTS suspend_trigger TEXT,
    ADD COLUMN IF NOT EXISTS suspend_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS auto_unsuspend_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS suspension_count INTEGER NOT NULL DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_mail_domains_outbound_suspended ON mail_domains(outbound_suspended);

-- 2. Domain suspension history table
-- Note: mail_domains.id is integer (see domain_panel.rs)
CREATE TABLE IF NOT EXISTS domain_suspensions (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    domain_id INTEGER NOT NULL REFERENCES mail_domains(id) ON DELETE CASCADE,
    suspended_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    auto_unsuspend_at TIMESTAMPTZ,
    trigger TEXT NOT NULL, -- 'hard_bounce', 'complaint', 'blacklist'
    stats_snapshot JSONB NOT NULL,
    prior_suspension_count INTEGER NOT NULL DEFAULT 0,
    unsuspended_at TIMESTAMPTZ,
    unsuspend_reason TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_domain_suspensions_domain ON domain_suspensions(domain_id);
CREATE INDEX IF NOT EXISTS idx_domain_suspensions_active ON domain_suspensions(domain_id) WHERE unsuspended_at IS NULL;
