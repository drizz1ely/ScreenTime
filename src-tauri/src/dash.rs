use crate::rules::Rules;
use crate::{advice, db};
use chrono::{Duration, Local};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;

pub fn fmt_duration(secs: f64) -> String {
    let total = secs.round() as i64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    if total <= 0 {
        "0 分钟".to_string()
    } else if h > 0 {
        if m > 0 {
            format!("{h} 小时 {m} 分")
        } else {
            format!("{h} 小时")
        }
    } else if m > 0 {
        format!("{m} 分钟")
    } else {
        format!("{total} 秒")
    }
}

#[derive(Clone)]
struct Bucket {
    key: String,
    label: String,
    total: f64,
    fg: f64,
    bg: f64,
    opens: i64,
    active: f64,
    notif: i64,
    future: bool,
    current: bool,
}

fn bucket_json(b: &Bucket) -> Value {
    json!({
        "key": b.key, "label": b.label, "total": b.total, "fg": b.fg, "bg": b.bg,
        "opens": b.opens, "active": b.active, "notif": b.notif,
        "future": b.future, "current": b.current,
        "text": fmt_duration(b.total),
    })
}

#[derive(Clone)]
struct NotifRow {
    day: String,
    hour: String,
    app: String,
    title: String,
}

fn load_notifications(
    conn: &Connection,
    rules: &Rules,
    start_s: &str,
    today_s: &str,
) -> Vec<NotifRow> {
    let mut out = Vec::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT ts, app, COALESCE(title,'') FROM notifications WHERE substr(ts,1,10)>=?1 AND substr(ts,1,10)<=?2 ORDER BY ts DESC",
    ) else {
        return out;
    };
    let Ok(rows) = stmt.query_map(params![start_s, today_s], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return out;
    };
    for (ts, app, title) in rows.flatten() {
        let Some(mapped) = rules.map_app(&app) else {
            continue;
        };
        let day = ts.get(0..10).unwrap_or("").to_string();
        let hour = ts.get(11..13).unwrap_or("").to_string();
        out.push(NotifRow {
            day,
            hour,
            app: mapped,
            title,
        });
    }
    out
}

fn usage_rows_window(
    conn: &Connection,
    rules: &Rules,
    day_from: &str,
    day_to: &str,
    hour: Option<&str>,
) -> HashMap<String, (f64, f64, i64)> {
    let mut agg: HashMap<String, (f64, f64, i64)> = HashMap::new();
    let mut sql = String::from(
        "SELECT app, fg, bg, opens FROM usage_minute WHERE day>=?1 AND day<=?2",
    );
    if hour.is_some() {
        sql.push_str(" AND substr(ts,12,2)=?3");
    }
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return agg;
    };
    let mut add_row = |app: String, fg: f64, bg: f64, opens: i64| {
        let Some(mapped) = rules.map_app(&app) else {
            return;
        };
        let e = agg.entry(mapped).or_insert((0.0, 0.0, 0));
        e.0 += fg;
        e.1 += bg;
        e.2 += opens;
    };
    if let Some(h) = hour {
        if let Ok(rows) = stmt.query_map(params![day_from, day_to, h], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        }) {
            for (app, fg, bg, opens) in rows.flatten() {
                add_row(app, fg, bg, opens);
            }
        }
    } else if let Ok(rows) = stmt.query_map(params![day_from, day_to], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, f64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    }) {
        for (app, fg, bg, opens) in rows.flatten() {
            add_row(app, fg, bg, opens);
        }
    }
    agg
}

fn filter_notifs<'a>(
    notifs: &'a [NotifRow],
    day_from: &str,
    day_to: &str,
    hour: Option<&str>,
) -> Vec<&'a NotifRow> {
    notifs
        .iter()
        .filter(|n| {
            n.day.as_str() >= day_from
                && n.day.as_str() <= day_to
                && hour.map(|h| n.hour == h).unwrap_or(true)
        })
        .collect()
}

