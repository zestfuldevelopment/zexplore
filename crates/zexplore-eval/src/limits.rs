//! Account usage limits that a session reported (EXP-COST-001).
//!
//! The protocol pauses when any reported limit passes 80% and stops at once on
//! overage. Only what a CLI reports is known: a session with no report says
//! nothing about the account, and `reports` is then zero.
//!
//! Field names are those observed with Claude Code 2.1.356
//! (`rate_limit_event`) and codex-cli 0.179.0 (`rate_limits` in the session
//! record). Claude gives fractions of a window, Codex percentages. Claude
//! reports near the start of a session, so its figure leaves that session out.
//!
//! Codex has no field that says it is spending credits. A balance that falls
//! is the only sign, and the caller has to compare. The figure is an account
//! detail, so it is never written out.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::usage::Cli;

/// The fraction of a limit beyond which no further session starts. For Codex,
/// which can go on to spend credits, reaching it is enough.
pub const PAUSE_ABOVE: f64 = 0.8;
/// A Codex window past this after a session stops the stage for explore-lead.
pub const CODEX_ALARM: f64 = 0.9;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub reports: u64,
    /// The highest fraction of any window in any report.
    pub highest: Option<f64>,
    /// Why no further session may start yet.
    pub pause: Option<String>,
    /// Why the account is, or is about to be, paying beyond its subscription.
    pub overage: Option<String>,
    /// When the latest window that caused the pause resets.
    pub resets_at_unix_s: Option<u64>,
    /// Codex denied use: not allowed, a limit reached, or spend control.
    #[serde(default)]
    pub denied: bool,
    /// What Codex said of ordinary included usage. None is unknown.
    #[serde(default)]
    pub permitted: Option<bool>,
    /// A whole, fresh account reading that says in so many words that use is
    /// allowed. Nothing else lifts an earlier denial.
    #[serde(default)]
    pub clears: bool,
    /// How full each window of an account reading was, by its name.
    #[serde(default)]
    pub windows: BTreeMap<String, f64>,
    /// The lowest Codex credit balance seen. None is "not reported", which
    /// does not show that nothing was spent.
    #[serde(skip)]
    pub credits: Option<f64>,
    /// A balance was reported, without saying what it was.
    #[serde(default)]
    pub balance_reported: bool,
    #[serde(skip)]
    codex: bool,
}

pub fn read(cli: Cli, stream: &str, sessions: &[String]) -> Limits {
    let mut limits = Limits::default();
    let texts = sessions.iter().map(String::as_str).chain([stream]);
    for event in texts
        .flat_map(str::lines)
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        match cli {
            Cli::Claude if event["type"] == "rate_limit_event" => {
                limits.claude(&event["rate_limit_info"]);
            }
            Cli::Codex => {
                for place in [&event["payload"], &event] {
                    if place["rate_limits"].is_object() {
                        limits.codex(&place["rate_limits"]);
                        break;
                    }
                }
            }
            Cli::Claude => {}
        }
    }
    limits
}

impl Limits {
    fn window(&mut self, name: &str, used: f64, resets_at: Option<u64>) {
        self.highest = Some(self.highest.map_or(used, |h| h.max(used)));
        if used > PAUSE_ABOVE || (self.codex && used >= PAUSE_ABOVE) {
            self.pause(
                format!("the {name} limit is at {:.0}%", used * 100.0),
                resets_at,
            );
        }
    }

    fn pause(&mut self, why: String, resets_at: Option<u64>) {
        self.pause.get_or_insert(why);
        self.resets_at_unix_s = self.resets_at_unix_s.max(resets_at);
    }

    fn claude(&mut self, info: &Value) {
        self.reports += 1;
        let mut numbers = false;
        let top = info["rateLimitType"].as_str().unwrap_or("usage");
        let mut windows = vec![(top, info)];
        let scopes = &info["usageScopes"];
        for group in [&info["unifiedWindows"], &scopes["others"]] {
            if let Some(more) = group.as_object() {
                windows.extend(more.iter().map(|(name, w)| (name.as_str(), w)));
            }
        }
        if scopes["claimed"].is_object() {
            windows.push(("claimed", &scopes["claimed"]));
        }
        for (name, window) in windows {
            let used = ["utilization", "surpassedThreshold"]
                .iter()
                .filter_map(|k| window[*k].as_f64())
                .reduce(f64::max);
            let resets_at = window["resetsAt"]
                .as_u64()
                .or_else(|| window["resets_at"].as_u64());
            if let Some(used) = used {
                numbers = true;
                self.window(name, used, resets_at);
            }
            if window["at_limit"] == true {
                self.pause(format!("the {name} limit is reached"), resets_at);
            }
        }
        match info["status"].as_str() {
            Some("rejected") => {
                let why = format!("the {top} limit refused a request");
                self.pause(why, info["resetsAt"].as_u64());
            }
            // A warning with no figure cannot be shown to be under 80%.
            Some("allowed_warning") if !numbers => {
                let why = format!("the {top} limit warned without saying how full it is");
                self.pause(why, info["resetsAt"].as_u64());
            }
            _ => {}
        }
        if info["isUsingOverage"] == true || info["rateLimitType"] == "overage" {
            self.overage = Some("Claude reported use of paid extra usage".into());
        }
    }

