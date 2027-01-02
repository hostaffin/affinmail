use bcrypt::{hash, verify, DEFAULT_COST};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use tokio_postgres::{Client, NoTls, Row};

pub type DbResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// True when DATABASE_URL is configured — the migration layer is active and
/// mail_* tables are the source of truth. When unset the handlers fall back to
/// the original in-memory behaviour.
pub fn database_configured() -> bool {
    std::env::var("DATABASE_URL").is_ok()
}

/// Connect to PostgreSQL using the DATABASE_URL environment variable.
/// The caller must ensure the returned connection task is driven; this helper
/// spawns it on the tokio runtime so the returned `Client` is immediately usable.
pub async fn connect_db() -> DbResult<Client> {
    let database_url = std::env::var("DATABASE_URL")?;
    let (client, connection) = tokio_postgres::connect(&database_url, NoTls).await?;
    tokio::spawn(async move {
        if let Err(e) = connection.await {
            eprintln!("postgres connection error: {}", e);
        }
    });
    Ok(client)
}

/// Ensure the `secret_vault` column exists on `mail_users`. Idempotent: safe to
/// call repeatedly. Should be invoked once (e.g. at startup or on first
/// password‑set) before any operation that reads/writes this column.
pub async fn ensure_vault_column(client: &Client) -> DbResult<()> {
    client
        .execute(
            "ALTER TABLE mail_users ADD COLUMN IF NOT EXISTS secret_vault TEXT",
            &[],
        )
        .await?;
    Ok(())
}

/// Hash a plaintext password with bcrypt, prefixed with `{BLF-CRYPT}`.
pub fn hash_password(password: &str) -> DbResult<String> {
    let hashed = hash(password, DEFAULT_COST)?;
    Ok(format!("{{BLF-CRYPT}}{}", hashed))
}

/// Verify a plaintext password against a stored `{BLF-CRYPT}`-prefixed hash.
pub fn verify_password(password: &str, stored: &str) -> DbResult<bool> {
    let hash = stored.strip_prefix("{BLF-CRYPT}").unwrap_or(stored);
    Ok(verify(password, hash)?)
}

/// Encrypt a password with AES-256-GCM using the VAULT_KEY process env var.
/// Output format: base64(iv).base64(tag).base64(ciphertext) — mirrors
/// routes/import_mail.rs `encrypt_with_key` (same algorithm/format).
pub fn vault_encrypt_password(password: &str) -> Result<String, String> {
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
    use ring::digest::{digest, SHA256};
    use ring::rand::{SecureRandom, SystemRandom};

    let key = std::env::var("VAULT_KEY").map_err(|_| "VAULT_KEY not set".to_string())?;
    let key = if key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()) {
        (0..64)
            .step_by(2)
            .filter_map(|i| u8::from_str_radix(&key[i..i + 2], 16).ok())
            .collect::<Vec<u8>>()
    } else {
        digest(&SHA256, key.as_bytes()).as_ref().to_vec()
    };

    let unbound = UnboundKey::new(&AES_256_GCM, &key).map_err(|e| e.to_string())?;
    let sealing = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; NONCE_LEN];
    SystemRandom::new().fill(&mut nonce_bytes).map_err(|_| "rng failed".to_string())?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = password.as_bytes().to_vec();
    let tag = sealing
        .seal_in_place_separate_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| "encryption failed".to_string())?;
    let b64 = |bytes: &[u8]| STANDARD.encode(bytes);
    Ok(format!("{}.{}.{}", b64(&nonce_bytes), b64(tag.as_ref()), b64(&in_out)))
}

/// Derive the key bytes from VAULT_KEY env var (same derivation as PHP-era key).
pub fn vault_key_from_env() -> Option<Vec<u8>> {
    use ring::digest::{digest, SHA256};
    let key = std::env::var("VAULT_KEY").ok()?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some(if key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()) {
        (0..64)
            .step_by(2)
            .filter_map(|i| u8::from_str_radix(&key[i..i + 2], 16).ok())
            .collect::<Vec<u8>>()
    } else {
        digest(&SHA256, key.as_bytes()).as_ref().to_vec()
    })
}

/// mail_domains row.
#[derive(Debug, Clone)]
pub struct Domain {
    pub id: i32,
    pub domain: String,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub max_mailboxes: i32,
    pub disk_quota_mb: i64,
    pub catch_all_mailbox_id: Option<String>,
    pub hourly_send_limit: i32,
    pub daily_send_limit: i32,
    pub send_limit_action: String,
    pub dkim_selector: String,
    pub dkim_public_key: String,
}

/// mail_users row.
#[derive(Debug, Clone)]
pub struct Mailbox {
    pub id: i32,
    pub domain_id: Option<i32>,
    pub email: String,
    pub quota_mb: i32,
    pub quota_used_mb: i64,
    pub quota_used_bytes: i64,
    pub active: bool,
    pub created_at: DateTime<Utc>,
}