pub fn build(conn: &Connection, range: &str, sel: Option<&str>) -> Result<Value, String> {
    let now = Local::now();
    let today = now.date_naive();
    let is_hour = range == "today" || range == "day";
    let (start, count) = match range {
        "week" => (today - Duration::days(6), 7usize),
        "month" => (today - Duration::days(29), 30usize),
        _ => (today, 24usize),
    };
    let start_s = start.format("%Y-%m-%d").to_string();
    let today_s = today.format("%Y-%m-%d").to_string();
    let effective_range = if is_hour { "today" } else { range };
    let rules = Rules::load(conn);

    // Mapped usage for the full bucket window.
    let mut hour_usage: HashMap<String, (f64, f64, i64)> = HashMap::new();
    let mut day_usage: HashMap<String, (f64, f64, i64)> = HashMap::new();
    if is_hour {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT ts, app, fg, bg, opens FROM usage_minute WHERE day=?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![today_s], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            }) {
                for (ts, app, fg, bg, opens) in rows.flatten() {
                    let Some(mapped) = rules.map_app(&app) else {
                        continue;
                    };
                    let hour = ts.get(11..13).unwrap_or("").to_string();
                    let e = hour_usage.entry(hour).or_insert((0.0, 0.0, 0));
                    let _ = mapped;
                    e.0 += fg;
                    e.1 += bg;
                    e.2 += opens;
                }
            }
        }
    } else if let Ok(mut stmt) = conn.prepare(
        "SELECT day, app, fg, bg, opens FROM usage_minute WHERE day>=?1 AND day<=?2",
    ) {
        if let Ok(rows) = stmt.query_map(params![start_s, today_s], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        }) {
            for (day, app, fg, bg, opens) in rows.flatten() {
                if rules.map_app(&app).is_none() {
                    continue;
                }
                let e = day_usage.entry(day).or_insert((0.0, 0.0, 0));
                e.0 += fg;
                e.1 += bg;
                e.2 += opens;
            }
        }
    }

    let notifs = load_notifications(conn, &rules, &start_s, &today_s);

    let mut buckets: Vec<Bucket> = Vec::with_capacity(count);
    if is_hour {
        let cur_h = now.format("%H").to_string().parse::<usize>().unwrap_or(0);
        for h in 0..24usize {
            buckets.push(Bucket {
                key: format!("{} {:02}:00", today_s, h),
                label: format!("{h:02}"),
                total: 0.0,
                fg: 0.0,
                bg: 0.0,
                opens: 0,
                active: 0.0,
                notif: 0,
                future: h > cur_h,
                current: h == cur_h,
            });
        }
        for (hour, (fg, bg, opens)) in &hour_usage {
            if let Ok(h) = hour.parse::<usize>() {
                if h < 24 {
                    let b = &mut buckets[h];
                    b.fg = *fg;
                    b.bg = *bg;
                    b.opens = *opens;
                    b.total = *fg;
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare(
            "SELECT substr(ts,12,2), SUM(seconds) FROM active_minute WHERE substr(ts,1,10)=?1 GROUP BY 1",
        ) {
            if let Ok(rows) = stmt.query_map(params![today_s], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            }) {
                for (hour, secs) in rows.flatten() {
                    if let Ok(h) = hour.parse::<usize>() {
                        if h < 24 {
                            buckets[h].active = secs;
                        }
                    }
                }
            }
        }
        for n in &notifs {
            if n.day == today_s {
                if let Ok(h) = n.hour.parse::<usize>() {
                    if h < 24 {
                        buckets[h].notif += 1;
                    }
                }
            }
        }
    } else {
        let mut day_active: HashMap<String, f64> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT substr(ts,1,10), SUM(seconds) FROM active_minute WHERE substr(ts,1,10)>=?1 AND substr(ts,1,10)<=?2 GROUP BY 1",
        ) {
            if let Ok(rows) = stmt.query_map(params![start_s, today_s], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            }) {
                for (day, secs) in rows.flatten() {
                    day_active.insert(day, secs);
                }
            }
        }
        let mut day_notif: HashMap<String, i64> = HashMap::new();
        for n in &notifs {
            *day_notif.entry(n.day.clone()).or_insert(0) += 1;
        }
        for i in 0..count {
            let d = start + Duration::days(i as i64);
            let key = d.format("%Y-%m-%d").to_string();
            let u = day_usage.get(&key).cloned().unwrap_or((0.0, 0.0, 0));
            let is_today = key == today_s;
            buckets.push(Bucket {
                label: d.format("%m/%d").to_string(),
                total: u.0,
                fg: u.0,
                bg: u.1,
                opens: u.2,
                active: day_active.get(&key).cloned().unwrap_or(0.0),
                notif: day_notif.get(&key).cloned().unwrap_or(0),
                future: false,
                current: is_today,
                key,
            });
        }
    }

    let today_bucket = buckets.iter().find(|b| b.current).cloned().map(|b| bucket_json(&b));
    let today_fg = if is_hour {
        hour_usage.values().map(|(fg, _, _)| *fg).sum()
    } else {
        day_usage.get(&today_s).map(|u| u.0).unwrap_or(0.0)
    };
    let total: f64 = buckets.iter().map(|b| b.total).sum();
    let total_active: f64 = buckets.iter().map(|b| b.active).sum();
    let total_bg: f64 = buckets.iter().map(|b| b.bg).sum();
    let total_notif: i64 = buckets.iter().map(|b| b.notif).sum();

    let sel_norm = sel
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty() && s != "all");
    let (day_from, day_to, hour_filter) = match &sel_norm {
        Some(k) if is_hour && k.len() >= 13 && k.is_ascii() => {
            let day = k.get(0..10).unwrap_or(k).to_string();
            let hour = k.get(11..13).unwrap_or("").to_string();
            (day.clone(), day, Some(hour))
        }
        Some(k) => (k.clone(), k.clone(), None),
        None => (start_s.clone(), today_s.clone(), None),
    };

    let apps_agg = usage_rows_window(conn, &rules, &day_from, &day_to, hour_filter.as_deref());
    let sel_notifs = filter_notifs(&notifs, &day_from, &day_to, hour_filter.as_deref());
    let mut notif_counts: HashMap<String, i64> = HashMap::new();
    for n in &sel_notifs {
        *notif_counts.entry(n.app.clone()).or_insert(0) += 1;
    }

    let mut collected: Vec<(String, f64, f64, i64)> = apps_agg
        .iter()
        .map(|(app, (fg, bg, opens))| (app.clone(), *fg, *bg, *opens))
        .filter(|(_, fg, bg, _)| fg + bg > 0.0)
        .collect();
    let max_fg = collected
        .iter()
        .map(|(_, fg, _, _)| *fg)
        .fold(0.0f64, f64::max);
    collected.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
    });
    let apps: Vec<Value> = collected
        .into_iter()
        .take(60)
        .map(|(app, fg, bg, opens)| {
            let name = rules.display_name(&app);
            let cat = rules.category(&app);
            let color = rules.category_color(&cat);
            let notif = notif_counts.get(&app).cloned().unwrap_or(0);
            json!({
                "app": app,
                "name": name,
                "category": cat,
                "color": color,
                "fg": fg,
                "bg": bg,
                "total": fg,
                "fg_text": fmt_duration(fg),
                "bg_text": fmt_duration(bg),
                "total_text": fmt_duration(fg),
                "opens": opens,
                "notif": notif,
                "background_only": fg <= 0.0 && bg > 0.0,
                "pct": if max_fg > 0.0 { fg / max_fg * 100.0 } else { 0.0 },
            })
        })
        .collect();

    let m_fg: f64 = apps_agg.values().map(|v| v.0).sum();
    let m_bg: f64 = apps_agg.values().map(|v| v.1).sum();
    let m_opens: i64 = apps_agg.values().map(|v| v.2).sum();
    let m_active: f64 = {
        let mut sql = String::from(
            "SELECT SUM(seconds) FROM active_minute WHERE substr(ts,1,10) >= ?1 AND substr(ts,1,10) <= ?2",
        );
        if hour_filter.is_some() {
            sql.push_str(" AND substr(ts,12,2) = ?3");
        }
        conn.prepare(&sql)
            .ok()
            .and_then(|mut stmt| {
                if let Some(h) = hour_filter.as_deref() {
                    stmt.query_row(params![day_from, day_to, h], |r| {
                        Ok(r.get::<_, Option<f64>>(0)?.unwrap_or(0.0))
                    })
                    .ok()
                } else {
                    stmt.query_row(params![day_from, day_to], |r| {
                        Ok(r.get::<_, Option<f64>>(0)?.unwrap_or(0.0))
                    })
                    .ok()
                }
            })
            .unwrap_or(0.0)
    };
    let m_notif = sel_notifs.len() as i64;
    let metrics = json!({
        "fg": m_fg, "bg": m_bg, "opens": m_opens, "active": m_active, "notif": m_notif,
        "fg_text": fmt_duration(m_fg), "bg_text": fmt_duration(m_bg), "active_text": fmt_duration(m_active),
    });

    // Notification sources: mapped + ignore filtered, top 8 with latest 2 non-empty titles.
    let mut src_counts: HashMap<String, i64> = HashMap::new();
    let mut src_titles: HashMap<String, Vec<String>> = HashMap::new();
    for n in &sel_notifs {
        *src_counts.entry(n.app.clone()).or_insert(0) += 1;
        if !n.title.trim().is_empty() {
            let e = src_titles.entry(n.app.clone()).or_default();
            if e.len() < 2 {
                e.push(n.title.clone());
            }
        }
    }
    let mut src_vec: Vec<(String, i64)> = src_counts.into_iter().collect();
    src_vec.sort_by(|a, b| b.1.cmp(&a.1));
    src_vec.truncate(8);
    let sources: Vec<Value> = src_vec
        .into_iter()
        .map(|(app, count)| {
            let titles = src_titles.remove(&app).unwrap_or_default();
            json!({
                "app": app,
                "name": rules.notif_name(&app),
                "count": count,
                "titles": titles,
            })
        })
        .collect();

    let days_valid = db::valid_days(conn);
    let adv = advice::build(conn, &rules, &today_s, &day_from, &day_to, days_valid);

    Ok(json!({
        "range": effective_range,
        "is_hour": is_hour,
        "sel": sel_norm,
        "start": start_s,
        "today": today_s,
        "now": now.format("%H:%M").to_string(),
        "total": total,
        "total_active": total_active,
        "total_bg": total_bg,
        "total_notif": total_notif,
        "total_text": fmt_duration(total),
        "active_text": fmt_duration(total_active),
        "total_bg_text": fmt_duration(total_bg),
        "buckets": buckets.iter().map(bucket_json).collect::<Vec<_>>(),
        "today_bucket": today_bucket,
        "today_fg": today_fg,
        "today_fg_text": fmt_duration(today_fg),
        "apps": apps,
        "metrics": metrics,
        "notif_sources": sources,
        "advice": adv,
        "updated_at": now.timestamp(),
    }))
}

