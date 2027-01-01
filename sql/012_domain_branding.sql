-- 012: per-organization branding (Google Workspace style).
-- Workspace Admin (2083) customises its domain's brand name, logo,
-- favicon and footer; that domain's webmail users see it after login.
-- Images are validated data URLs (<=512KB) stored in the row.
-- The backend also ensures this table at runtime (branding::ensure_table).
CREATE TABLE IF NOT EXISTS domain_branding (
    domain_id integer PRIMARY KEY REFERENCES mail_domains(id) ON DELETE CASCADE,
    brand_name text,
    logo_data text,
    favicon_data text,
    footer_text text,
    updated_at timestamptz NOT NULL DEFAULT now()
);
