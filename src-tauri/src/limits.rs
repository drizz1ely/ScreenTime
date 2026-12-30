use crate::db;
use crate::rules::Rules;
use rusqlite::Connection;
use std::collections::HashMap;

pub const REPEAT_SECS: f64 = 30.0 * 60.0;

#[derive(Clone, Debug, PartialEq)]
pub struct LimitEvent {
    pub app: String,
    pub daily_minutes: i64,
    pub today_seconds: f64,
}

/// Smallest threshold in {limit, limit + 30min, limit + 60min, ...} that has
/// not been exceeded yet at `total`. A threshold fires only when total > threshold.
pub fn compute_next_threshold(limit_secs: f64, total: f64) -> f64 {
    if total <= limit_secs {
        limit_secs
    } else {
        let steps = ((total - limit_secs) / REPEAT_SECS).ceil();
        limit_secs + steps * REPEAT_SECS
    }
}

pub fn validate_sedentary_minutes(minutes: i64) -> Result<i64, String> {
    if !(15..=240).contains(&minutes) {
        return Err("连续使用分钟数需为 15–240 的整数".to_string());
    }
    Ok(minutes)
}

pub struct LimitTracker {
    enabled: bool,
    limits: HashMap<String, i64>,
    totals: HashMap<String, f64>,
    next: HashMap<String, f64>,
}

impl LimitTracker {
    pub fn load(conn: &Connection, rules: &Rules, day: &str) -> Self {
        let enabled = db::get_setting(conn, "limits_enabled")
            .map(|v| v == "1")
            .unwrap_or(false);
        let limits: HashMap<String, i64> = db::list_limits(conn).into_iter().collect();
        let totals = db::today_mapped_fg(conn, rules, day);
        Self::from_parts(enabled, limits, totals)
    }

    pub fn from_parts(
        enabled: bool,
        limits: HashMap<String, i64>,
        totals: HashMap<String, f64>,
    ) -> Self {
        let mut next = HashMap::new();
        for (app, mins) in &limits {
            let total = totals.get(app).copied().unwrap_or(0.0);
            next.insert(
                app.clone(),
                compute_next_threshold(*mins as f64 * 60.0, total),
            );
        }
        LimitTracker {
            enabled,
            limits,
            totals,
            next,
        }
    }

    #[cfg(test)]
    pub fn total_for(&self, app: &str) -> f64 {
        self.totals.get(app).copied().unwrap_or(0.0)
    }

    /// Record foreground seconds for a rule-mapped app. Returns one event per
    /// newly crossed threshold (>= limit, then every +30 minutes).
    pub fn on_foreground(&mut self, mapped_app: &str, delta: f64) -> Vec<LimitEvent> {
        let total = {
            let e = self.totals.entry(mapped_app.to_string()).or_insert(0.0);
            *e += delta.max(0.0);
            *e
        };
        if !self.enabled {
            return Vec::new();
        }
        let Some(&mins) = self.limits.get(mapped_app) else {
            return Vec::new();
        };
        let limit_secs = mins as f64 * 60.0;
        let mut out = Vec::new();
        loop {
            let threshold = *self
                .next
                .entry(mapped_app.to_string())
                .or_insert_with(|| compute_next_threshold(limit_secs, total));
            if total > threshold {
                out.push(LimitEvent {
                    app: mapped_app.to_string(),
                    daily_minutes: mins,
                    today_seconds: total,
                });
                self.next
                    .insert(mapped_app.to_string(), threshold + REPEAT_SECS);
                if out.len() >= 64 {
                    break;
                }
            } else {
                break;
            }
        }
        out
    }
}

pub struct SedentaryTimer {
    pub enabled: bool,
    pub minutes: i64,
    pub elapsed: f64,
}