/// mail_aliases row.
#[derive(Debug, Clone)]
pub struct Alias {
    pub id: i32,
    pub domain_id: Option<i32>,
    pub source: String,
    pub destination: String,
    pub active: bool,
}

/// Map a mail_domains row onto the existing API Domain shape (unchanged JSON).
impl Domain {
    pub fn to_api(&self) -> crate::types::Domain {
        crate::types::Domain {
            id: format!("dom_{}", self.id),
            account_id: None,
            domain_name: self.domain.clone(),
            status: if self.active { "active" } else { "suspended" }.to_string(),
            hostaffin_service_id: None,
            max_mailboxes: self.max_mailboxes,
            max_attachment_size_mb: 50,
            disk_quota_mb: self.disk_quota_mb,
            dkim_selector: self.dkim_selector.clone(),
            dkim_public_key: self.dkim_public_key.clone(),
            // Private key never leaves the DB / key file.
            dkim_private_key: String::new(),
            catch_all_mailbox_id: self.catch_all_mailbox_id.clone(),
            hourly_send_limit: self.hourly_send_limit,
            daily_send_limit: self.daily_send_limit,
            send_limit_action: self.send_limit_action.clone(),
            suspend_reason: None,
            terminated_at: None,
            outbound_suspended: false,
            suspend_trigger: None,
            auto_unsuspend_at: None,
            suspension_count: 0,
            created_at: self.created_at.to_rfc3339(),
        }
    }
}

/// Map a mail_users row onto the existing API Mailbox shape (unchanged JSON).
impl Mailbox {
    pub fn to_api(&self, domain_name: &str) -> crate::types::Mailbox {
        crate::types::Mailbox {
            id: format!("mb_{}", self.id),
            domain_id: self
                .domain_id
                .map(|d| format!("dom_{}", d))
                .unwrap_or_default(),
            domain_name: domain_name.to_string(),
            email: self.email.clone(),
            display_name: "User".to_string(),
            quota_limit_mb: self.quota_mb as i64,
            quota_used_mb: self.quota_used_mb,
            quota_used_bytes: if self.quota_used_bytes > 0 { self.quota_used_bytes } else { self.quota_used_mb * 1_048_576 },
            hourly_rate_limit: 200,
            is_active: self.active,
            is_suspended: !self.active,
            forward_to: None,
            forward_keep_copy: true,
            vacation_enabled: false,
            vacation_subject: None,
            vacation_body: None,
            vacation_start: None,
            vacation_end: None,
            totp_secret: None,
            totp_enabled: false,
            recovery_codes: Vec::new(),
            created_at: self.created_at.to_rfc3339(),
        }
    }
}

/// Map a mail_aliases row onto the existing API Alias shape (unchanged JSON).
impl Alias {
    pub fn to_api(&self) -> crate::types::Alias {
        crate::types::Alias {
            id: format!("al_{}", self.id),
            domain_id: self
                .domain_id
                .map(|d| format!("dom_{}", d))
                .unwrap_or_default(),
            source_email: self.source.clone(),
            destination_email: self.destination.clone(),
            is_list: false,
            destinations: vec![self.destination.clone()],
            reply_to: None,
            who_can_post: None,
            max_message_size_kb: None,
            footer: None,
            created_at: String::new(),
        }
    }
}

fn row_to_domain(row: &Row) -> Domain {
    Domain {
        id: row.get("id"),
        domain: row.get("domain"),
        active: row.get("active"),
        created_at: row.get("created_at"),
        max_mailboxes: row.try_get("max_mailboxes").unwrap_or(25),
        disk_quota_mb: row.try_get("disk_quota_mb").unwrap_or(51200),
        catch_all_mailbox_id: row.try_get("catch_all_mailbox_id").unwrap_or(None),
        hourly_send_limit: row.try_get("hourly_send_limit").unwrap_or(200),
        daily_send_limit: row.try_get("daily_send_limit").unwrap_or(1000),
        send_limit_action: row
            .try_get::<_, Option<String>>("send_limit_action")
            .unwrap_or(None)
            .unwrap_or_else(|| "defer".to_string()),
        dkim_selector: row
            .try_get::<_, Option<String>>("dkim_selector")
            .unwrap_or(None)
            .unwrap_or_default(),
        dkim_public_key: row
            .try_get::<_, Option<String>>("dkim_public_key")
            .unwrap_or(None)
            .unwrap_or_default(),
    }
}

