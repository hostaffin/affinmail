//! Plan-limit enforcement shared by every mailbox-creation path.
//!
//! Limits are the domain's own persisted overrides on `mail_domains`
//! (`max_mailboxes`, `disk_quota_mb`) — the domain-local fields that mirror
//! `types::Domain` and are seeded from the plan when the domain is created.
//! Usage counts from `mail_users`, the table every creation path writes.

use serde::Serialize;
use serde_json::json;
use tokio_postgres::Client;

use crate::provision_db::DbResult;

/// Machine-readable deny reasons.
pub const REASON_MAILBOXES: &str = "mailbox_limit";
pub const REASON_STORAGE: &str = "storage_limit";

const BYTES_PER_MB: i64 = 1_048_576;

/// Current usage and limits for one mail domain.
#[derive(Debug, Clone, Serialize)]
pub struct PlanUsage {
    pub mailboxes_used: i64,
    pub mailboxes_limit: i64,
    /// Actual bytes in use (quota_used_bytes / quota_used_mb), not allocated.
    pub storage_used_bytes: i64,
    /// Sum of allocated mailbox quotas; the creation check gates on this so
    /// a domain cannot over-commit its disk quota.
    pub storage_allocated_bytes: i64,
    pub storage_limit_bytes: i64,
}

/// Result of a pre-creation limit check. Nothing is written when denied.
#[derive(Debug, Clone)]
pub struct PlanDecision {
    pub usage: PlanUsage,
    /// `Some(REASON_*)` when the request must be rejected.
    pub deny: Option<&'static str>,
    pub message: String,
}

/// Usage + limits for one mail domain (used by the :2083 overview).
pub async fn domain_usage(client: &Client, domain_id: i32) -> DbResult<PlanUsage> {
    crate::provision_db::ensure_plan_limit_schema(client).await?;
    let limits = client
        .query_opt(
            "SELECT max_mailboxes::bigint, disk_quota_mb::bigint
             FROM mail_domains WHERE id = $1",
            &[&domain_id],
        )
        .await?;
    let (mailboxes_limit, storage_limit_mb) = match limits {
        Some(r) => (r.get::<_, i64>(0), r.get::<_, i64>(1)),
        None => return Err(format!("mail domain {domain_id} not found").into()),
    };
    // Actual usage from mail_users quota_used_*; allocated kept separately.
    crate::provision_db::ensure_domain_settings_schema(client).await?;
    let _ = crate::provision_db::sync_mailbox_usage(client).await;
    let usage = client
        .query_one(
            "SELECT count(*)::bigint, coalesce(sum(quota_mb), 0)::bigint,
                    coalesce(sum((case when quota_used_bytes > 0 then quota_used_bytes else quota_used_mb * 1048576 end)), 0)::bigint
             FROM mail_users WHERE domain_id = $1",
            &[&domain_id],
        )
        .await?;
    let allocated_mb: i64 = usage.get(1);
    Ok(PlanUsage {
        mailboxes_used: usage.get(0),
        mailboxes_limit,
        storage_used_bytes: usage.get(2),
        storage_allocated_bytes: allocated_mb * BYTES_PER_MB,
        storage_limit_bytes: storage_limit_mb * BYTES_PER_MB,
    })
}

/// Decide whether one more mailbox with `requested_quota_mb` is allowed.
pub async fn check_domain_limits(
    client: &Client,
    domain_id: i32,
    requested_quota_mb: i64,
) -> DbResult<PlanDecision> {
    let usage = domain_usage(client, domain_id).await?;
    if usage.mailboxes_used >= usage.mailboxes_limit {
        return Ok(PlanDecision {
            message: format!(
                "Plan allows {} mailboxes; this domain already has {}.",
                usage.mailboxes_limit, usage.mailboxes_used
            ),
            deny: Some(REASON_MAILBOXES),
            usage,
        });
    }
    let after = usage
        .storage_allocated_bytes
        .saturating_add(requested_quota_mb.max(0).saturating_mul(BYTES_PER_MB));
    if after > usage.storage_limit_bytes {
        return Ok(PlanDecision {
            message: format!(
                "Plan allows {} MB storage; this domain would use {} MB.",
                usage.storage_limit_bytes / BYTES_PER_MB,
                after / BYTES_PER_MB
            ),
            deny: Some(REASON_STORAGE),
            usage,
        });
    }
    Ok(PlanDecision {
        deny: None,
        message: String::new(),
        usage,
    })
}

/// 409 body contract for a rejected creation.
pub fn rejection(reason: &str, message: &str) -> serde_json::Value {
    let limit = if reason == REASON_STORAGE { "storage" } else { "mailboxes" };
    json!({ "error": "plan_limit", "limit": limit, "message": message })
}