    fn codex(&mut self, snapshot: &Value) {
        self.codex = true;
        self.reports += 1;
        for name in ["primary", "secondary"] {
            let window = &snapshot[name];
            let Some(percent) = window["used_percent"].as_f64() else {
                continue;
            };
            self.window(name, percent / 100.0, window["resets_at"].as_u64());
            if percent >= 100.0 {
                // Codex goes on to spend credits where the account has them.
                self.overage = Some(format!("the Codex {name} limit is used up"));
            }
        }
        if let Some(balance) = number(&snapshot["credits"]["balance"]) {
            self.credits = Some(self.credits.map_or(balance, |c| c.min(balance)));
            self.balance_reported = true;
        }
        if !snapshot["rate_limit_reached_type"].is_null() {
            self.denied = true;
            self.pause("Codex reported that a limit was reached".into(), None);
        }
        if snapshot["spend_control_reached"] == true {
            self.denied = true;
            self.overage = Some("Codex reported that spend control was reached".into());
        }
    }
}

/// The reply to codex-cli's `account/rateLimits/read`: what it says, and why
/// nothing may start after it, if anything. A window that is missing or stale
/// is left out of `highest`, so no usable window leaves it empty.
///
/// Whether an unknown permission follows an earlier denial is for the caller,
/// which remembers.
pub fn account(reply: &Value, now_unix_s: u64) -> (Limits, Option<String>) {
    let mut limits = Limits {
        codex: true,
        permitted: reply["ordinaryUsageAllowed"].as_bool(),
        ..Limits::default()
    };
    let mut denials = Vec::new();
    let mut doubts = Vec::new();
    if limits.permitted == Some(false) {
        denials.push("Codex says ordinary included usage is not allowed".to_string());
    }
    for snapshot in snapshots(reply) {
        let id = snapshot["limitId"].as_str().unwrap_or("codex");
        for name in ["primary", "secondary"] {
            let window = &snapshot[name];
            if window.is_null() {
                continue;
            }
            let resets_at = window["resetsAt"].as_u64();
            match window["usedPercent"].as_f64() {
                None => doubts.push(format!(
                    "the Codex {name} window does not say how full it is"
                )),
                Some(_) if resets_at.is_some_and(|at| at <= now_unix_s) => doubts.push(format!(
                    "the Codex {name} reading is from a window that has reset"
                )),
                Some(percent) => {
                    limits.reports += 1;
                    limits
                        .windows
                        .insert(format!("{id}/{name}"), percent / 100.0);
                    limits.window(name, percent / 100.0, resets_at);
                }
            }
        }
        if !snapshot["rateLimitReachedType"].is_null() {
            denials.push("Codex reports that a limit is reached".into());
        }
        if snapshot["spendControlReached"] == true {
            denials.push("Codex reports that spend control is reached".into());
        }
        let individual = &snapshot["individualLimit"];
        let left = individual["remainingPercent"].as_f64();
        // Compared as a window is, so that exactly 20% left counts.
        if individual["limit"] != "unlimited"
            && left.is_some_and(|l| (100.0 - l) / 100.0 >= PAUSE_ABOVE)
        {
            doubts.push("the Codex individual limit is at 80% or more".into());
        }
        let balance = &snapshot["credits"]["balance"];
        match number(balance) {
            Some(balance) => {
                limits.credits = Some(limits.credits.map_or(balance, |c| c.min(balance)));
                limits.balance_reported = true;
            }
            None if balance.is_null() => {}
            None => doubts.push("the Codex credit balance could not be read".into()),
        }
    }
    limits.denied = !denials.is_empty();
    limits.clears = limits.permitted == Some(true)
        && denials.is_empty()
        && doubts.is_empty()
        && limits.reports > 0;
    let refusal = denials
        .into_iter()
        .chain(doubts)
        .next()
        .or_else(|| (limits.reports == 0).then(|| "Codex reported no limit window".into()))
        .or_else(|| limits.pause.clone());
    (limits, refusal)
}