/// Columns every mail_domains read returns: settings persisted on the row,
/// DKIM public half mirrored from the parallel `domains` table.
const DOMAIN_SELECT: &str = "SELECT md.id, md.domain, md.active, md.created_at, \
    md.max_mailboxes, md.disk_quota_mb, md.catch_all_mailbox_id, \
    md.hourly_send_limit, md.daily_send_limit, md.send_limit_action, \
    d.dkim_selector, d.dkim_public_key \
    FROM mail_domains md LEFT JOIN domains d ON d.domain_name = md.domain";

fn row_to_mailbox(row: &Row) -> Mailbox {
    Mailbox {
        id: row.get("id"),
        domain_id: row.get("domain_id"),
        email: row.get("email"),
        quota_mb: row.get("quota_mb"),
        quota_used_mb: row.try_get("quota_used_mb").unwrap_or(0),
        quota_used_bytes: row.try_get("quota_used_bytes").unwrap_or(0),
        active: row.get("active"),
        created_at: row.get("created_at"),
    }
}

fn row_to_alias(row: &Row) -> Alias {
    Alias {
        id: row.get("id"),
        domain_id: row.get("domain_id"),
        source: row.get("source"),
        destination: row.get("destination"),
        active: row.get("active"),
    }
}

/// Domains
pub async fn create_domain(
    client: &Client,
    domain: &str,
    active: bool,
    max_mailboxes: i32,
    disk_quota_mb: i64,
) -> DbResult<Domain> {
    ensure_plan_limit_schema(client).await?;
    ensure_domain_settings_schema(client).await?;
    let row = client
        .query_one(
            "INSERT INTO mail_domains (domain, active, max_mailboxes, disk_quota_mb)
             VALUES ($1, $2, $3, $4)
             RETURNING id",
            &[&domain, &active, &max_mailboxes, &disk_quota_mb],
        )
        .await?;
    let id: i32 = row.get(0);
    get_domain_by_id(client, id)
        .await?
        .ok_or_else(|| "created domain vanished".into())
}

pub async fn list_domains(client: &Client) -> DbResult<Vec<Domain>> {
    ensure_domain_settings_schema(client).await?;
    let rows = client
        .query(&format!("{DOMAIN_SELECT} ORDER BY md.domain"), &[])
        .await?;
    Ok(rows.iter().map(|r| row_to_domain(r)).collect())
}

pub async fn get_domain_by_id(client: &Client, id: i32) -> DbResult<Option<Domain>> {
    ensure_domain_settings_schema(client).await?;
    let row = client
        .query_opt(&format!("{DOMAIN_SELECT} WHERE md.id = $1"), &[&id])
        .await?;
    Ok(row.map(|r| row_to_domain(&r)))
}

pub async fn get_domain_by_name(client: &Client, domain: &str) -> DbResult<Option<Domain>> {
    ensure_domain_settings_schema(client).await?;
    let row = client
        .query_opt(&format!("{DOMAIN_SELECT} WHERE md.domain = $1"), &[&domain])
        .await?;
    Ok(row.map(|r| row_to_domain(&r)))
}

pub async fn delete_domain_by_id(client: &Client, id: i32) -> DbResult<()> {
    let name = client
        .query_opt("SELECT domain FROM mail_domains WHERE id = $1", &[&id])
        .await?
        .map(|r| r.get::<_, String>(0));
    client.execute("DELETE FROM mail_domains WHERE id = $1", &[&id]).await?;
    if let Some(domain) = name {
        // Best-effort: the parallel `domains` table may not exist on old installs.
        let _ = delete_domain_dkim_mirror(client, &domain).await;
    }
    Ok(())
}

/// Remove the DKIM mirror row for `domain` from the parallel `domains` table.
/// Call when a domain is deleted so a rotated key does not outlive its domain.
pub async fn delete_domain_dkim_mirror(client: &Client, domain: &str) -> DbResult<()> {
    client
        .execute("DELETE FROM domains WHERE domain_name = $1", &[&domain])
        .await?;
    Ok(())
}

/// Mirror a domain's DKIM state into the parallel `domains` table so the admin
/// panel and the :2083 domain panel agree. The Rspamd key files under
/// /var/lib/rspamd/dkim/ stay the live signing source; this row is only the
/// persisted record (F-023/F-035), keyed by domain_name because `domains` is a
/// different table from `mail_domains`. Upsert, never a second insert path.
pub async fn upsert_domain_dkim(
    client: &Client,
    domain: &str,
    selector: &str,
    public_key: &str,
    private_key: &str,
) -> DbResult<()> {
    client
        .execute(
            "INSERT INTO domains (domain_name, dkim_selector, dkim_public_key, dkim_private_key)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (domain_name) DO UPDATE
               SET dkim_selector = EXCLUDED.dkim_selector,
                   dkim_public_key = EXCLUDED.dkim_public_key,
                   dkim_private_key = EXCLUDED.dkim_private_key,
                   updated_at = NOW()",
            &[&domain, &selector, &public_key, &private_key],
        )
        .await?;
    Ok(())
}


