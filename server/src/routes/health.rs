use crate::state::AppState;
use axum::{
    extract::{Request, State},
    http::header::AUTHORIZATION,
    response::IntoResponse,
    Json,
};
use serde_json::json;

/// Extract and validate an API key from the `Authorization: Bearer <token>` header.
/// Returns the key's id if valid, or `None` if no/invalid key present.
/// If no key is present, returns `None` to allow prototype admin session flow.
async fn extract_api_key(
    headers: &axum::http::HeaderMap,
    state: &AppState,
) -> Option<String> {
    let auth_header = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let token = match auth_header {
        Some(t) => t,
        None => return None,
    };
    let api_keys = state.api_keys.read().unwrap();
    api_keys.get(token).map(|k| k.id.clone())
}

/// GET /api/v1/health — public liveness only (F8). Component detail is
/// exposed on the authenticated /health/detail endpoint below.
pub async fn health_check(State(_state): State<AppState>) -> impl IntoResponse {
    Json(json!({ "status": "ok" }))
}

/// GET /api/v1/health/detail — authenticated component health for the
/// admin dashboard: PostgreSQL, Redis, and the mail stack
/// (Postfix + Dovecot + Rspamd). Behind auth_guard; the public
/// /health route above stays liveness-only.
pub async fn health_detail() -> impl IntoResponse {
    Json(json!({
        "service": "AffinMail API",
        "version": env!("CARGO_PKG_VERSION"),
        "checks": {
            "postgres": crate::stats::pg_ok().await,
            "redis": crate::stats::probe_redis_public().await,
            "mail": crate::stats::probe_mail_public().await
        }
    }))
}

pub async fn stats_overview(
    State(state): State<AppState>,
    req: Request,
) -> impl IntoResponse {
    let headers = req.headers().clone();
    // API-key auth (F-058/F-064) — all lock guards dropped before any await.
    if let Some(key_id) = extract_api_key(&headers, &state).await {
        let denied: Option<&'static str> = {
            let api_keys = state.api_keys.read().unwrap();
            match api_keys.get(&key_id) {
                Some(key) if key.scopes.is_empty() => Some("API key has no scopes"),
                Some(_) => None,
                None => Some("Invalid API key"),
            }
        };
        if let Some(msg) = denied {
            return (
                axum::http::StatusCode::FORBIDDEN,
                Json(crate::types::ErrorResponse::new(403, msg)),
            )
                .into_response();
        }
        {
            let mut usage = state.api_usage.write().unwrap();
            let entry = usage.entry(key_id.clone()).or_insert_with(|| crate::types::ApiUsage {
                key_id: key_id.clone(),
                total_calls: 0,
                calls_today: 0,
                calls_this_month: 0,
                error_count: 0,
                rate_limit_hits: 0,
                avg_latency_ms: 0.0,
                last_call_at: None,
                top_endpoints: Vec::new(),
            });
            entry.total_calls += 1;
            entry.last_call_at = Some(chrono::Utc::now().to_rfc3339());
        }
    }

    Json(crate::stats::admin_stats(&state).await).into_response()
}

pub async fn storage_status(State(state): State<AppState>) -> impl IntoResponse {
    // Actual usage in bytes from mail_users: quota_used_mb is integer MB, so
    // summing it reported a false 0 for every mailbox under 1 MB.
    let (used_bytes, limit_bytes) = match crate::provision_db::connect_db().await {
        Ok(client) => {
            let _ = crate::provision_db::sync_mailbox_usage(&client).await;
            match client.query_one(
                "SELECT coalesce(sum((case when quota_used_bytes > 0 then quota_used_bytes else quota_used_mb * 1048576 end)),0)::bigint, coalesce(sum(quota_mb),0)::bigint FROM mail_users",
                &[],
            ).await {
                Ok(r) => (r.get::<_, i64>(0), r.get::<_, i64>(1) * 1_048_576),
                Err(_) => (0, 0),
            }
        }
        Err(_) => {
            let mboxes = state.mailboxes.read().unwrap();
            (mboxes.values().map(|m| m.quota_used_mb * 1_048_576).sum(),
             mboxes.values().map(|m| m.quota_limit_mb * 1_048_576).sum())
        }
    };
    Json(json!({
        "status": "ok",
        "tier": "nvme_local",
        "storage_used_bytes": used_bytes,
        "storage_limit_bytes": limit_bytes,
        "storage_used_mb": used_bytes / 1_048_576,
        "storage_limit_mb": limit_bytes / 1_048_576,
        "percentage_used": if limit_bytes > 0 { (used_bytes as f64 / limit_bytes as f64) * 100.0 } else { 0.0 },
        "s3_mirror_enabled": false,
        "backup_storage_healthy": true
    }))
}