/// A figure given as a number or as a string. "NaN" and infinities are not
/// figures: nothing compares with them.
pub(crate) fn number(value: &Value) -> Option<f64> {
    let parsed = || value.as_str().and_then(|s| s.parse().ok());
    value.as_f64().or_else(parsed).filter(|n| n.is_finite())
}

/// The single-bucket view of the reply and every bucket by its id.
pub fn snapshots(reply: &Value) -> Vec<&Value> {
    let mut all = vec![&reply["rateLimits"]];
    if let Some(by_id) = reply["rateLimitsByLimitId"].as_object() {
        all.extend(by_id.values());
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claude(info: Value) -> Limits {
        let event = json!({"type": "rate_limit_event", "rate_limit_info": info});
        read(Cli::Claude, &event.to_string(), &[])
    }

    fn codex(snapshot: Value) -> Limits {
        let record = json!({"type": "event_msg",
            "payload": {"type": "token_count", "rate_limits": snapshot}});
        read(Cli::Codex, "", &[record.to_string()])
    }

    #[test]
    fn exp_cost_001_a_limit_pauses_only_past_eighty_percent() {
        assert_eq!(
            claude(json!({"status": "allowed", "utilization": 0.8})).pause,
            None
        );
        let over = claude(
            json!({"status": "allowed_warning", "rateLimitType": "five_hour",
            "utilization": 0.81, "resetsAt": 100}),
        );
        assert_eq!(over.pause.unwrap(), "the five_hour limit is at 81%");
        assert_eq!(over.resets_at_unix_s, Some(100));
        // Any window counts, not only the one that currently limits.
        let other = claude(json!({"status": "allowed", "utilization": 0.1,
            "unifiedWindows": {"seven_day": {"utilization": 0.9, "resetsAt": 7}}}));
        assert!(other.pause.unwrap().contains("seven_day"));
        assert!(claude(json!({"status": "allowed_warning"})).pause.is_some());
        assert!(claude(json!({"status": "rejected"})).pause.is_some());
        assert_eq!(
            codex(json!({"primary": {"used_percent": 79.0}})).pause,
            None
        );
        // Codex may spend credits past a limit, so 80% is already too much.
        assert!(
            codex(json!({"primary": {"used_percent": 80.0}}))
                .pause
                .is_some()
        );
        let over = codex(json!({"primary": {"used_percent": 3.0},
            "secondary": {"used_percent": 80.5, "resets_at": 9}}));
        assert!(over.pause.unwrap().contains("secondary"));
        assert_eq!((over.resets_at_unix_s, over.overage), (Some(9), None));
    }

    #[test]
    fn exp_cost_001_overage_is_reported_as_such() {
        assert!(
            claude(json!({"status": "allowed", "isUsingOverage": true}))
                .overage
                .is_some()
        );
        assert!(
            claude(json!({"status": "allowed", "overageStatus": "rejected"}))
                .overage
                .is_none()
        );
        assert!(
            codex(json!({"primary": {"used_percent": 100.0}}))
                .overage
                .is_some()
        );
        assert!(
            codex(json!({"spend_control_reached": true}))
                .overage
                .is_some()
        );
    }

    #[test]
    fn exp_cost_001_the_observed_shapes_are_read() {
        // As recorded by smoke runs on 2026-12-22, identifiers replaced.
        let seen = claude(json!({"status": "allowed", "resetsAt": 1798113600,
            "rateLimitType": "seven_day", "overageStatus": "rejected",
            "overageDisabledReason": "out_of_credits", "isUsingOverage": false,
            "unifiedWindows": {"seven_day": {"utilization": 0.67, "resetsAt": 1798113600,
                "status": "allowed"}},
            "usageScopes": {"others": {"a": {"utilization": 0.34, "resets_at": 1798113600,
                "at_limit": false}}}}));
        assert_eq!(
            (seen.highest, seen.pause, seen.overage),
            (Some(0.67), None, None)
        );
        let scope = claude(json!({"status": "allowed",
            "usageScopes": {"others": {"a": {"utilization": 0.9}}}}));
        assert!(scope.pause.is_some());
        let seen = codex(json!({"limit_id": "codex", "limit_name": null,
            "primary": {"used_percent": 48.0, "window_minutes": 10080, "resets_at": 1798322312},
            "secondary": null,
            "credits": {"has_credits": true, "unlimited": false, "balance": "100.0"},
            "individual_limit": null, "spend_control_reached": null, "plan_type": "pro",
            "rate_limit_reached_type": null}));
        assert_eq!((seen.highest, seen.credits), (Some(0.48), Some(100.0)));
        assert_eq!((seen.pause, seen.overage), (None, None));
    }

    #[test]
    fn exp_cost_001_a_codex_request_needs_a_fresh_reading_under_the_limit() {
        // The rows of the table explore-eval gave for protocol section 10.
        let window = |used: u64| json!({"usedPercent": used, "resetsAt": 1000});
        let reply = |primary: Value, allowed: Value| {
            json!({"ordinaryUsageAllowed": allowed, "rateLimits": {"primary": primary,
                "secondary": null, "credits": {"hasCredits": true, "unlimited": false,
                "balance": "7"}}})
        };
        let (read, refusal) = account(&reply(window(79), json!(true)), 999);
        assert_eq!(refusal, None);
        assert_eq!((read.highest, read.credits), (Some(0.79), Some(7.0)));
        let written = serde_json::to_string(&read).unwrap();
        assert!(
            !written.contains("credits"),
            "the figure is never written out"
        );
        // Unknown permission: the windows decide.
        for unknown in [reply(window(20), json!(null)), {
            let mut absent = reply(window(20), json!(null));
            absent
                .as_object_mut()
                .unwrap()
                .remove("ordinaryUsageAllowed");
            absent
        }] {
            let (read, refusal) = account(&unknown, 999);
            assert_eq!((read.permitted, read.denied, refusal), (None, false, None));
        }
        // Denials, however low the percentages are.
        let mut reached = reply(window(20), json!(true));
        reached["rateLimitsByLimitId"] =
            json!({"x": {"rateLimitReachedType": "rate_limit_reached"}});
        let mut spent = reply(window(20), json!(true));
        spent["rateLimits"]["spendControlReached"] = json!(true);
        for denying in [reply(window(20), json!(false)), reached, spent] {
            let (read, refusal) = account(&denying, 999);
            assert!(read.denied && refusal.is_some(), "{denying}");
        }
        for (bad, why) in [
            (reply(window(80), json!(true)), "at 80%"),
            (reply(window(10), json!(false)), "not allowed"),
            (reply(json!(null), json!(true)), "no limit window"),
            (reply(json!({"resetsAt": 1000}), json!(true)), "how full"),
            (json!({}), "no limit window"),
            (json!(null), "no limit window"),
        ] {
            let refused = account(&bad, 999).1.unwrap();
            assert!(refused.contains(why), "{bad}: {refused}");
        }
        // Stale: the window it describes is over.
        let (read, stale) = account(&reply(window(10), json!(true)), 1000);
        assert_eq!(read.highest, None);
        assert!(stale.unwrap().contains("has reset"));
        // Only a whole and fresh explicit yes lifts an earlier denial.
        assert!(account(&reply(window(10), json!(true)), 999).0.clears);
        for keeps in [
            reply(window(10), json!(null)),
            reply(window(10), json!(false)),
            reply(json!(null), json!(true)),
            reply(json!({"usedPercent": 10, "resetsAt": 1}), json!(true)),
        ] {
            assert!(!account(&keeps, 999).0.clears, "{keeps}");
        }
        // Exactly 20% of an individual limit left is 80% used.
        let mut own = reply(window(20), json!(true));
        own["rateLimits"]["individualLimit"] = json!({"limit": "limited", "remainingPercent": 20});
        assert!(account(&own, 999).1.unwrap().contains("individual limit"));
        own["rateLimits"]["individualLimit"]["remainingPercent"] = json!(21);
        assert_eq!(account(&own, 999).1, None);
        // A balance may come as a number. One that is neither is a doubt.
        let mut numeric = reply(window(20), json!(true));
        numeric["rateLimits"]["credits"]["balance"] = json!(7);
        assert_eq!(account(&numeric, 999).0.credits, Some(7.0));
        for unreadable in [json!({}), json!("NaN"), json!("inf"), json!("1e999")] {
            numeric["rateLimits"]["credits"]["balance"] = unreadable;
            let (read, refusal) = account(&numeric, 999);
            assert!(refusal.unwrap().contains("balance"), "{numeric}");
            assert_eq!((read.credits, read.clears), (None, false));
        }
        let mut other = reply(window(10), json!(true));
        other["rateLimitsByLimitId"] = json!({"x": {"primary": window(95)}});
        assert!(account(&other, 999).1.is_some(), "every window counts");
    }

    #[test]
    fn exp_cost_001_no_report_is_not_a_reading() {
        let silent = read(Cli::Claude, r#"{"type":"result"}"#, &[]);
        assert_eq!((silent.reports, silent.highest), (0, None));
        assert_eq!(codex(Value::Null).reports, 0);
    }
}
