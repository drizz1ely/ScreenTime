use crate::db::{self, SCHEMA_VERSION};
use crate::paths;
use crate::rules::Rules;
use chrono::{Local, TimeZone};
use rusqlite::Connection;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn csv_field(s: &str) -> String {
    let mut v = s.to_string();
    if v.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        v.insert(0, '\'');
    }
    if v.contains([',', '"', '\n', '\r']) || v.starts_with(' ') || v.ends_with(' ') {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v
    }
}

pub fn documents_dir() -> PathBuf {
    use windows_sys::Win32::UI::Shell::SHGetFolderPathW;
    unsafe {
        let mut buf = [0u16; 260];
        let hr = SHGetFolderPathW(0, 0x0005, 0, 0, buf.as_mut_ptr());
        if hr >= 0 {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if len > 0 {
                return PathBuf::from(String::from_utf16_lossy(&buf[..len]));
            }
        }
    }
    let mut p = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    p.push("Documents");
    p
}

pub fn default_export_dir() -> PathBuf {
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    documents_dir()
        .join("ScreenTime")
        .join(format!("导出-{stamp}"))
}

fn fmt_ms(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

pub struct ExportResult {
    pub dir: PathBuf,
    pub summary_rows: usize,
    pub session_rows: usize,
}

pub fn export_to_dir(conn: &Connection, dir: &Path) -> Result<ExportResult, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("无法创建导出目录：{e}"))?;
    let rules = Rules::load(conn);

    // summary: day x mapped app, same口径 as the dashboard.
    let mut summary_map: BTreeMap<(String, String), (f64, f64, i64)> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT day, app, SUM(fg), SUM(bg), SUM(opens) FROM usage_minute GROUP BY day, app ORDER BY day")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for (day, app, fg, bg, opens) in rows.flatten() {
            let Some(mapped) = rules.map_app(&app) else {
                continue;
            };
            let e = summary_map.entry((day, mapped)).or_insert((0.0, 0.0, 0));
            e.0 += fg;
            e.1 += bg;
            e.2 += opens;
        }
    }
    let mut summary_rows: Vec<(String, String, String, String, f64, f64, i64)> = summary_map
        .into_iter()
        .map(|((day, app), (fg, bg, opens))| {
            let name = rules.display_name(&app);
            let cat = rules.category(&app);
            (day, app, name, cat, fg, bg, opens)
        })
        .collect();
    summary_rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(b.4.partial_cmp(&a.4).unwrap_or(std::cmp::Ordering::Equal))
    });

    let mut summary_csv = String::from("\u{feff}day,app,name,category,fg_secs,bg_secs,opens\n");
    let mut summary_json = Vec::new();
    for (day, app, name, cat, fg, bg, opens) in &summary_rows {
        summary_csv.push_str(&format!(
            "{},{},{},{},{:.2},{:.2},{}\n",
            csv_field(day),
            csv_field(app),
            csv_field(name),
            csv_field(cat),
            fg,
            bg,
            opens
        ));
        summary_json.push(json!({
            "day": day,
            "app": app,
            "name": name,
            "category": cat,
            "fg_secs": fg,
            "bg_secs": bg,
            "opens": opens,
        }));
    }
    std::fs::write(dir.join("summary.csv"), summary_csv)
        .map_err(|e| format!("写入 summary.csv 失败：{e}"))?;

    // sessions detail: title only when captured, notification titles never exported.
    let mut sessions_csv =
        String::from("\u{feff}app,name,title,started_at,ended_at,fg_secs,source\n");
    let mut sessions_json = Vec::new();
    let has_sessions: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='sessions'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        > 0;
    if has_sessions {
        let mut stmt = conn
            .prepare("SELECT app, title, started_at, ended_at, fg_secs, source FROM sessions ORDER BY started_at")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, f64>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for (app, title, started, ended, fg, source) in rows.flatten() {
            let Some(mapped) = rules.map_app(&app) else {
                continue;
            };
            let name = rules.display_name(&mapped);
            let title_s = title.unwrap_or_default();
            let started_s = fmt_ms(started);
            let ended_s = ended.map(fmt_ms).unwrap_or_default();
            sessions_csv.push_str(&format!(
                "{},{},{},{},{},{:.2},{}\n",
                csv_field(&mapped),
                csv_field(&name),
                csv_field(&title_s),
                csv_field(&started_s),
                csv_field(&ended_s),
                fg,
                csv_field(&source)
            ));
            sessions_json.push(json!({
                "app": mapped,
                "name": name,
                "title": if title_s.is_empty() { serde_json::Value::Null } else { json!(title_s) },
                "started_at": started_s,
                "ended_at": if ended_s.is_empty() { serde_json::Value::Null } else { json!(ended_s) },
                "fg_secs": fg,
                "source": source,
            }));
        }
    }
    std::fs::write(dir.join("sessions.csv"), sessions_csv)
        .map_err(|e| format!("写入 sessions.csv 失败：{e}"))?;

    let meta = json!({
        "app": "ScreenTime",
        "app_version": env!("CARGO_PKG_VERSION"),
        "schema_version": SCHEMA_VERSION,
        "exported_at": Local::now().to_rfc3339(),
        "range": "all",
        "notes": "通知标题不导出；sessions.title 仅在开启标题采集时存在",
        "rules": {
            "app_rules": db::list_rules(conn).unwrap_or_default().iter().map(|r| json!({
                "kind": r.kind, "pattern": r.pattern, "value": r.value
            })).collect::<Vec<_>>(),
            "categories": rules.all_categories(),
        },
        "summary": summary_json,
        "sessions": sessions_json,
    });
    std::fs::write(
        dir.join("export.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|e| format!("写入 export.json 失败：{e}"))?;

    Ok(ExportResult {
        dir: dir.to_path_buf(),
        summary_rows: summary_rows.len(),
        session_rows: sessions_json.len(),
    })
}

pub fn run_cli(args: &[String]) -> i32 {
    let dir = args
        .iter()
        .position(|a| a == "--export")
        .and_then(|i| args.get(i + 1))
        .filter(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .unwrap_or_else(default_export_dir);
    if !paths::db_path().exists() {
        eprintln!("未找到 ScreenTime 数据库：{}", paths::db_path().display());
        return 1;
    }
    match db::open_existing() {
        Ok(conn) => match export_to_dir(&conn, &dir) {
            Ok(res) => {
                println!(
                    "已导出 {} 条汇总、{} 条会话到 {}",
                    res.summary_rows,
                    res.session_rows,
                    res.dir.display()
                );
                0
            }
            Err(e) => {
                eprintln!("导出失败：{e}");
                1
            }
        },
        Err(e) => {
            eprintln!("打开数据库失败：{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_field_prevents_formula_injection_and_quotes() {
        assert_eq!(csv_field("=1+1"), "'=1+1");
        assert_eq!(csv_field("+SUM(A1)"), "'+SUM(A1)");
        assert_eq!(csv_field("-1"), "'-1");
        assert_eq!(csv_field("@cmd"), "'@cmd");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn exports_v1_database_without_sessions_table() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE usage_minute(ts TEXT, day TEXT, app TEXT, fg REAL, bg REAL, opens INTEGER);
             INSERT INTO usage_minute VALUES('2026-12-28 10:00','2026-12-28','chrome.exe',30,0,1);",
        )
        .unwrap();
        let dir =
            std::env::temp_dir().join(format!("screentime_export_v1_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let res = export_to_dir(&conn, &dir).unwrap();
        assert_eq!(res.summary_rows, 1);
        assert_eq!(res.session_rows, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exports_summary_and_sessions_with_rules() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE usage_minute(ts TEXT, day TEXT, app TEXT, fg REAL, bg REAL, opens INTEGER);
             CREATE TABLE sessions(id INTEGER PRIMARY KEY, app TEXT, title TEXT, started_at INTEGER, ended_at INTEGER, fg_secs REAL, source TEXT);
             CREATE TABLE app_rules(id INTEGER PRIMARY KEY, kind TEXT, pattern TEXT, action TEXT, value TEXT);
             CREATE TABLE categories(id INTEGER PRIMARY KEY, name TEXT, color TEXT);
             INSERT INTO usage_minute VALUES('2026-12-28 10:00','2026-12-28','a.exe',30,0,1);
             INSERT INTO usage_minute VALUES('2026-12-28 10:01','2026-12-28','b.exe',60,0,2);
             INSERT INTO usage_minute VALUES('2026-12-28 10:02','2026-12-28','bad.exe',40,0,1);
             INSERT INTO app_rules(kind,pattern,action,value) VALUES('merge','a.exe','merge','b.exe');
             INSERT INTO app_rules(kind,pattern,action,value) VALUES('ignore','bad.exe','ignore',NULL);
             INSERT INTO sessions(app,title,started_at,ended_at,fg_secs,source) VALUES('b.exe','=title',0,1000,1.0,'win');",
        )
        .unwrap();
        let dir =
            std::env::temp_dir().join(format!("screentime_export_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let res = export_to_dir(&conn, &dir).unwrap();
        assert_eq!(res.summary_rows, 1);
        assert_eq!(res.session_rows, 1);
        let summary = std::fs::read_to_string(dir.join("summary.csv")).unwrap();
        assert!(summary.contains("b.exe"));
        assert!(summary.contains("90.00"));
        assert!(!summary.contains("bad.exe"));
        let sessions = std::fs::read_to_string(dir.join("sessions.csv")).unwrap();
        assert!(sessions.contains("'=title"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
