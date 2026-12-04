//! :2083 domain panel data layer (post-migration batch 4,
//! BATCH7-DESIGN.md): domain owners + domain API keys.

use tokio_postgres::Client;

pub async fn ensure_tables(client: &Client) -> Result<(), String> {
    client
        .execute(
            "CREATE TABLE IF NOT EXISTS domain_owners (
                domain_id integer PRIMARY KEY REFERENCES mail_domains(id) ON DELETE CASCADE,
                email text NOT NULL,
                password_hash text NOT NULL,
                created_at timestamptz NOT NULL DEFAULT now()
            )",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
    client
        .execute(
            "CREATE TABLE IF NOT EXISTS domain_api_keys (
                id serial PRIMARY KEY,
                domain_id integer NOT NULL REFERENCES mail_domains(id) ON DELETE CASCADE,
                name text NOT NULL DEFAULT '',
                key_hash text UNIQUE NOT NULL,
                created_at timestamptz NOT NULL DEFAULT now(),
                last_used_at timestamptz
            )",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn set_owner(
    client: &Client,
    domain_id: i32,
    email: &str,
    password: &str,
) -> Result<(), String> {
    ensure_tables(client).await?;
    let hash = bcrypt::hash(password, 10).map_err(|e| e.to_string())?;
    client
        .execute(
            "INSERT INTO domain_owners (domain_id, email, password_hash) VALUES ($1, $2, $3)
             ON CONFLICT (domain_id) DO UPDATE SET email = EXCLUDED.email, password_hash = EXCLUDED.password_hash",
            &[&domain_id, &email, &hash],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Provisioning email of a domain owner, if one has been set.
pub async fn owner_email(client: &Client, domain_id: i32) -> Option<String> {
    ensure_tables(client).await.ok()?;
    let row = client
        .query_opt(
            "SELECT email FROM domain_owners WHERE domain_id = $1",
            &[&domain_id],
        )
        .await
        .ok()??;
    Some(row.get(0))
}

/// A one-time temporary owner password: 20 chars from a CSPRNG, with at
/// least one lowercase, uppercase, digit and symbol. Shown once to the admin;
/// only the bcrypt hash is ever persisted and the plaintext is never logged.
pub fn generate_temp_password() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    const CLASSES: [&[u8]; 4] = [
        b"abcdefghijkmnpqrstuvwxyz",
        b"ABCDEFGHJKLMNPQRSTUVWXYZ",
        b"23456789",
        b"!@#$%^&*-_=+",
    ];
    let all: Vec<u8> = CLASSES.iter().flat_map(|c| c.iter().copied()).collect();
    let rng = SystemRandom::new();
    let mut out: Vec<u8> = Vec::with_capacity(20);
    let mut b = [0u8; 1];
    for class in CLASSES {
        rng.fill(&mut b).expect("csprng unavailable");
        out.push(class[b[0] as usize % class.len()]);
    }
    while out.len() < 20 {
        rng.fill(&mut b).expect("csprng unavailable");
        out.push(all[b[0] as usize % all.len()]);
    }
    for i in (1..out.len()).rev() {
        rng.fill(&mut b).expect("csprng unavailable");
        let j = b[0] as usize % (i + 1);
        out.swap(i, j);
    }
    String::from_utf8(out).expect("ascii password")
}

/// Result of provisioning a domain owner.
pub struct OwnerProvision {
    pub email: String,
    /// Present only when a fresh credential was just created; shown once.
    pub temporary_password: Option<String>,
    /// True when an owner already existed and was left untouched.
    pub owner_exists: bool,
}

fn resolve_owner_email(email: Option<&str>, domain: &str) -> String {
    email
        .map(|e| e.trim())
        .filter(|e| !e.is_empty())
        .map(|e| e.to_string())
        .unwrap_or_else(|| format!("owner@{domain}"))
}

/// Create the :2083 owner for a domain unless one already exists. Never
/// overwrites: an existing owner row is left in place and no credential is
/// returned. `email` defaults to owner@<domain>; `password` is generated when
/// absent.
pub async fn ensure_owner(
    client: &Client,
    domain_id: i32,
    domain: &str,
    email: Option<&str>,
    password: Option<&str>,
) -> Result<OwnerProvision, String> {
    ensure_tables(client).await?;
    if let Some(existing) = owner_email(client, domain_id).await {
        return Ok(OwnerProvision {
            email: existing,
            temporary_password: None,
            owner_exists: true,
        });
    }
    let email = resolve_owner_email(email, domain);
    let temp = match password {
        Some(p) if !p.trim().is_empty() => p.to_string(),
        _ => generate_temp_password(),
    };
    if temp.len() < 10 {
        return Err("owner password must be at least 10 characters".to_string());
    }
    set_owner(client, domain_id, &email, &temp).await?;
    Ok(OwnerProvision {
        email,
        temporary_password: Some(temp),
        owner_exists: false,
    })
}

/// Admin set/reset of a domain owner. Always writes; returns the one-time
/// credential to show back to the admin exactly once.
pub async fn reset_owner(
    client: &Client,
    domain_id: i32,
    domain: &str,
    email: Option<&str>,
    password: Option<&str>,
) -> Result<(String, String), String> {
    ensure_tables(client).await?;
    let email = resolve_owner_email(email, domain);
    let temp = match password {
        Some(p) if !p.trim().is_empty() => p.to_string(),
        _ => generate_temp_password(),
    };
    if temp.len() < 10 {
        return Err("owner password must be at least 10 characters".to_string());
    }
    set_owner(client, domain_id, &email, &temp).await?;
    Ok((email, temp))
}

/// Verify owner credentials; returns (domain_id, domain name).
pub async fn verify_owner(
    client: &Client,
    email: &str,
    password: &str,
) -> Option<(i32, String)> {
    ensure_tables(client).await.ok()?;
    let row = client
        .query_opt(
            "SELECT o.domain_id, o.password_hash, d.domain FROM domain_owners o
             JOIN mail_domains d ON d.id = o.domain_id WHERE o.email = $1",
            &[&email],
        )
        .await
        .ok()?;
    // F2: always run one bcrypt verify, even for an unknown email.
    let (hash, resolved) = match row {
        Some(r) => (
            r.get::<_, String>(1),
            Some((r.get::<_, i32>(0), r.get::<_, String>(2))),
        ),
        None => (
            crate::panel_auth::DUMMY_BCRYPT_HASH.to_string(),
            None,
        ),
    };
    let ok = bcrypt::verify(password, &hash).unwrap_or(false);
    match (ok, resolved) {
        (true, Some(v)) => Some(v),
        _ => None,
    }
}

pub fn hash_api_key(raw: &str) -> String {
    use ring::digest::{digest, SHA256};
    digest(&SHA256, raw.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Create a key; returns (id, raw key). The raw key is shown once.
pub async fn create_api_key(
    client: &Client,
    domain_id: i32,
    name: &str,
) -> Result<(i32, String), String> {
    ensure_tables(client).await?;
    let raw = format!(
        "affkey_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let row = client
        .query_one(
            "INSERT INTO domain_api_keys (domain_id, name, key_hash) VALUES ($1, $2, $3) RETURNING id",
            &[&domain_id, &name, &hash_api_key(&raw)],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok((row.get(0), raw))
}

/// Verify a raw API key; returns (domain_id, domain name) and stamps use.
pub async fn verify_api_key(client: &Client, raw: &str) -> Option<(i32, String)> {
    ensure_tables(client).await.ok()?;
    let row = client
        .query_opt(
            "SELECT k.domain_id, d.domain FROM domain_api_keys k
             JOIN mail_domains d ON d.id = k.domain_id WHERE k.key_hash = $1",
            &[&hash_api_key(raw)],
        )
        .await
        .ok()??;
    let domain_id: i32 = row.get(0);
    let _ = client
        .execute(
            "UPDATE domain_api_keys SET last_used_at = now() WHERE key_hash = $1",
            &[&hash_api_key(raw)],
        )
        .await;
    Some((domain_id, row.get(1)))
}

pub async fn list_api_keys(
    client: &Client,
    domain_id: i32,
) -> Result<Vec<(i32, String, String, Option<String>)>, String> {
    ensure_tables(client).await?;
    let rows = client
        .query(
            "SELECT id, name, created_at::text, last_used_at::text FROM domain_api_keys WHERE domain_id = $1 ORDER BY id",
            &[&domain_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect())
}

pub async fn delete_api_key(client: &Client, domain_id: i32, key_id: i32) -> Result<bool, String> {
    ensure_tables(client).await?;
    let n = client
        .execute(
            "DELETE FROM domain_api_keys WHERE id = $1 AND domain_id = $2",
            &[&key_id, &domain_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_password_shape_and_uniqueness() {
        let a = generate_temp_password();
        let b = generate_temp_password();
        assert!(a.len() >= 16, "length {}", a.len());
        assert!(a.chars().any(|c| c.is_ascii_lowercase()), "lowercase");
        assert!(a.chars().any(|c| c.is_ascii_uppercase()), "uppercase");
        assert!(a.chars().any(|c| c.is_ascii_digit()), "digit");
        assert!(a.chars().any(|c| !c.is_ascii_alphanumeric()), "symbol");
        assert_ne!(a, b, "generator must not repeat");
    }
}
