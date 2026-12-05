use crate::stats::parse_bounce_kind;
use std::collections::HashMap;

/// Blacklist state for a domain's sending IP. `ip`/`reputation_score` are the
/// real observed values when the data can attribute one; `None` when it cannot.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BlacklistInfo {
    pub blacklisted: bool,
    pub ip: Option<String>,
    pub reputation_score: Option<f64>,
}

/// Per-domain statistics for a 24-hour window, used by the trigger evaluator.
#[derive(Debug, Clone, PartialEq)]
pub struct DomainStats {
    pub domain: String,
    pub sent: i64,
    pub hard_bounces: i64,
    pub soft_bounces: i64,
    pub policy_bounces: i64,
    pub abuse_bounces: i64,
    pub blacklist: BlacklistInfo,
    pub bounce_rate_pct: f64,
    pub complaint_rate_pct: f64,
}

/// Evaluation result for one domain: which trigger(s) fired.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DomainTriggerResult {
    pub domain: String,
    pub triggers: Vec<Trigger>,
}

/// Trigger types for F-052 auto-suspension.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub enum Trigger {
    HardBounce {
        hard_bounce_rate: f64,
        hard_bounces: i64,
        sent: i64,
    },
    Complaint {
        complaint_rate: f64,
        abuse_bounces: i64,
        sent: i64,
    },
    /// Blacklist state. `ip`/`reputation_score` carry the real observed values
    /// when known, or `None` when the platform cannot attribute a specific IP to
    /// this domain (ip_pools are not yet mapped per-domain — see the route
    /// handler note). Never fabricated.
    Blacklisted {
        ip: Option<String>,
        reputation_score: Option<f64>,
    },
}

impl Trigger {
    /// Stable machine-readable trigger name used for persistence + UI.
    pub fn kind(&self) -> &'static str {
        match self {
            Trigger::HardBounce { .. } => "hard_bounce",
            Trigger::Complaint { .. } => "complaint",
            Trigger::Blacklisted { .. } => "blacklist",
        }
    }
}

impl DomainStats {
    /// Evaluate the trigger(s) for a single domain.
    ///
    /// Thresholds (F-052 plan): hard bounce rate > 5%,
    /// complaint rate > 0.3%, IP blacklisted.
    pub fn triggered(&self) -> Vec<Trigger> {
        let mut out = Vec::new();
        if self.bounce_rate_pct > 5.0 {
            out.push(Trigger::HardBounce {
                hard_bounce_rate: self.bounce_rate_pct,
                hard_bounces: self.hard_bounces,
                sent: self.sent,
            });
        }
        if self.complaint_rate_pct > 0.3 {
            out.push(Trigger::Complaint {
                complaint_rate: self.complaint_rate_pct,
                abuse_bounces: self.abuse_bounces,
                sent: self.sent,
            });
        }
        if self.blacklist.blacklisted {
            out.push(Trigger::Blacklisted {
                ip: self.blacklist.ip.clone(),
                reputation_score: self.blacklist.reputation_score,
            });
        }
        out
    }
}

/// Evaluate all domains over their 24h stats.
/// Returns one DomainTriggerResult per domain (even with empty triggers).
pub fn evaluate_all_triggers(domains: &[DomainStats]) -> Vec<DomainTriggerResult> {
    domains
        .iter()
        .map(|s| DomainTriggerResult {
            domain: s.domain.clone(),
            triggers: s.triggered(),
        })
        .collect()
}