/// Migration 011: persisted per-domain settings (catch-all, send limits) on
/// `mail_domains` + actual quota usage on `mail_users`. Idempotent and
/// serialised like the plan-limit schema.
pub async fn ensure_domain_settings_schema(client: &Client) -> DbResult<()> {
    client.batch_execute("BEGIN").await?;
    client
        .batch_execute("SELECT pg_advisory_xact_lock(7146202311)")
        .await?;
    match client
        .batch_execute(
            "ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS catch_all_mailbox_id TEXT;
             ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS hourly_send_limit INTEGER NOT NULL DEFAULT 200;
             ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS daily_send_limit INTEGER NOT NULL DEFAULT 1000;
             ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS send_limit_action TEXT NOT NULL DEFAULT 'defer';
             ALTER TABLE mail_users ADD COLUMN IF NOT EXISTS quota_used_mb BIGINT NOT NULL DEFAULT 0;
             ALTER TABLE mail_users ADD COLUMN IF NOT EXISTS quota_used_bytes BIGINT NOT NULL DEFAULT 0;",
        )
        .await
    {
        Ok(_) => {
            client.batch_execute("COMMIT").await?;
            Ok(())
        }
        Err(e) => {
            let _ = client.batch_execute("ROLLBACK").await;
            Err(e.into())
        }
    }
}

/// Persist the catch-all target and apply routing: Postfix reads
/// `mail_aliases` (virtual_alias_maps), where source `@domain` is the
/// catch-all. `None` clears both the column and the alias row.
pub async fn set_domain_catch_all(
    client: &Client,
    domain_id: i32,
    domain: &str,
    target: Option<&str>,
) -> DbResult<()> {
    ensure_domain_settings_schema(client).await?;
    client
        .execute(
            "UPDATE mail_domains SET catch_all_mailbox_id = $2 WHERE id = $1",
            &[&domain_id, &target],
        )
        .await?;
    let source = format!("@{domain}");
    match target {
        Some(dest) => {
            client
                .execute(
                    "INSERT INTO mail_aliases (domain_id, source, destination, active)
                     VALUES ($1, $2, $3, TRUE)
                     ON CONFLICT DO NOTHING",
                    &[&domain_id, &source, &dest],
                )
                .await?;
            // No unique constraint on source in older installs: normalise by
            // updating every @domain row for this domain to the new target.
            client
                .execute(
                    "UPDATE mail_aliases SET destination = $3, active = TRUE
                     WHERE domain_id = $1 AND source = $2",
                    &[&domain_id, &source, &dest],
                )
                .await?;
        }
        None => {
            client
                .execute(
                    "DELETE FROM mail_aliases WHERE domain_id = $1 AND source = $2",
                    &[&domain_id, &source],
                )
                .await?;
        }
    }
    Ok(())
}

/// Persist per-domain send (rate) limits so they survive restarts.
pub async fn set_domain_send_limits(
    client: &Client,
    domain_id: i32,
    hourly: Option<i32>,
    daily: Option<i32>,
    on_limit: Option<&str>,
) -> DbResult<()> {
    ensure_domain_settings_schema(client).await?;
    client
        .execute(
            "UPDATE mail_domains SET
               hourly_send_limit = COALESCE($2, hourly_send_limit),
               daily_send_limit = COALESCE($3, daily_send_limit),
               send_limit_action = COALESCE($4, send_limit_action)
             WHERE id = $1",
            &[&domain_id, &hourly, &daily, &on_limit],
        )
        .await?;
    Ok(())
}

/// True when a stored DKIM public key is a demo/placeholder, not a real
/// 2048-bit RSA key (real base64 public keys are ~390 chars).
pub fn dkim_key_is_placeholder(public_key: &str) -> bool {
    let k = public_key.trim();
    k.is_empty() || k.contains("Demo") || k.ends_with("...") || k.len() < 100
}

