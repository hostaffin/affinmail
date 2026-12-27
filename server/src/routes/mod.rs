pub mod admin;
pub mod api_keys;
pub mod auth;
pub mod batch;
pub mod client;
pub mod domain;
pub mod health;
pub mod import_mail;
pub mod infra;
pub mod provision;
pub mod security;

pub fn db_error<E: std::fmt::Display>(e: E) -> &'static str {
    eprintln!("database error: {e}");
    "database error"
}

pub fn valid_domain_name(d: &str) -> bool {
    let d = d.trim_end_matches('.');
    d.len() <= 253
        && d.contains('.')
        && !d.contains("..")
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

pub fn valid_email_address(e: &str) -> bool {
    let Some((local, domain)) = e.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && !local.contains('@')
        && local.chars().all(|c| {
            c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c)
        })
        && valid_domain_name(domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_rules() {
        assert!(valid_domain_name("example.com"));
        assert!(valid_domain_name("mail.affinmail.local"));
        assert!(!valid_domain_name(""));
        assert!(!valid_domain_name("localhost"));
        assert!(!valid_domain_name("../etc/passwd"));
        assert!(!valid_domain_name("bad-.example.com"));
        assert!(!valid_domain_name("a..b.com"));

        assert!(valid_email_address("user@example.com"));
        assert!(valid_email_address("user+tag@sub.example.com"));
        assert!(!valid_email_address("user"));
        assert!(!valid_email_address("@example.com"));
        assert!(!valid_email_address("user@"));
        assert!(!valid_email_address("a@b@example.com"));
        assert!(!valid_email_address("user name@example.com"));
        assert!(!valid_email_address("user@../evil"));
    }
}
