//! Read-only queries used directly by the UI process (SQLite WAL reader).

use crate::icons::IconCache;
use crate::rules::Rules;
use crate::{dash, db, paths};
use chrono::Local;
use serde_json::{json, Value};
use std::path::PathBuf;

pub fn dashboard(
    range: &str,
    sel: Option<&str>,
    anchor: Option<&str>,
    paused: bool,
    today_secs: u64,
) -> Result<Value, String> {
    let conn = db::open_readonly().map_err(|e| format!("db busy: {e}"))?;
    let mut value = dash::build(&conn, range, sel, anchor)?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("paused".to_string(), json!(paused));
        obj.insert("today_secs".to_string(), json!(today_secs));
    }
    Ok(value)
}

pub fn app_detail(app: &str, range: &str, anchor: Option<&str>) -> Result<Value, String> {
    let conn = db::open_readonly().map_err(|e| format!("db busy: {e}"))?;
    dash::app_detail(&conn, app, range, anchor)
}

pub fn manage_data() -> Result<Value, String> {
    let conn = db::open_readonly().map_err(|e| e.to_string())?;
    let rules = Rules::load(&conn);
    let rule_rows: Vec<Value> = db::list_rules(&conn)
        .unwrap_or_default()
        .into_iter()
        .map(|r| json!({"id": r.id, "kind": r.kind, "pattern": r.pattern, "value": r.value}))
        .collect();
    let apps: Vec<Value> = db::list_known_apps(&conn)
        .into_iter()
        .map(|app| {
            json!({
                "app": app,
                "name": rules.display_name(&app),
                "category": rules.category(&app),
            })
        })
        .collect();
    Ok(json!({
        "rules": rule_rows,
        "categories": rules.all_categories(),
        "apps": apps,
    }))
}

pub fn get_limits() -> Result<Value, String> {
    let conn = db::open_readonly().map_err(|e| format!("db busy: {e}"))?;
    let rules = Rules::load(&conn);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let totals = db::today_mapped_fg(&conn, &rules, &today);
    let enabled = db::get_setting(&conn, "limits_enabled")
        .map(|v| v == "1")
        .unwrap_or(false);
    let limits: Vec<Value> = db::list_limits(&conn)
        .into_iter()
        .map(|(app, daily_minutes)| {
            let today_seconds = totals.get(&app).copied().unwrap_or(0.0);
            json!({
                "app": app,
                "name": rules.display_name(&app),
                "daily_minutes": daily_minutes,
                "today_fg_seconds": today_seconds,
                "today_fg_text": dash::fmt_duration(today_seconds),
            })
        })
        .collect();
    let apps: Vec<Value> = db::list_known_apps(&conn)
        .into_iter()
        .map(|app| {
            json!({
                "app": app,
                "name": rules.display_name(&app),
            })
        })
        .collect();
    Ok(json!({ "enabled": enabled, "limits": limits, "apps": apps }))
}

/// Database/registry-backed portion of get_settings; the UI merges runtime state
/// obtained from the daemon IPC.
pub fn get_settings_base() -> Value {
    let autostart = crate::autostart::is_enabled();
    let days = db::open_readonly().map(|c| db::valid_days(&c)).unwrap_or(0);
    let retention: i64 = db::open_readonly()
        .ok()
        .and_then(|c| db::get_setting(&c, "retention_days"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let theme = db::open_readonly()
        .ok()
        .and_then(|c| db::get_setting(&c, "theme"))
        .filter(|v| matches!(v.as_str(), "system" | "light" | "dark"))
        .unwrap_or_else(|| "system".to_string());
    let limits_enabled = db::open_readonly()
        .ok()
        .and_then(|c| db::get_setting(&c, "limits_enabled"))
        .map(|v| v == "1")
        .unwrap_or(false);
    json!({
        "theme": theme,
        "retention_days": retention,
        "autostart": autostart,
        "days": days,
        "limits_enabled": limits_enabled,
        "data_dir": paths::data_dir().to_string_lossy(),
        "data_dir_is_default": paths::is_default_data_dir(),
    })
}

pub fn icon(icons: &IconCache, app: &str) -> String {
    let exe: Option<PathBuf> = db::open_readonly().ok().and_then(|c| db::exe_of(&c, app));
    icons.get_or_load(app, exe.as_ref())
}