/// Ensure a domain has a real DKIM keypair stored in `domains`.
///
/// Order: (1) existing real stored key wins, never overwritten;
/// (2) the live Rspamd `affin` key file, if installed, is mirrored into the
/// DB (selector `affin`, the one Rspamd signs with);
/// (3) only when neither exists, generate a fresh 2048-bit keypair, write
/// the Rspamd key files and store it. Returns (selector, public_key).
/// The private key is never returned.
pub async fn ensure_domain_dkim(client: &Client, domain: &str) -> DbResult<(String, String)> {
    let existing = client
        .query_opt(
            "SELECT dkim_selector, dkim_public_key FROM domains WHERE domain_name = $1",
            &[&domain],
        )
        .await?;
    if let Some(row) = &existing {
        let selector: Option<String> = row.try_get(0).unwrap_or(None);
        let public: Option<String> = row.try_get(1).unwrap_or(None);
        if let (Some(sel), Some(pubkey)) = (selector, public) {
            if !dkim_key_is_placeholder(&pubkey) {
                return Ok((sel, pubkey));
            }
        }
    }
    // Mirror the live signing key if Rspamd already has one.
    if let Ok(pem) = crate::security_keys::read_dkim_key_file(domain, "affin") {
        if !pem.trim().is_empty() {
            let public_key = crate::security_keys::public_key_from_pem(&pem);
            if !dkim_key_is_placeholder(&public_key) {
                upsert_domain_dkim(client, domain, "affin", &public_key, &pem).await?;
                return Ok(("affin".to_string(), public_key));
            }
        }
    }
    // Nothing real anywhere: generate, install, store.
    let key = crate::security_keys::generate_dkim_keypair(domain, "affinmail");
    if key.private_key_pem.trim().is_empty() || dkim_key_is_placeholder(&key.public_key) {
        return Err("DKIM key generation failed".into());
    }
    crate::security_keys::write_dkim_key_file(domain, &key.selector, &key.private_key_pem)?;
    crate::security_keys::write_dkim_key_file(domain, "affin", &key.private_key_pem)?;
    upsert_domain_dkim(client, domain, "affin", &key.public_key, &key.private_key_pem).await?;
    Ok(("affin".to_string(), key.public_key))
}

/// Best-effort actual-usage sync: measure each mailbox maildir and store
/// quota_used_bytes/quota_used_mb. Unreadable maildirs (permissions) are
/// skipped, leaving the last stored actual value untouched.
pub async fn sync_mailbox_usage(client: &Client) -> DbResult<()> {
    ensure_domain_settings_schema(client).await?;
    let rows = client
        .query("SELECT id, email FROM mail_users", &[])
        .await?;
    for row in &rows {
        let id: i32 = row.get(0);
        let email: String = row.get(1);
        let Some((local, domain)) = email.split_once('@') else { continue };
        if local.contains('/') || domain.contains('/') || local.contains("..") || domain.contains("..") {
            continue;
        }
        let path = format!("/var/mail/vhosts/{domain}/{local}");
        if let Some(bytes) = dir_size_bytes(std::path::Path::new(&path)) {
            let mb = bytes / 1_048_576;
            let _ = client
                .execute(
                    "UPDATE mail_users SET quota_used_bytes = $2, quota_used_mb = $3 WHERE id = $1",
                    &[&id, &bytes, &mb],
                )
                .await;
        }
    }
    Ok(())
}

fn dir_size_bytes(path: &std::path::Path) -> Option<i64> {
    let mut total: i64 = 0;
    let mut stack = vec![path.to_path_buf()];
    let mut seen_any = false;
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).ok()?;
        for entry in entries.flatten() {
            seen_any = true;
            let meta = entry.metadata().ok()?;
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total += meta.len() as i64;
            }
        }
    }
    if seen_any { Some(total) } else { None }
}

/// Mailboxes
pub async fn create_mailbox(
    client: &Client,
    domain_id: Option<i32>,
    email: &str,
    password: &str,
    quota_mb: i32,
) -> DbResult<Mailbox> {
    ensure_domain_settings_schema(client).await?;
    let password_hash = hash_password(password)?;
    let secret_vault = vault_encrypt_password(password).ok();
    let _ = client
        .execute(
            "ALTER TABLE mail_users ADD COLUMN IF NOT EXISTS secret_vault TEXT",
            &[],
        ).await;
    let row = client
        .query_one(
            "INSERT INTO mail_users (domain_id, email, password, quota_mb, secret_vault)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id, domain_id, email, password, quota_mb, quota_used_mb, quota_used_bytes, active, created_at",
            &[&domain_id, &email, &password_hash, &quota_mb, &secret_vault],
        )
        .await?;
    Ok(row_to_mailbox(&row))
}

pub async fn get_mailbox(client: &Client, mailbox_id: i32) -> DbResult<Option<Mailbox>> {
    ensure_domain_settings_schema(client).await?;
    let row = client
        .query_opt(
            "SELECT id, domain_id, email, password, quota_mb, quota_used_mb, quota_used_bytes, active, created_at
             FROM mail_users WHERE id = $1",
            &[&mailbox_id],
        )
        .await?;
    Ok(row.map(|r| row_to_mailbox(&r)))
}

pub async fn get_mailbox_by_email(client: &Client, email: &str) -> DbResult<Option<Mailbox>> {
    ensure_domain_settings_schema(client).await?;
    let row = client
        .query_opt(
            "SELECT id, domain_id, email, password, quota_mb, quota_used_mb, quota_used_bytes, active, created_at
             FROM mail_users WHERE email = $1",
            &[&email],
        )
        .await?;
    Ok(row.map(|r| row_to_mailbox(&r)))
}

