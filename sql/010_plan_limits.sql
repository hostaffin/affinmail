-- AffinMail: persist per-domain plan limits on mail_domains.
-- Migration: 010_plan_limits.sql
--
-- mail_domains is the table the :2083 domain panel and the client/provisioning
-- APIs create mailboxes against (mail_users). It carried no limit columns, so
-- plan enforcement had no domain-local source. These columns are the domain's
-- own per-domain overrides and are seeded from the plan when the domain is
-- provisioned. Defaults mirror the starter plan (5 mailboxes / 10240 MB) and
-- the domains.max_mailboxes / domains.disk_quota_mb defaults.
ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS max_mailboxes INTEGER NOT NULL DEFAULT 5;
ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS disk_quota_mb BIGINT NOT NULL DEFAULT 10240;
