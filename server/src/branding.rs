//! Per-organization (per-domain) branding, Google Workspace style.
//! Workspace Admin (2083) sets brand name / logo / favicon / footer for
//! its own domain; that domain's webmail users see it after login.
//! Images are stored as validated data URLs (<=512KB) in Postgres —
//! no filesystem path to secure, and the same row serves every surface.

use base64::Engine;
use serde::Serialize;
use tokio_postgres::Client;

pub const MAX_IMAGE_BYTES: usize = 512 * 1024;
pub const DEFAULT_BRAND_NAME: &str = "AffinMail";

#[derive(Debug, Clone, Serialize, Default)]
pub struct Branding {
    pub brand_name: Option<String>,
    pub logo: Option<String>,
    pub favicon: Option<String>,
    pub footer_text: Option<String>,
}

impl Branding {
    /// What clients render: custom values, AffinMail defaults otherwise.
    pub fn effective_name(&self) -> &str {
        self.brand_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_BRAND_NAME)
    }
    pub fn is_custom(&self) -> bool {
        self.brand_name.is_some()
            || self.logo.is_some()
            || self.favicon.is_some()
            || self.footer_text.is_some()
    }
}

pub async fn ensure_table(client: &Client) -> Result<(), String> {
    client
        .execute(
            "CREATE TABLE IF NOT EXISTS domain_branding (
                domain_id integer PRIMARY KEY REFERENCES mail_domains(id) ON DELETE CASCADE,
                brand_name text,
                logo_data text,
                favicon_data text,
                footer_text text,
                updated_at timestamptz NOT NULL DEFAULT now()
            )",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn get_for_domain(client: &Client, domain_id: i32) -> Result<Branding, String> {
    ensure_table(client).await?;
    let row = client
        .query_opt(
            "SELECT brand_name, logo_data, favicon_data, footer_text
             FROM domain_branding WHERE domain_id = $1",
            &[&domain_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(match row {
        Some(r) => Branding {
            brand_name: r.get(0),
            logo: r.get(1),
            favicon: r.get(2),
            footer_text: r.get(3),
        },
        None => Branding::default(),
    })
}

/// Branding for a mailbox email's domain (webmail after login).
pub async fn get_for_email_domain(client: &Client, email: &str) -> Result<Branding, String> {
    let domain = email.rsplit('@').next().unwrap_or("").trim().to_lowercase();
    if domain.is_empty() || !email.contains('@') {
        return Ok(Branding::default());
    }
    ensure_table(client).await?;
    let row = client
        .query_opt(
            "SELECT b.brand_name, b.logo_data, b.favicon_data, b.footer_text
             FROM domain_branding b JOIN mail_domains d ON d.id = b.domain_id
             WHERE lower(d.domain) = $1",
            &[&domain],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(match row {
        Some(r) => Branding {
            brand_name: r.get(0),
            logo: r.get(1),
            favicon: r.get(2),
            footer_text: r.get(3),
        },
        None => Branding::default(),
    })
}

pub async fn set_for_domain(
    client: &Client,
    domain_id: i32,
    b: &Branding,
) -> Result<(), String> {
    ensure_table(client).await?;
    client
        .execute(
            "INSERT INTO domain_branding (domain_id, brand_name, logo_data, favicon_data, footer_text, updated_at)
             VALUES ($1, $2, $3, $4, $5, now())
             ON CONFLICT (domain_id) DO UPDATE SET
               brand_name = EXCLUDED.brand_name,
               logo_data = EXCLUDED.logo_data,
               favicon_data = EXCLUDED.favicon_data,
               footer_text = EXCLUDED.footer_text,
               updated_at = now()",
            &[&domain_id, &b.brand_name, &b.logo, &b.favicon, &b.footer_text],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn reset_for_domain(client: &Client, domain_id: i32) -> Result<(), String> {
    ensure_table(client).await?;
    client
        .execute(
            "DELETE FROM domain_branding WHERE domain_id = $1",
            &[&domain_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Validate an uploaded image data URL. Accepts png/jpeg/svg (+ico for
/// favicon), checks decoded size and magic bytes / SVG safety so a
/// renamed script or HTML file cannot be stored and later rendered.
pub fn validate_image_data_url(value: &str, allow_ico: bool) -> Result<String, String> {
    let (meta, b64) = value
        .split_once(',')
        .ok_or("image must be a data URL")?;
    let mime = meta
        .strip_prefix("data:")
        .and_then(|m| m.strip_suffix(";base64"))
        .ok_or("image must be a base64 data URL")?
        .trim()
        .to_lowercase();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|_| "image data is not valid base64")?;
    if bytes.is_empty() {
        return Err("image is empty".into());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("image is larger than 512 KB".into());
    }
    let ok = match mime.as_str() {
        "image/png" => bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/x-icon" | "image/vnd.microsoft.icon" => {
            allow_ico && bytes.starts_with(&[0x00, 0x00, 0x01, 0x00])
        }
        "image/svg+xml" => {
            let text = String::from_utf8_lossy(&bytes).to_lowercase();
            text.contains("<svg")
                && !text.contains("<script")
                && !text.contains("<foreignobject")
                && !text.contains("javascript:")
                && !text.contains("onload=")
                && !text.contains("onerror=")
                && !text.contains("onclick=")
        }
        _ => false,
    };
    if !ok {
        return Err(if allow_ico {
            "favicon must be a PNG, JPG, SVG or ICO image up to 512 KB".into()
        } else {
            "logo must be a PNG, JPG or SVG image up to 512 KB".into()
        });
    }
    // Re-emit with the normalised mime so stored values are canonical.
    Ok(format!(
        "data:{};base64,{}",
        mime,
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

/// Validate + normalise a full branding payload from Workspace Admin.
pub fn validate_branding(input: Branding) -> Result<Branding, String> {
    let clean = |v: Option<String>, max: usize, label: &str| -> Result<Option<String>, String> {
        match v {
            None => Ok(None),
            Some(s) => {
                let t = s.trim().to_string();
                if t.is_empty() {
                    Ok(None)
                } else if t.chars().count() > max {
                    Err(format!("{label} is too long (max {max} characters)"))
                } else {
                    Ok(Some(t))
                }
            }
        }
    };
    Ok(Branding {
        brand_name: clean(input.brand_name, 80, "brand name")?,
        logo: match input.logo {
            Some(v) if !v.trim().is_empty() => Some(validate_image_data_url(v.trim(), false)?),
            _ => None,
        },
        favicon: match input.favicon {
            Some(v) if !v.trim().is_empty() => Some(validate_image_data_url(v.trim(), true)?),
            _ => None,
        },
        footer_text: clean(input.footer_text, 300, "footer text")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_url(mime: &str, bytes: &[u8]) -> String {
        format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    }

    #[test]
    fn accepts_png_and_svg() {
        let png = data_url("image/png", &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2]);
        assert!(validate_image_data_url(&png, false).is_ok());
        let svg = data_url("image/svg+xml", b"<svg xmlns='http://www.w3.org/2000/svg'></svg>");
        assert!(validate_image_data_url(&svg, false).is_ok());
    }

    #[test]
    fn rejects_script_svg_and_fake_png() {
        let evil = data_url("image/svg+xml", b"<svg onload=alert(1)></svg>");
        assert!(validate_image_data_url(&evil, false).is_err());
        let fake = data_url("image/png", b"<html>not a png</html>");
        assert!(validate_image_data_url(&fake, false).is_err());
        let html = data_url("text/html", b"<script>alert(1)</script>");
        assert!(validate_image_data_url(&html, true).is_err());
    }

    #[test]
    fn ico_only_for_favicon_and_size_cap() {
        let ico = data_url("image/x-icon", &[0, 0, 1, 0, 1, 0]);
        assert!(validate_image_data_url(&ico, true).is_ok());
        assert!(validate_image_data_url(&ico, false).is_err());
        let mut big = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        big.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(validate_image_data_url(&data_url("image/png", &big), false).is_err());
    }

    #[test]
    fn defaults_and_length_limits() {
        let b = validate_branding(Branding {
            brand_name: Some("  Acme Mail ".into()),
            footer_text: Some("  ".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(b.effective_name(), "Acme Mail");
        assert_eq!(b.footer_text, None);
        assert_eq!(Branding::default().effective_name(), "AffinMail");
        assert!(validate_branding(Branding {
            brand_name: Some("x".repeat(81)),
            ..Default::default()
        })
        .is_err());
    }
}