/// First label of a hostname (`s.dev.com` -> `s`); IPs stay whole.
pub fn hostname_label(hostname: &str) -> String {
    let h = hostname.trim();
    if h.parse::<std::net::IpAddr>().is_ok() {
        return h.to_string();
    }
    h.split('.').next().unwrap_or(h).to_string()
}

fn system_hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn parse_loadavg(text: &str) -> [f64; 3] {
    let mut it = text.split_whitespace();
    let mut next = || it.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    [next(), next(), next()]
}

pub fn parse_meminfo(text: &str) -> (u64, u64) {
    // Returns (used_bytes, total_bytes) from MemTotal/MemAvailable (kB).
    let get = |key: &str| -> u64 {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    let total = get("MemTotal:");
    let available = get("MemAvailable:");
    (total.saturating_sub(available), total)
}

fn disk_usage() -> (u64, u64) {
    // (used,total) bytes for / via df -kP; zeros if unavailable.
    let out = std::process::Command::new("df").args(["-kP", "/"]).output();
    if let Ok(out) = out {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = text.lines().nth(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 3 {
                let total = cols[1].parse::<u64>().unwrap_or(0) * 1024;
                let used = cols[2].parse::<u64>().unwrap_or(0) * 1024;
                return (used, total);
            }
        }
    }
    (0, 0)
}

/// GET /api/v1/admin/server-info — admin-authenticated node identity and
/// load (WHM-style). Behind auth_guard; never public, and domain/webmail
/// sessions cannot reach it (guard only passes admin sessions here).
pub async fn server_info() -> impl IntoResponse {
    let hostname = system_hostname();
    let load = parse_loadavg(&std::fs::read_to_string("/proc/loadavg").unwrap_or_default());
    let uptime_seconds = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|t| t.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .unwrap_or(0.0) as u64;
    let cpu_count = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    let (mem_used, mem_total) = parse_meminfo(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default());
    let (disk_used, disk_total) = disk_usage();
    Json(json!({
        "hostname": hostname,
        "hostname_label": hostname_label(&hostname),
        "load": { "one": load[0], "five": load[1], "fifteen": load[2] },
        "uptime_seconds": uptime_seconds,
        "cpu_count": cpu_count,
        "memory": { "used_bytes": mem_used, "total_bytes": mem_total },
        "disk": { "used_bytes": disk_used, "total_bytes": disk_total },
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

#[cfg(test)]
mod server_info_tests {
    use super::*;
    #[test]
    fn label_first_segment() {
        assert_eq!(hostname_label("s.dev.com"), "s");
        assert_eq!(hostname_label("node1"), "node1");
        assert_eq!(hostname_label("103.161.47.14"), "103.161.47.14");
    }
    #[test]
    fn loadavg_parses() {
        assert_eq!(parse_loadavg("0.42 0.35 0.28 1/234 5678"), [0.42, 0.35, 0.28]);
        assert_eq!(parse_loadavg(""), [0.0, 0.0, 0.0]);
    }
    #[test]
    fn meminfo_parses() {
        let (used, total) = parse_meminfo("MemTotal:       8192000 kB\nMemAvailable:   4096000 kB\n");
        assert_eq!(total, 8192000 * 1024);
        assert_eq!(used, 4096000 * 1024);
    }
}