pub async fn list_mailboxes(
    client: &Client,
    domain_id: Option<i32>,
) -> DbResult<Vec<Mailbox>> {
    ensure_domain_settings_schema(client).await?;
    let rows = match domain_id {
        Some(did) => client
            .query(
                "SELECT id, domain_id, email, password, quota_mb, quota_used_mb, quota_used_bytes, active, created_at
                 FROM mail_users WHERE domain_id = $1 ORDER BY email",
                &[&did],
            )
            .await?,
        None => client
            .query(
                "SELECT id, domain_id, email, password, quota_mb, quota_used_mb, quota_used_bytes, active, created_at
                 FROM mail_users ORDER BY email",
                &[],
            )
            .await?,
    };
    Ok(rows.iter().map(|r| row_to_mailbox(r)).collect())
}

pub async fn set_mailbox_password(client: &Client, mailbox_id: i32, password: &str) -> DbResult<()> {
    let password_hash = hash_password(password)?;
    let secret_vault = vault_encrypt_password(password).ok();
    let _ = client
        .execute(
            "ALTER TABLE mail_users ADD COLUMN IF NOT EXISTS secret_vault TEXT",
            &[],
        ).await;
    client
        .execute(
            "UPDATE mail_users SET password = $1, secret_vault = $2 WHERE id = $3",
            &[&password_hash, &secret_vault, &mailbox_id],
        )
        .await?;
    Ok(())
}

pub async fn set_mailbox_quota(client: &Client, mailbox_id: i32, quota_mb: i32) -> DbResult<()> {
    client
        .execute(
            "UPDATE mail_users SET quota_mb = $1 WHERE id = $2",
            &[&quota_mb, &mailbox_id],
        )
        .await?;
    Ok(())
}

pub async fn set_mailbox_active(client: &Client, mailbox_id: i32, active: bool) -> DbResult<()> {
    client
        .execute(
            "UPDATE mail_users SET active = $1 WHERE id = $2",
            &[&active, &mailbox_id],
        )
        .await?;
    Ok(())
}

pub async fn delete_mailbox(client: &Client, mailbox_id: i32) -> DbResult<()> {
    client
        .execute("DELETE FROM mail_users WHERE id = $1", &[&mailbox_id])
        .await?;
    Ok(())
}

/// Aliases
pub async fn create_alias(
    client: &Client,
    domain_id: Option<i32>,
    source: &str,
    destination: &str,
) -> DbResult<Alias> {
    let row = client
        .query_one(
            "INSERT INTO mail_aliases (domain_id, source, destination)
             VALUES ($1, $2, $3)
             RETURNING id, domain_id, source, destination, active",
            &[&domain_id, &source, &destination],
        )
        .await?;
    Ok(row_to_alias(&row))
}

pub async fn list_aliases(client: &Client, domain_id: Option<i32>) -> DbResult<Vec<Alias>> {
    let rows = match domain_id {
        Some(did) => client
            .query(
                "SELECT id, domain_id, source, destination, active
                 FROM mail_aliases WHERE domain_id = $1 ORDER BY source",
                &[&did],
            )
            .await?,
        None => client
            .query(
                "SELECT id, domain_id, source, destination, active
                 FROM mail_aliases ORDER BY source",
                &[],
            )
            .await?,
    };
    Ok(rows.iter().map(|r| row_to_alias(r)).collect())
}

pub async fn delete_alias(client: &Client, alias_id: i32) -> DbResult<()> {
    client
        .execute("DELETE FROM mail_aliases WHERE id = $1", &[&alias_id])
        .await?;
    Ok(())
}

/* ------------------------------------------------------------------ */
/* F-052: outbound auto-suspension persistence                        */
/* mail_domains is the single source of truth; these functions are the */
/* only writers. Mirrors sql/006_auto_suspend.sql.                     */
/* ------------------------------------------------------------------ */

/// F-052: outbound suspension state for one mail domain.
#[derive(Debug, Clone, Default)]
pub struct SuspensionState {
    pub outbound_suspended: bool,
    pub suspend_reason: Option<String>,
    pub suspend_trigger: Option<String>,
    pub suspend_at: Option<DateTime<Utc>>,
    pub auto_unsuspend_at: Option<DateTime<Utc>>,
    pub suspension_count: i32,
}

