use crate::dash;
use crate::rules::Rules;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;

fn item(level: &str, title: String, text: String) -> Value {
    json!({"level": level, "title": title, "text": text})
}

pub fn build(
    conn: &Connection,
    rules: &Rules,
    today: &str,
    day_from: &str,
    day_to: &str,
    days_valid: i64,
) -> Value {
    if days_valid < 3 {
        return json!({
            "days": days_valid,
            "locked": true,
            "items": [],
            "message": format!("再用 {} 天才能给建议（已记录 {} / 3 天）", (3 - days_valid).max(1), days_valid),
        });
    }

    let mut items: Vec<Value> = Vec::new();

    // Per-app totals inside the selected window (mapped through rules).
    let mut app_map: HashMap<String, f64> = HashMap::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT app, SUM(fg) FROM usage_minute WHERE day>=?1 AND day<=?2 GROUP BY app")
    {
        if let Ok(rows) = stmt.query_map(params![day_from, day_to], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
        }) {
            for (app, fg) in rows.flatten() {
                if let Some(mapped) = rules.map_app(&app) {
                    *app_map.entry(mapped).or_insert(0.0) += fg;
                }
            }
        }
    }
    let mut apps: Vec<(String, f64)> = app_map.into_iter().collect();
    apps.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let window_total: f64 = apps.iter().map(|a| a.1).sum();

    // Baseline: mean per app over the 7 days before the window.
    let base_start = match chrono::NaiveDate::parse_from_str(day_from, "%Y-%m-%d") {
        Ok(d) => (d - chrono::Duration::days(7))
            .format("%Y-%m-%d")
            .to_string(),
        Err(_) => String::new(),
    };
    let mut base_days: i64 = 0;
    let mut base_app: HashMap<String, f64> = HashMap::new();
    if !base_start.is_empty() {
        if let Ok(mut stmt) = conn
            .prepare("SELECT app, SUM(fg) FROM usage_minute WHERE day>=?1 AND day<?2 GROUP BY app")
        {
            if let Ok(rows) = stmt.query_map(params![base_start, day_from], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            }) {
                for (app, total) in rows.flatten() {
                    if let Some(mapped) = rules.map_app(&app) {
                        *base_app.entry(mapped).or_insert(0.0) += total;
                    }
                }
            }
        }
        base_days = conn
            .query_row(
                "SELECT COUNT(DISTINCT substr(ts,1,10)) FROM active_minute WHERE substr(ts,1,10)>=?1 AND substr(ts,1,10)<?2 AND seconds>0",
                params![base_start, day_from],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0);
    }
    let base_div = base_days.max(1) as f64;

    // Rule: a single app above 2x its own baseline.
    let mut spikes: Vec<(String, f64, f64)> = Vec::new();
    for (app, total) in &apps {
        let base = base_app.get(app).cloned().unwrap_or(0.0) / base_div;
        if *total >= 1200.0 && base >= 300.0 && *total >= base * 2.0 {
            spikes.push((app.clone(), *total, base));
        }
    }
    if let Some((app, total, base)) = spikes.first() {
        items.push(item(
            "warn",
            format!("{} 用量明显偏高", rules.display_name(app)),
            format!(
                "本次统计 {}，是过去 7 天日均 {} 的 {:.1} 倍。",
                dash::fmt_duration(*total),
                dash::fmt_duration(*base),
                total / base
            ),
        ));
    }

    // Rule: late night usage (mapped; ignore filtered).
    let mut late_total = 0.0f64;
    let mut late_fun = 0.0f64;
    if let Ok(mut stmt) = conn.prepare(
        "SELECT app, fg FROM usage_minute WHERE day>=?1 AND day<=?2 AND substr(ts,12,2) >= '22'",
    ) {
        if let Ok(rows) = stmt.query_map(params![day_from, day_to], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
        }) {
            for (app, fg) in rows.flatten() {
                let Some(mapped) = rules.map_app(&app) else {
                    continue;
                };
                late_total += fg;
                if rules.is_entertainment(&mapped) {
                    late_fun += fg;
                }
            }
        }
    }
    if late_total >= 3600.0 || late_fun >= 2700.0 {
        items.push(item(
            "warn",
            "夜间使用偏多".to_string(),
            format!(
                "22 点后共 {}，其中娱乐类 {}。晚睡往往比多用一个小时更影响第二天的状态。",
                dash::fmt_duration(late_total),
                dash::fmt_duration(late_fun)
            ),
        ));
    }

    // Rule: notification pressure (mapped; ignore filtered).
    let mut notif_total: i64 = 0;
    let mut notif_by_app: HashMap<String, i64> = HashMap::new();
    if let Ok(mut stmt) = conn
        .prepare("SELECT app FROM notifications WHERE substr(ts,1,10)>=?1 AND substr(ts,1,10)<=?2")
    {
        if let Ok(rows) = stmt.query_map(params![day_from, day_to], |r| r.get::<_, String>(0)) {
            for app in rows.flatten() {
                if let Some(mapped) = rules.map_app(&app) {
                    notif_total += 1;
                    *notif_by_app.entry(mapped).or_insert(0) += 1;
                }
            }
        }
    }
    if notif_total >= 25 {
        let top = notif_by_app
            .iter()
            .max_by_key(|(_, c)| **c)
            .map(|(a, c)| (a.clone(), *c))
            .unwrap_or_default();
        let top_app = top.0;
        let top_count = top.1;
        if top_count as f64 / notif_total as f64 >= 0.4 {
            items.push(item(
                "info",
                "通知集中在单一来源".to_string(),
                format!(
                    "本次统计共 {} 条通知，其中「{}」占 {} 条（{:.0}%）。可以只静音这一个来源。",
                    notif_total,
                    rules.notif_name(&top_app),
                    top_count,
                    top_count as f64 / notif_total as f64 * 100.0
                ),
            ));
        } else {
            items.push(item(
                "info",
                "通知较多".to_string(),
                format!(
                    "本次统计共 {notif_total} 条通知，没有集中在单一来源，可整体收敛通知权限。"
                ),
            ));
        }
    }

    // Rule: background hog (mapped).
    let mut bg_map: HashMap<String, (f64, f64)> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT app, SUM(bg), SUM(fg) FROM usage_minute WHERE day>=?1 AND day<=?2 GROUP BY app",
    ) {
        if let Ok(rows) = stmt.query_map(params![day_from, day_to], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, f64>(2)?,
            ))
        }) {
            for (app, bg, fg) in rows.flatten() {
                if let Some(mapped) = rules.map_app(&app) {
                    let e = bg_map.entry(mapped).or_insert((0.0, 0.0));
                    e.0 += bg;
                    e.1 += fg;
                }
            }
        }
    }
    if let Some((app, (bg, fg))) = bg_map
        .into_iter()
        .find(|(_, (bg, fg))| *bg >= 7200.0 && *fg < 600.0)
    {
        items.push(item(
            "info",
            "有软件长期在后台".to_string(),
            format!(
                "「{}」后台 {}，前台仅 {}。如果不用，退出它更省电。",
                rules.display_name(&app),
                dash::fmt_duration(bg),
                dash::fmt_duration(fg)
            ),
        ));
    }

    // Rule: total shift vs baseline.
    if !base_start.is_empty() && base_days > 0 && window_total > 0.0 {
        let base_total: f64 = base_app.values().sum::<f64>() / base_div;
        if base_total >= 1800.0 {
            let ratio = window_total / base_total;
            if ratio >= 1.25 || ratio <= 0.75 {
                items.push(item(
                    "info",
                    "总时长与平时不同".to_string(),
                    format!(
                        "本次统计 {}，过去 7 天日均 {}（{}）。",
                        dash::fmt_duration(window_total),
                        dash::fmt_duration(base_total),
                        if ratio >= 1.25 { "偏多" } else { "偏少" }
                    ),
                ));
            }
        }
    }

    // Rule: one app above four hours.
    if let Some((app, total)) = apps.iter().find(|a| a.1 >= 14400.0) {
        items.push(item(
            "warn",
            format!("{} 单次用量很长", rules.display_name(app)),
            format!(
                "本次统计 {} 集中在「{}」。建议每小时起身活动一下。",
                dash::fmt_duration(*total),
                rules.display_name(app)
            ),
        ));
    }

    if items.is_empty() {
        items.push(item(
            "good",
            "整体平稳".to_string(),
            if window_total > 0.0 {
                format!(
                    "本次统计{}，没有明显异常。坚持当前的节奏就好。",
                    dash::fmt_duration(window_total)
                )
            } else {
                "这段区间还没有记录到使用数据。".to_string()
            },
        ));
    }
    items.truncate(4);

    json!({
        "days": days_valid,
        "locked": false,
        "items": items,
        "message": format!("基于近 {} 天真实记录", days_valid),
        "today": today,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE usage_minute(ts TEXT, day TEXT, app TEXT, fg REAL, bg REAL, opens INTEGER);
             CREATE TABLE active_minute(ts TEXT, seconds REAL);
             CREATE TABLE notifications(id TEXT, ts TEXT, aumid TEXT, app TEXT, title TEXT, kind TEXT);
             CREATE TABLE app_rules(id INTEGER PRIMARY KEY, kind TEXT, pattern TEXT, action TEXT, value TEXT);
             CREATE TABLE categories(id INTEGER PRIMARY KEY, name TEXT, color TEXT);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn locked_below_three_valid_days() {
        let conn = memory_conn();
        let rules = Rules::default();
        let v = build(&conn, &rules, "2026-12-28", "2026-12-28", "2026-12-28", 2);
        assert_eq!(v["locked"], true);
        assert!(v["items"].as_array().unwrap().is_empty());
    }

    #[test]
    fn spike_rule_respects_ignore_and_rename() {
        let conn = memory_conn();
        conn.execute_batch(
            "INSERT INTO active_minute VALUES('2026-12-20 10:00', 600),('2026-12-21 10:00', 600),('2026-12-22 10:00', 600);
             INSERT INTO usage_minute VALUES('2026-12-28 10:00','2026-12-28','a.exe',3600,0,1);
             INSERT INTO usage_minute VALUES('2026-12-20 10:00','2026-12-20','a.exe',600,0,1);
             INSERT INTO usage_minute VALUES('2026-12-21 10:00','2026-12-21','a.exe',600,0,1);
             INSERT INTO usage_minute VALUES('2026-12-22 10:00','2026-12-22','a.exe',600,0,1);
             INSERT INTO app_rules(kind,pattern,action,value) VALUES('rename','a.exe','rename','我的应用');",
        )
        .unwrap();
        let rules = Rules::load(&conn);
        let v = build(&conn, &rules, "2026-12-28", "2026-12-28", "2026-12-28", 3);
        let items = v["items"].as_array().unwrap();
        assert!(items
            .iter()
            .any(|i| i["title"].as_str().unwrap_or("").contains("我的应用")));
    }
}
