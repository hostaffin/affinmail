-- 011: persisted per-domain settings + actual quota usage.
-- Catch-all target and send (rate) limits live on mail_domains so they
-- survive restarts; routing is applied through mail_aliases (@domain),
-- which Postfix reads via virtual_alias_maps.
ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS catch_all_mailbox_id TEXT;
ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS hourly_send_limit INTEGER NOT NULL DEFAULT 200;
ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS daily_send_limit INTEGER NOT NULL DEFAULT 1000;
ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS send_limit_action TEXT NOT NULL DEFAULT 'defer';

-- Actual mailbox usage (not allocated quota_mb).
ALTER TABLE mail_users ADD COLUMN IF NOT EXISTS quota_used_mb BIGINT NOT NULL DEFAULT 0;
ALTER TABLE mail_users ADD COLUMN IF NOT EXISTS quota_used_bytes BIGINT NOT NULL DEFAULT 0;