const SUSPENSION_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS mail_domains (
    id SERIAL PRIMARY KEY,
    domain TEXT UNIQUE NOT NULL,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE mail_domains
    ADD COLUMN IF NOT EXISTS outbound_suspended BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS suspend_reason TEXT,
    ADD COLUMN IF NOT EXISTS suspend_trigger TEXT,
    ADD COLUMN IF NOT EXISTS suspend_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS auto_unsuspend_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS suspension_count INTEGER NOT NULL DEFAULT 0;
CREATE TABLE IF NOT EXISTS domain_suspensions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    domain_id INTEGER NOT NULL REFERENCES mail_domains(id) ON DELETE CASCADE,
    suspended_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    auto_unsuspend_at TIMESTAMPTZ,
    trigger TEXT NOT NULL,
    stats_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
    prior_suspension_count INTEGER NOT NULL DEFAULT 0,
    unsuspended_at TIMESTAMPTZ,
    unsuspend_reason TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_mail_domains_outbound_suspended ON mail_domains(outbound_suspended);
CREATE INDEX IF NOT EXISTS idx_domain_suspensions_domain ON domain_suspensions(domain_id);
"#;

/// F-052: create the suspension columns + history table if absent. Idempotent;
/// lets integration tests prepare a scratch database without hand-applying 006.
pub async fn ensure_suspension_schema(client: &Client) -> DbResult<()> {
    // Serialise concurrent CREATE TABLE IF NOT EXISTS (pg_type race).
    client.batch_execute("BEGIN").await?;
    client
        .batch_execute("SELECT pg_advisory_xact_lock(7146202302)")
        .await?;
    match client.batch_execute(SUSPENSION_SCHEMA_SQL).await {
        Ok(_) => {
            client.batch_execute("COMMIT").await?;
            Ok(())
        }
        Err(e) => {
            let _ = client.batch_execute("ROLLBACK").await;
            Err(e.into())
        }
    }
}

/// Migration 010: per-domain plan limits on `mail_domains`. Idempotent and
/// serialised, so scratch/test stores need no hand-applied migration and
/// concurrent callers never race the ADD COLUMN.
pub async fn ensure_plan_limit_schema(client: &Client) -> DbResult<()> {
    client.batch_execute("BEGIN").await?;
    client
        .batch_execute("SELECT pg_advisory_xact_lock(7146202310)")
        .await?;
    match client
        .batch_execute(
            "ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS max_mailboxes INTEGER NOT NULL DEFAULT 5;
             ALTER TABLE mail_domains ADD COLUMN IF NOT EXISTS disk_quota_mb BIGINT NOT NULL DEFAULT 10240;",
        )
        .await
    {
        Ok(_) => {
            client.batch_execute("COMMIT").await?;
            Ok(())
        }
        Err(e) => {
            let _ = client.batch_execute("ROLLBACK").await;
            Err(e.into())
        }
    }
}

/// Read the current suspension state for a domain (DB = source of truth).
pub async fn get_suspension_by_domain(
    client: &Client,
    domain: &str,
) -> DbResult<Option<SuspensionState>> {
    let row = client
        .query_opt(
            "SELECT outbound_suspended, suspend_reason, suspend_trigger, suspend_at,
                    auto_unsuspend_at, suspension_count
             FROM mail_domains WHERE domain = $1",
            &[&domain],
        )
        .await?;
    Ok(row.map(|r| SuspensionState {
        outbound_suspended: r.get(0),
        suspend_reason: r.get(1),
        suspend_trigger: r.get(2),
        suspend_at: r.get(3),
        auto_unsuspend_at: r.get(4),
        suspension_count: r.get(5),
    }))
}

/// Load the suspension state for every domain, keyed by domain name.
pub async fn list_suspension_states(
    client: &Client,
) -> DbResult<std::collections::HashMap<String, SuspensionState>> {
    let rows = client
        .query(
            "SELECT domain, outbound_suspended, suspend_reason, suspend_trigger, suspend_at,
                    auto_unsuspend_at, suspension_count
             FROM mail_domains",
            &[],
        )
        .await?;
    let mut out = std::collections::HashMap::new();
    for r in &rows {
        out.insert(
            r.get::<_, String>(0),
            SuspensionState {
                outbound_suspended: r.get(1),
                suspend_reason: r.get(2),
                suspend_trigger: r.get(3),
                suspend_at: r.get(4),
                auto_unsuspend_at: r.get(5),
                suspension_count: r.get(6),
            },
        );
    }
    Ok(out)
}

/// Returns the suspension reason when the domain's outbound is currently
/// suspended — the check the outbound path gates on. `None` means not suspended.
pub async fn is_domain_suspended(client: &Client, domain: &str) -> DbResult<Option<String>> {
    let row = client
        .query_opt(
            "SELECT suspend_reason FROM mail_domains
             WHERE domain = $1 AND outbound_suspended = TRUE",
            &[&domain],
        )
        .await?;
    Ok(row.map(|r| {
        r.get::<_, Option<String>>(0)
            .unwrap_or_else(|| "outbound suspended by auto-suspend".to_string())
    }))
}

/// Apply an auto-suspension: flip the mail_domains flag + bookkeeping and append
/// a history row carrying the stats snapshot and prior count.
pub async fn apply_suspension(
    client: &Client,
    domain: &str,
    trigger: &str,
    reason: &str,
    auto_unsuspend_at: Option<DateTime<Utc>>,
    stats_snapshot: &serde_json::Value,
    prior_count: i32,
) -> DbResult<()> {
    client
        .execute(
            "UPDATE mail_domains
             SET outbound_suspended = TRUE, suspend_reason = $2, suspend_trigger = $3,
                 suspend_at = NOW(), auto_unsuspend_at = $4,
                 suspension_count = suspension_count + 1
             WHERE domain = $1",
            &[&domain, &reason, &trigger, &auto_unsuspend_at],
        )
        .await?;
    client
        .execute(
            "INSERT INTO domain_suspensions
                 (domain_id, trigger, stats_snapshot, prior_suspension_count, auto_unsuspend_at)
             SELECT id, $2, $3, $4, $5 FROM mail_domains WHERE domain = $1",
            &[&domain, &trigger, &stats_snapshot, &prior_count, &auto_unsuspend_at],
        )
        .await?;
    Ok(())
}

/// Clear the suspension flag and close the open history rows.
pub async fn clear_suspension(client: &Client, domain: &str, reason: &str) -> DbResult<()> {
    client
        .execute(
            "UPDATE mail_domains
             SET outbound_suspended = FALSE, suspend_reason = NULL, suspend_trigger = NULL,
                 auto_unsuspend_at = NULL
             WHERE domain = $1",
            &[&domain],
        )
        .await?;
    client
        .execute(
            "UPDATE domain_suspensions SET unsuspended_at = NOW(), unsuspend_reason = $2
             WHERE unsuspended_at IS NULL
               AND domain_id = (SELECT id FROM mail_domains WHERE domain = $1)",
            &[&domain, &reason],
        )
        .await?;
    Ok(())
}

/// Suspension history for a domain, newest first, as SuspensionRecord-shaped JSON
/// (the shape the admin panel reads).
pub async fn list_suspension_history(
    client: &Client,
    domain: &str,
) -> DbResult<Vec<serde_json::Value>> {
    let rows = client
        .query(
            "SELECT s.id::text, s.trigger, s.stats_snapshot, s.prior_suspension_count,
                    s.suspended_at, s.auto_unsuspend_at, s.unsuspended_at, s.unsuspend_reason
             FROM domain_suspensions s
             JOIN mail_domains d ON d.id = s.domain_id
             WHERE d.domain = $1
             ORDER BY s.suspended_at DESC",
            &[&domain],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let suspended_at: DateTime<Utc> = r.get(4);
            let auto: Option<DateTime<Utc>> = r.get(5);
            let uns: Option<DateTime<Utc>> = r.get(6);
            let snap: serde_json::Value = r.get(2);
            serde_json::json!({
                "id": r.get::<_, String>(0),
                "domain": domain,
                "trigger": r.get::<_, String>(1),
                "stats_snapshot": snap,
                "prior_suspension_count": r.get::<_, i32>(3),
                "suspended_at": suspended_at.to_rfc3339(),
                "auto_unsuspend_at": auto.map(|t| t.to_rfc3339()),
                "unsuspended_at": uns.map(|t| t.to_rfc3339()),
                "unsuspend_reason": r.get::<_, Option<String>>(7),
            })
        })
        .collect())
}