pub fn app_detail(conn: &Connection, app: &str, range: &str) -> Result<Value, String> {
    let rules = Rules::load(conn);
    let target = rules.map_app(app).unwrap_or_else(|| app.to_lowercase());
    let today = Local::now().date_naive();
    if range == "week" || range == "month" {
        let days = if range == "week" { 7 } else { 30 };
        let start = (today - Duration::days(days - 1))
            .format("%Y-%m-%d")
            .to_string();
        let mut stmt = conn
            .prepare("SELECT day, app, fg FROM usage_minute WHERE day>=?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![start], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut by_day: HashMap<String, f64> = HashMap::new();
        for (d, a, fg) in rows.flatten() {
            if rules.map_app(&a).as_deref() == Some(target.as_str()) {
                *by_day.entry(d).or_insert(0.0) += fg;
            }
        }
        let mut points: Vec<(String, f64)> = by_day.into_iter().collect();
        points.sort_by(|a, b| a.0.cmp(&b.0));
        let points: Vec<Value> = points
            .into_iter()
            .map(|(d, fg)| json!({"key": d, "label": d[5..].to_string(), "value": fg}))
            .collect();
        Ok(json!({"mode": "day", "points": points}))
    } else {
        let day = today.format("%Y-%m-%d").to_string();
        let mut stmt = conn
            .prepare("SELECT ts, app, fg FROM usage_minute WHERE day=?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![day], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut hours = [0.0f64; 24];
        for (ts, a, fg) in rows.flatten() {
            if rules.map_app(&a).as_deref() == Some(target.as_str()) {
                if let Ok(h) = ts.get(11..13).unwrap_or("").parse::<usize>() {
                    if h < 24 {
                        hours[h] += fg;
                    }
                }
            }
        }
        let points: Vec<Value> = (0..24)
            .map(|h| {
                json!({
                    "key": format!("{h:02}"),
                    "label": format!("{h:02}"),
                    "value": hours[h],
                })
            })
            .collect();
        Ok(json!({"mode": "hour", "points": points}))
    }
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
             CREATE TABLE app_meta(app TEXT PRIMARY KEY, display TEXT, exe TEXT, category TEXT, first_seen TEXT, last_seen TEXT, merged_into TEXT);
             CREATE TABLE settings(k TEXT PRIMARY KEY, v TEXT);
             CREATE TABLE app_rules(id INTEGER PRIMARY KEY, kind TEXT, pattern TEXT, action TEXT, value TEXT);
             CREATE TABLE categories(id INTEGER PRIMARY KEY, name TEXT, color TEXT);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn fmt_duration_handles_units() {
        assert_eq!(fmt_duration(0.0), "0 分钟");
        assert_eq!(fmt_duration(45.0), "45 秒");
        assert_eq!(fmt_duration(120.0), "2 分钟");
        assert_eq!(fmt_duration(3600.0), "1 小时");
        assert_eq!(fmt_duration(3900.0), "1 小时 5 分");
    }

    #[test]
    fn rules_apply_to_apps_and_metrics() {
        let conn = memory_conn();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let ts = format!("{today} 10:00");
        conn.execute(
            "INSERT INTO usage_minute VALUES(?1,?2,'a.exe',30,0,1),(?1,?2,'b.exe',60,0,2),(?1,?2,'bad.exe',50,0,1)",
            params![ts, today],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO app_rules(kind,pattern,action,value) VALUES('merge','a.exe','merge','b.exe');
             INSERT INTO app_rules(kind,pattern,action,value) VALUES('ignore','bad.exe','ignore',NULL);
             INSERT INTO active_minute VALUES('2026-12-28 10:00', 120);",
        )
        .unwrap();
        let v = build(&conn, "today", None).unwrap();
        let apps = v["apps"].as_array().unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0]["app"], "b.exe");
        assert_eq!(apps[0]["fg"], 90.0);
        assert_eq!(v["metrics"]["fg"], 90.0);
    }

    #[test]
    fn today_fg_sums_all_hours_of_today() {
        let conn = memory_conn();
        let today = Local::now().format("%Y-%m-%d").to_string();
        conn.execute(
            "INSERT INTO usage_minute VALUES(?1,?2,'a.exe',30,0,1),(?3,?2,'a.exe',60,0,1)",
            params![format!("{today} 10:00"), today, format!("{today} 11:00")],
        )
        .unwrap();
        let v = build(&conn, "today", None).unwrap();
        assert_eq!(v["today_fg"], 90.0);
        assert_eq!(v["today_fg_text"], "1 分钟");
    }

    #[test]
    fn sel_filter_limits_apps() {
        let conn = memory_conn();
        let today = Local::now().format("%Y-%m-%d").to_string();
        conn.execute(
            "INSERT INTO usage_minute VALUES(?1,?2,'a.exe',30,0,1),(?3,?2,'a.exe',60,0,1)",
            params![format!("{today} 10:00"), today, format!("{today} 11:00")],
        )
        .unwrap();
        let sel = format!("{today} 10:00");
        let v = build(&conn, "today", Some(&sel)).unwrap();
        assert_eq!(v["metrics"]["fg"], 30.0);
        assert_eq!(v["apps"][0]["fg"], 30.0);
    }
}
