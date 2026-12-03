use crate::stats::parse_bounce_kind;
use std::collections::HashMap;

/// Per-domain statistics for a 24-hour window, used by the trigger evaluator.
#[derive(Debug, Clone, PartialEq)]
pub struct DomainStats {
    pub domain: String,
    pub sent: i64,
    pub hard_bounces: i64,
    pub soft_bounces: i64,
    pub policy_bounces: i64,
    pub abuse_bounces: i64,
    pub ip_blacklisted: bool,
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
    Blacklisted {
        ip: String,
        reputation_score: f64,
    },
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
        if self.ip_blacklisted {
            out.push(Trigger::Blacklisted {
                ip: format!("blacklisted-ip-{}", self.domain),
                reputation_score: 0.0,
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
/// `ip_blacklisted_domains` maps domain -> whether its IP is blacklisted.
pub fn compute_domain_stats(
    mail_log: &str,
    domain_names: &[String],
    ip_blacklisted_domains: &HashMap<String, bool>,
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
            ip_blacklisted: *ip_blacklisted_domains.get(&dom).unwrap_or(&false),
            bounce_rate_pct: round1(bounce_rate),
            complaint_rate_pct: round1(complaint_rate),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain_stats(domain: &str, sent: i64, hard: i64, abuse: i64, ip_blacklisted: bool) -> DomainStats {
        DomainStats {
            domain: domain.to_string(),
            sent,
            hard_bounces: hard,
            soft_bounces: 0,
            policy_bounces: 0,
            abuse_bounces: abuse,
            ip_blacklisted,
            bounce_rate_pct: if sent > 0 { hard as f64 / sent as f64 * 100.0 } else { 0.0 },
            complaint_rate_pct: if sent > 0 { abuse as f64 / sent as f64 * 100.0 } else { 0.0 },
        }
    }

    #[test]
    fn test_under_threshold_no_trigger() {
        let s = domain_stats("example.com", 1000, 20, 1, false);
        assert!(s.triggered().is_empty());
    }

    #[test]
    fn test_hard_bounce_over_threshold() {
        // 70/1000 = 7% > 5%
        let s = domain_stats("example.com", 1000, 70, 1, false);
        let t = s.triggered();
        assert_eq!(t.len(), 1);
        assert!(matches!(t[0], Trigger::HardBounce { .. }));
    }

    #[test]
    fn test_hard_bounce_at_threshold_not_triggered() {
        // 50/1000 = 5% — not > 5%
        let s = domain_stats("example.com", 1000, 50, 1, false);
        assert!(s.triggered().is_empty());
    }

    #[test]
    fn test_complaint_over_threshold() {
        // 40/10000 = 0.4% > 0.3%
        let s = domain_stats("example.com", 10000, 10, 40, false);
        let t = s.triggered();
        assert_eq!(t.len(), 1);
        assert!(matches!(t[0], Trigger::Complaint { .. }));
    }

    #[test]
    fn test_blacklisted_trigger() {
        let s = domain_stats("example.com", 1000, 10, 1, true);
        let t = s.triggered();
        assert_eq!(t.len(), 1);
        assert!(matches!(t[0], Trigger::Blacklisted { .. }));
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
            ip_blacklisted: true,
            bounce_rate_pct: 7.0,
            complaint_rate_pct: 0.5,
        };
        let t = s.triggered();
        assert_eq!(t.len(), 3);
    }

    #[test]
    fn test_evaluate_all_triggers_maps_domains() {
        let domains = vec![
            domain_stats("a.com", 1000, 70, 1, false),
            domain_stats("b.com", 1000, 20, 1, false),
            domain_stats("c.com", 1000, 10, 1, true),
        ];
        let results = evaluate_all_triggers(&domains);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].domain, "a.com");
        assert!(results[0].triggers.len() >= 1);
        assert!(results[1].triggers.is_empty());
        assert!(results[2].triggers.len() >= 1);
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