impl SedentaryTimer {
    pub fn new(enabled: bool, minutes: i64) -> Self {
        SedentaryTimer {
            enabled,
            minutes,
            elapsed: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.elapsed = 0.0;
    }

    /// Update configuration; changing enabled/minutes resets the timer.
    pub fn configure(&mut self, enabled: bool, minutes: i64) {
        if self.enabled != enabled || self.minutes != minutes {
            self.enabled = enabled;
            self.minutes = minutes;
            self.reset();
        }
    }

    /// Accumulate active time. Returns true when a notification should fire
    /// (and resets the counter for the next cycle).
    pub fn tick(&mut self, active: bool, dt: f64) -> bool {
        if !self.enabled || !active {
            self.reset();
            return false;
        }
        self.elapsed += dt.max(0.0);
        let threshold = self.minutes.max(1) as f64 * 60.0;
        if self.elapsed >= threshold {
            self.reset();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(entries: &[(&str, i64)]) -> HashMap<String, i64> {
        entries.iter().map(|(a, m)| (a.to_string(), *m)).collect()
    }

    #[test]
    fn next_threshold_skips_already_passed_thresholds() {
        assert_eq!(compute_next_threshold(3600.0, 0.0), 3600.0);
        assert_eq!(compute_next_threshold(3600.0, 3600.0), 3600.0);
        assert_eq!(compute_next_threshold(3600.0, 3601.0), 5400.0);
        assert_eq!(compute_next_threshold(3600.0, 5400.0), 5400.0);
        assert_eq!(compute_next_threshold(3600.0, 5401.0), 7200.0);
    }

    #[test]
    fn limit_fires_on_exceed_and_repeats_every_30_minutes() {
        let mut t = LimitTracker::from_parts(true, limits(&[("chrome.exe", 60)]), HashMap::new());
        assert!(t.on_foreground("chrome.exe", 3600.0).is_empty());
        let ev = t.on_foreground("chrome.exe", 1.0);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].daily_minutes, 60);
        assert!(t.on_foreground("chrome.exe", 1799.0).is_empty());
        let ev = t.on_foreground("chrome.exe", 1.0);
        assert_eq!(ev.len(), 1);
        assert!(t.on_foreground("chrome.exe", 1799.0).is_empty());
        let ev = t.on_foreground("chrome.exe", 1.0);
        assert_eq!(ev.len(), 1);
    }

    #[test]
    fn limit_apps_are_independent_and_disabled_does_not_notify() {
        let mut t = LimitTracker::from_parts(
            true,
            limits(&[("chrome.exe", 10), ("wechat.exe", 10)]),
            HashMap::new(),
        );
        assert_eq!(t.on_foreground("chrome.exe", 601.0).len(), 1);
        assert!(t.on_foreground("wechat.exe", 600.0).is_empty());
        assert_eq!(t.on_foreground("wechat.exe", 1.0).len(), 1);

        let mut off = LimitTracker::from_parts(
            false,
            limits(&[("chrome.exe", 10)]),
            HashMap::new(),
        );
        assert!(off.on_foreground("chrome.exe", 1000.0).is_empty());
        assert_eq!(off.total_for("chrome.exe"), 1000.0);
    }

    #[test]
    fn restored_totals_do_not_resend_passed_thresholds() {
        let mut totals = HashMap::new();
        totals.insert("chrome.exe".to_string(), 61.0 * 60.0);
        let mut t = LimitTracker::from_parts(true, limits(&[("chrome.exe", 60)]), totals);
        assert!(t.on_foreground("chrome.exe", 1.0).is_empty());
        assert_eq!(t.on_foreground("chrome.exe", 29.0 * 60.0).len(), 1);
    }

    #[test]
    fn new_day_resets_totals_and_thresholds() {
        // Reload for a new day uses an empty baseline and resets the threshold.
        let mut t = LimitTracker::from_parts(true, limits(&[("chrome.exe", 60)]), HashMap::new());
        assert!(t.on_foreground("chrome.exe", 3600.0).is_empty());
        assert_eq!(t.on_foreground("chrome.exe", 1.0).len(), 1);
        assert_eq!(t.total_for("chrome.exe"), 3601.0);
    }

    #[test]
    fn sedentary_accumulates_notifies_and_resets_on_breaks() {
        let mut s = SedentaryTimer::new(true, 60);
        assert!(!s.tick(true, 3599.0));
        assert!(s.tick(true, 1.0));
        assert_eq!(s.elapsed, 0.0);
        // Loop continues after firing.
        assert!(!s.tick(true, 60.0));
        assert!(s.tick(true, 3540.0));
        // Idle / pause (active=false) resets.
        assert!(!s.tick(true, 100.0));
        assert!(!s.tick(false, 1.0));
        assert_eq!(s.elapsed, 0.0);
        // Changing minutes resets.
        assert!(!s.tick(true, 120.0));
        s.configure(true, 30);
        assert_eq!(s.elapsed, 0.0);
        assert!(!s.tick(true, 1799.0));
        assert!(s.tick(true, 1.0));
    }

    #[test]
    fn sedentary_minutes_are_validated_and_disabled_timer_stays_zero() {
        assert!(validate_sedentary_minutes(14).is_err());
        assert!(validate_sedentary_minutes(241).is_err());
        assert!(validate_sedentary_minutes(15).is_ok());
        assert!(validate_sedentary_minutes(240).is_ok());
        let mut s = SedentaryTimer::new(false, 60);
        assert!(!s.tick(true, 4000.0));
        assert_eq!(s.elapsed, 0.0);
    }
}