/// Hydrate the in-memory suspension mirror from the DB (call on startup). Keeps
/// the mirror from disagreeing with the source of truth after a restart.
pub async fn refresh_suspension_mirror(
    client: &Client,
    state: &crate::state::AppState,
) -> DbResult<()> {
    let states = list_suspension_states(client).await?;
    let mut domains = state.domains.write().unwrap();
    for d in domains.values_mut() {
        if let Some(s) = states.get(&d.domain_name) {
            d.outbound_suspended = s.outbound_suspended;
            d.suspend_reason = s.suspend_reason.clone();
            d.suspend_trigger = s.suspend_trigger.clone();
            d.auto_unsuspend_at = s.auto_unsuspend_at.map(|t| t.to_rfc3339());
            d.suspension_count = s.suspension_count;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dkim_placeholder_detection() {
        assert!(dkim_key_is_placeholder(""));
        assert!(dkim_key_is_placeholder("MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA0DemoPublicKey..."));
        assert!(!dkim_key_is_placeholder(&"A".repeat(392)));
    }

    #[test]
    fn hash_password_format_and_verify_roundtrip() {
        let hashed = hash_password("hunter2").unwrap();
        assert!(hashed.starts_with("{BLF-CRYPT}"));
        assert!(verify_password("hunter2", &hashed).unwrap());
        assert!(!verify_password("wrong", &hashed).unwrap());
    }
}