/// Repeat-offender rule (F-052): a domain on its 3rd or later auto-suspension is
/// flagged manual-review-only — no auto-unsuspend. `prior_suspension_count` is
/// the number of auto-suspensions already recorded for the domain, so the 3rd
/// one has a prior count of 2.
pub fn is_manual_review_only(prior_suspension_count: i32) -> bool {
    prior_suspension_count >= 2
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Compute per-domain DomainStats from raw mail.log data over a 24h window.
///
/// Uses the F-051 classifier (parse_bounce_kind) for bounce classification
/// (hard/soft/policy/abuse) and counts sent events per domain.
/// `domain_names` provides the set of domains to include (even with zero activity).
/// `blacklist_by_domain` maps domain -> its IP blacklist state.
pub fn compute_domain_stats(
    mail_log: &str,
    domain_names: &[String],
    blacklist_by_domain: &HashMap<String, BlacklistInfo>,
) -> Vec<DomainStats> {
    let mut sent_per_domain: HashMap<String, i64> = HashMap::new();
    let mut bounce_counts: HashMap<(String, &'static str), i64> = HashMap::new();

    let lines: Vec<&str> = mail_log.lines().collect();
    let since = chrono::Utc::now() - chrono::Duration::hours(24);

    for line in &lines {
        let ts = line.split_whitespace().next();
        let within_window = match ts {
            Some(t) => {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(t) {
                    dt.with_timezone(&chrono::Utc) >= since
                } else {
                    true
                }
            }
            None => true,
        };
        if !within_window {
            continue;
        }

        if line.contains("status=sent") {
            if let Some(recipient) = crate::stats::extract_first_recipient(line) {
                if let Some(dom) = crate::stats::addr_domain(&recipient) {
                    *sent_per_domain.entry(dom).or_insert(0) += 1;
                }
            }
        }

        if line.contains("status=bounced") {
            if let Some(kind) = parse_bounce_kind(line) {
                if let Some(dom) = crate::stats::extract_domain_from_line(line) {
                    *bounce_counts.entry((dom, kind)).or_insert(0) += 1;
                }
            }
        }
    }

    // Collect all domains to include
    let mut all_domains: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for d in domain_names {
        all_domains.insert(d.clone());
    }
    for (d, _) in &sent_per_domain {
        all_domains.insert(d.clone());
    }
    for ((d, _), _) in &bounce_counts {
        all_domains.insert(d.clone());
    }

    let mut out = Vec::new();
    for dom in all_domains {
        let sent = *sent_per_domain.get(&dom).unwrap_or(&0);

        let mut hard = 0i64;
        let mut soft = 0i64;
        let mut policy = 0i64;
        let mut abuse = 0i64;

        for ((d, k), count) in &bounce_counts {
            if d == &dom {
                match *k {
                    "hard" => hard += *count,
                    "soft" => soft += *count,
                    "policy" => policy += *count,
                    "abuse" => abuse += *count,
                    _ => {}
                }
            }
        }

        let sent_f = sent as f64;
        let hard_f = hard as f64;
        let abuse_f = abuse as f64;

        let bounce_rate = if sent_f > 0.0 { hard_f / sent_f * 100.0 } else { 0.0 };
        let complaint_rate = if sent_f > 0.0 { abuse_f / sent_f * 100.0 } else { 0.0 };

        out.push(DomainStats {
            domain: dom.clone(),
            sent,
            hard_bounces: hard,
            soft_bounces: soft,
            policy_bounces: policy,
            abuse_bounces: abuse,
            blacklist: blacklist_by_domain.get(&dom).cloned().unwrap_or_default(),
            bounce_rate_pct: round1(bounce_rate),
            complaint_rate_pct: round1(complaint_rate),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain_stats(domain: &str, sent: i64, hard: i64, abuse: i64, blacklist: BlacklistInfo) -> DomainStats {
        DomainStats {
            domain: domain.to_string(),
            sent,
            hard_bounces: hard,
            soft_bounces: 0,
            policy_bounces: 0,
            abuse_bounces: abuse,
            blacklist,
            bounce_rate_pct: if sent > 0 { hard as f64 / sent as f64 * 100.0 } else { 0.0 },
            complaint_rate_pct: if sent > 0 { abuse as f64 / sent as f64 * 100.0 } else { 0.0 },
        }
    }

    fn not_blacklisted() -> BlacklistInfo {
        BlacklistInfo::default()
    }

    fn blacklisted(ip: &str, rep: f64) -> BlacklistInfo {
        BlacklistInfo { blacklisted: true, ip: Some(ip.to_string()), reputation_score: Some(rep) }
    }

    #[test]
    fn test_under_threshold_no_trigger() {
        let s = domain_stats("example.com", 1000, 20, 1, not_blacklisted());
        assert!(s.triggered().is_empty());
    }

    #[test]
    fn test_hard_bounce_over_threshold() {
        // 70/1000 = 7% > 5%
        let s = domain_stats("example.com", 1000, 70, 1, not_blacklisted());
        let t = s.triggered();
        assert_eq!(t.len(), 1);
        assert!(matches!(t[0], Trigger::HardBounce { .. }));
        assert_eq!(t[0].kind(), "hard_bounce");
    }

    #[test]
    fn test_hard_bounce_at_threshold_not_triggered() {
        // 50/1000 = 5% — not > 5%
        let s = domain_stats("example.com", 1000, 50, 1, not_blacklisted());
        assert!(s.triggered().is_empty());
    }

    #[test]
    fn test_complaint_over_threshold() {
        // 40/10000 = 0.4% > 0.3%
        let s = domain_stats("example.com", 10000, 10, 40, not_blacklisted());
        let t = s.triggered();
        assert_eq!(t.len(), 1);
        assert!(matches!(t[0], Trigger::Complaint { .. }));
        assert_eq!(t[0].kind(), "complaint");
    }

    #[test]
    fn test_blacklisted_trigger_carries_real_data() {
        let s = domain_stats("example.com", 1000, 10, 1, blacklisted("198.51.100.7", 2.5));
        let t = s.triggered();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].kind(), "blacklist");
        // The trigger reports the observed values verbatim; it never fabricates.
        match &t[0] {
            Trigger::Blacklisted { ip, reputation_score } => {
                assert_eq!(ip.as_deref(), Some("198.51.100.7"));
                assert_eq!(*reputation_score, Some(2.5));
            }
            _ => panic!("expected blacklist trigger"),
        }
    }

    #[test]
    fn test_blacklisted_without_attribution_omits_fields() {
        // No IP can be attributed: the fields are omitted, not fabricated.
        let s = domain_stats(
            "example.com",
            1000,
            10,
            1,
            BlacklistInfo { blacklisted: true, ip: None, reputation_score: None },
        );
        match &s.triggered()[0] {
            Trigger::Blacklisted { ip, reputation_score } => {
                assert!(ip.is_none());
                assert!(reputation_score.is_none());
            }
            _ => panic!("expected blacklist trigger"),
        }
    }

    #[test]
    fn test_all_triggers() {
        // hard 7% (>5%) + complaint 0.5% (>0.3%) + blacklisted
        let s = DomainStats {
            domain: "x.com".to_string(),
            sent: 1000,
            hard_bounces: 70,
            soft_bounces: 0,
            policy_bounces: 0,
            abuse_bounces: 5, // 0.5%
            blacklist: blacklisted("203.0.113.9", 1.0),
            bounce_rate_pct: 7.0,
            complaint_rate_pct: 0.5,
        };
        let t = s.triggered();
        assert_eq!(t.len(), 3);
    }

    #[test]
    fn test_evaluate_all_triggers_maps_domains() {
        let domains = vec![
            domain_stats("a.com", 1000, 70, 1, not_blacklisted()),
            domain_stats("b.com", 1000, 20, 1, not_blacklisted()),
            domain_stats("c.com", 1000, 10, 1, blacklisted("203.0.113.9", 1.0)),
        ];
        let results = evaluate_all_triggers(&domains);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].domain, "a.com");
        assert!(results[0].triggers.len() >= 1);
        assert!(results[1].triggers.is_empty());
        assert!(results[2].triggers.len() >= 1);
    }

    #[test]
    fn test_compute_domain_stats_wires_blacklist_info() {
        let mut bl = HashMap::new();
        bl.insert("example.com".to_string(), blacklisted("198.51.100.7", 2.5));
        let stats = compute_domain_stats(
            "2026-12-03T00:00:00+00:00 status=sent to = [\"u@example.com\"]",
            &["example.com".to_string()],
            &bl,
        );
        assert_eq!(stats.len(), 1);
        assert!(stats[0].blacklist.blacklisted);
        assert_eq!(stats[0].blacklist.ip.as_deref(), Some("198.51.100.7"));
    }

    #[test]
    fn test_compute_domain_stats_hard_bounce_over_threshold() {
        // 6 hard bounces out of 100 sent = 6% > 5%. Timestamps are anchored to
        // now so the 24h window in compute_domain_stats keeps them regardless
        // of when the suite runs.
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let mut log = String::new();
        for _ in 0..100 {
            log.push_str(&format!("{now} status=sent to = [\"u@example.com\"]\n"));
        }
        for _ in 0..6 {
            log.push_str(&format!(
                "{now} to=<u@example.com> status=bounced 550 user unknown\n"
            ));
        }
        let stats = compute_domain_stats(&log, &["example.com".to_string()], &HashMap::new());
        let t = stats[0].triggered();
        assert!(t.iter().any(|x| matches!(x, Trigger::HardBounce { .. })));
    }

    #[test]
    fn test_third_suspension_is_manual_review_only() {
        // 1st and 2nd auto-suspensions (0 or 1 prior) allow auto-unsuspend.
        assert!(!is_manual_review_only(0));
        assert!(!is_manual_review_only(1));
        // 3rd auto-suspension (2 prior) and later are manual-review-only.
        assert!(is_manual_review_only(2));
        assert!(is_manual_review_only(5));
    }
}