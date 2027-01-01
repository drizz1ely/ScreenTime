use crate::paths;
use crate::rules::{self, Rule, Rules, BUILTIN_CATEGORIES};
use chrono::{Duration, Local};
use rusqlite::{params, Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: i64 = 3;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS usage_minute(
  ts    TEXT NOT NULL,
  day   TEXT NOT NULL,
  app   TEXT NOT NULL,
  fg    REAL NOT NULL DEFAULT 0,
  bg    REAL NOT NULL DEFAULT 0,
  opens INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(ts, app)
);
CREATE INDEX IF NOT EXISTS idx_usage_day ON usage_minute(day);

CREATE TABLE IF NOT EXISTS active_minute(
  ts      TEXT PRIMARY KEY,
  seconds REAL NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS notifications(
  id    TEXT PRIMARY KEY,
  ts    TEXT NOT NULL,
  aumid TEXT,
  app   TEXT,
  title TEXT,
  kind  TEXT
);
CREATE INDEX IF NOT EXISTS idx_notif_ts ON notifications(ts);

CREATE TABLE IF NOT EXISTS app_meta(
  app         TEXT PRIMARY KEY,
  display     TEXT,
  exe         TEXT,
  category    TEXT,
  first_seen  TEXT,
  last_seen   TEXT,
  merged_into TEXT
);

CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS app_limits(
  app           TEXT PRIMARY KEY,
  daily_minutes INTEGER NOT NULL CHECK(daily_minutes BETWEEN 1 AND 1440)
);
CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS heartbeat(id INTEGER PRIMARY KEY CHECK(id=1), ts TEXT, pid INTEGER, epoch INTEGER);

CREATE TABLE IF NOT EXISTS sessions(
  id         INTEGER PRIMARY KEY,
  app        TEXT NOT NULL,
  title      TEXT,
  started_at INTEGER NOT NULL,
  ended_at   INTEGER,
  fg_secs    REAL NOT NULL DEFAULT 0,
  source     TEXT NOT NULL DEFAULT 'win'
);
CREATE INDEX IF NOT EXISTS idx_sessions_app_time ON sessions(app, started_at);

CREATE TABLE IF NOT EXISTS categories(
  id    INTEGER PRIMARY KEY,
  name  TEXT UNIQUE NOT NULL,
  color TEXT
);

CREATE TABLE IF NOT EXISTS app_rules(
  id      INTEGER PRIMARY KEY,
  kind    TEXT NOT NULL,
  pattern TEXT NOT NULL,
  action  TEXT NOT NULL,
  value   TEXT,
  UNIQUE(kind, pattern)
);
"#;

const V2_NEW_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS sessions(
  id         INTEGER PRIMARY KEY,
  app        TEXT NOT NULL,
  title      TEXT,
  started_at INTEGER NOT NULL,
  ended_at   INTEGER,
  fg_secs    REAL NOT NULL DEFAULT 0,
  source     TEXT NOT NULL DEFAULT 'win'
);
CREATE INDEX IF NOT EXISTS idx_sessions_app_time ON sessions(app, started_at);

CREATE TABLE IF NOT EXISTS categories(
  id    INTEGER PRIMARY KEY,
  name  TEXT UNIQUE NOT NULL,
  color TEXT
);

CREATE TABLE IF NOT EXISTS app_rules(
  id      INTEGER PRIMARY KEY,
  kind    TEXT NOT NULL,
  pattern TEXT NOT NULL,
  action  TEXT NOT NULL,
  value   TEXT,
  UNIQUE(kind, pattern)
);
"#;

fn schema_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(0)
}

fn has_table(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        params![name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        > 0
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    let mut ok = false;
    if let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) {
            ok = rows.flatten().any(|c| c.eq_ignore_ascii_case(column));
        }
    }
    ok
}

fn sql_quote_path(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

/// Snapshot the existing DB into `dir` before a schema migration.
pub fn backup_before_migration_to(
    conn: &Connection,
    dir: &Path,
    prefix: &str,
) -> rusqlite::Result<PathBuf> {
    std::fs::create_dir_all(dir).map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
            Some(e.to_string()),
        )
    })?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let mut path = dir.join(format!("{prefix}-{stamp}.db"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{prefix}-{stamp}-{n}.db"));
        n += 1;
    }
    conn.execute_batch(&format!("VACUUM INTO '{}'", sql_quote_path(&path)))?;
    paths::log(&format!("pre-migration backup: {}", path.display()));
    Ok(path)
}

/// Snapshot the existing DB before a schema migration. Returns the backup path.
fn backup_before_migration(conn: &Connection, prefix: &str) -> rusqlite::Result<PathBuf> {
    backup_before_migration_to(conn, &paths::backups_dir(), prefix)
}

const V3_NEW_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS app_limits(
  app           TEXT PRIMARY KEY,
  daily_minutes INTEGER NOT NULL CHECK(daily_minutes BETWEEN 1 AND 1440)
);
"#;

fn migrate_schema(conn: &mut Connection) -> rusqlite::Result<()> {
    let version = schema_version(conn);
    if version >= SCHEMA_VERSION {
        conn.execute_batch(SCHEMA)?;
        return Ok(());
    }
    let has_v1 = has_table(conn, "usage_minute");
    if !has_v1 {
        conn.execute_batch(SCHEMA)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        return Ok(());
    }
    let tx = conn.transaction()?;
    if !has_column(&tx, "app_meta", "merged_into") {
        tx.execute_batch("ALTER TABLE app_meta ADD COLUMN merged_into TEXT")?;
    }
    tx.execute_batch(V2_NEW_TABLES)?;
    tx.execute_batch(V3_NEW_TABLES)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

/// Open the single writer connection, creating or migrating the schema as needed.
pub fn open() -> rusqlite::Result<Connection> {
    paths::ensure();
    let _ = std::fs::create_dir_all(paths::backups_dir());
    let path = paths::db_path();
    let existed = path.exists();
    let mut conn = Connection::open(&path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    let _ = conn.pragma_update(None, "synchronous", "NORMAL");

    let version = schema_version(&conn);
    if existed && version < SCHEMA_VERSION && has_table(&conn, "usage_minute") {
        if version < 2 {
            backup_before_migration(&conn, "pre-v2")?;
        }
        if version < 3 {
            backup_before_migration(&conn, "pre-v3")?;
        }
    }
    migrate_schema(&mut conn)?;
    let _ = close_stale_sessions(&conn);
    Ok(conn)
}

/// Open a read-only connection for dashboard/tray/icon reads (WAL allows concurrent readers).
pub fn open_readonly() -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        paths::db_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(conn)
}

/// Open an existing DB for CLI export without creating one when missing.
pub fn open_existing() -> rusqlite::Result<Connection> {
    let path = paths::db_path();
    let conn = Connection::open(&path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(conn)
}

pub fn upsert_usage(
    conn: &Connection,
    ts: &str,
    app: &str,
    fg: f64,
    bg: f64,
    opens: i64,
) -> rusqlite::Result<()> {
    let day = &ts[..ts.len().min(10)];
    conn.execute(
        "INSERT INTO usage_minute(ts, day, app, fg, bg, opens) VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(ts, app) DO UPDATE SET fg = fg + excluded.fg, bg = bg + excluded.bg, opens = opens + excluded.opens",
        params![ts, day, app, fg, bg, opens],
    )?;
    Ok(())
}

pub fn upsert_active(conn: &Connection, ts: &str, secs: f64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO active_minute(ts, seconds) VALUES(?1,?2)
         ON CONFLICT(ts) DO UPDATE SET seconds = seconds + excluded.seconds",
        params![ts, secs],
    )?;
    Ok(())
}

pub fn remember_app(conn: &Connection, app: &str, exe: &str, now: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO app_meta(app, display, exe, category, first_seen, last_seen) VALUES(?1,?2,?3,?4,?5,?5)
         ON CONFLICT(app) DO UPDATE SET last_seen = excluded.last_seen, exe = excluded.exe",
        params![app, display_name(app), exe, category(app), now],
    )?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct SessionRow {
    pub app: String,
    pub title: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub fg_secs: f64,
    pub source: String,
}

pub fn upsert_session(conn: &Connection, s: &SessionRow) -> rusqlite::Result<()> {
    let updated = conn.execute(
        "UPDATE sessions SET title=?1, ended_at=?2, fg_secs=?3, source=?4
         WHERE app=?5 AND started_at=?6",
        params![
            s.title,
            s.ended_at,
            s.fg_secs,
            s.source,
            s.app,
            s.started_at
        ],
    )?;
    if updated == 0 {
        conn.execute(
            "INSERT INTO sessions(app, title, started_at, ended_at, fg_secs, source)
             VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                s.app,
                s.title,
                s.started_at,
                s.ended_at,
                s.fg_secs,
                s.source
            ],
        )?;
    }
    Ok(())
}

/// On startup, close sessions left open by a crash using the last checkpoint.
pub fn close_stale_sessions(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE sessions
         SET ended_at = started_at + CAST(fg_secs * 1000.0 AS INTEGER)
         WHERE ended_at IS NULL",
        [],
    )
}

pub fn write_heartbeat(conn: &Connection, ts: i64) -> rusqlite::Result<()> {
    let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let pid = std::process::id() as i64;
    conn.execute(
        "INSERT INTO heartbeat(id, ts, pid, epoch) VALUES(1, ?1, ?2, ?3)
         ON CONFLICT(id) DO UPDATE SET ts=excluded.ts, pid=excluded.pid, epoch=excluded.epoch",
        params![now, pid, ts],
    )?;
    Ok(())
}

pub fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT v FROM settings WHERE k=?1", params![key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings(k, v) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_state(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT v FROM state WHERE k=?1", params![key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
}

pub fn set_state(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO state(k, v) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
        params![key, value],
    )?;
    Ok(())
}

pub fn delete_state(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM state WHERE k=?1", params![key])?;
    Ok(())
}

pub fn validate_limit_app(input: &str) -> Result<String, String> {
    let app = rules::normalize_exe(input);
    if app.is_empty()
        || app == ".exe"
        || app.len() > 120
        || app.contains(['/', '\\', ' ', '\t', '\n'])
    {
        return Err("请输入有效的 exe 名称（例如 chrome.exe）".to_string());
    }
    Ok(app)
}

pub fn validate_limit_minutes(minutes: i64) -> Result<i64, String> {
    if !(1..=1440).contains(&minutes) {
        return Err("每日分钟数需为 1–1440 的整数".to_string());
    }
    Ok(minutes)
}

pub fn save_limit(
    conn: &Connection,
    app: &str,
    daily_minutes: i64,
) -> Result<(String, i64), String> {
    let app = validate_limit_app(app)?;
    let daily_minutes = validate_limit_minutes(daily_minutes)?;
    conn.execute(
        "INSERT INTO app_limits(app, daily_minutes) VALUES(?1,?2)
         ON CONFLICT(app) DO UPDATE SET daily_minutes=excluded.daily_minutes",
        params![app, daily_minutes],
    )
    .map_err(|e| e.to_string())?;
    Ok((app, daily_minutes))
}

pub fn delete_limit(conn: &Connection, app: &str) -> Result<(), String> {
    let app = validate_limit_app(app)?;
    conn.execute("DELETE FROM app_limits WHERE app=?1", params![app])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_limits(conn: &Connection) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT app, daily_minutes FROM app_limits ORDER BY app") {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
            out.extend(rows.flatten());
        }
    }
    out
}

/// Today's foreground seconds aggregated by rule-mapped canonical app.
pub fn today_mapped_fg(
    conn: &Connection,
    rules: &Rules,
    day: &str,
) -> std::collections::HashMap<String, f64> {
    let mut out = std::collections::HashMap::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT app, SUM(fg) FROM usage_minute WHERE day=?1 GROUP BY app")
    {
        if let Ok(rows) = stmt.query_map(params![day], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
        }) {
            for (app, fg) in rows.flatten() {
                if let Some(mapped) = rules.map_app(&app) {
                    *out.entry(mapped).or_insert(0.0) += fg;
                }
            }
        }
    }
    out
}

pub fn history_is_empty(conn: &Connection) -> bool {
    let total: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM usage_minute)
                  + (SELECT COUNT(*) FROM active_minute)
                  + (SELECT COUNT(*) FROM notifications)
                  + (SELECT COUNT(*) FROM sessions)",
            [],
            |r| r.get(0),
        )
        .unwrap_or(1);
    total == 0
}

pub fn table_count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap_or(-1)
}

pub fn exe_of(conn: &Connection, app: &str) -> Option<PathBuf> {
    conn.query_row("SELECT exe FROM app_meta WHERE app=?1", params![app], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .map(PathBuf::from)
}

static NAME_MAP: &[(&str, &str, &str)] = &[
    ("chrome.exe", "Chrome", "浏览器"),
    ("msedge.exe", "Edge", "浏览器"),
    ("firefox.exe", "Firefox", "浏览器"),
    ("brave.exe", "Brave", "浏览器"),
    ("opera.exe", "Opera", "浏览器"),
    ("iexplore.exe", "Internet Explorer", "浏览器"),
    ("winword.exe", "Word", "工作"),
    ("excel.exe", "Excel", "工作"),
    ("powerpnt.exe", "PowerPoint", "工作"),
    ("outlook.exe", "Outlook", "工作"),
    ("onenote.exe", "OneNote", "工作"),
    ("ms-teams.exe", "Teams", "工作"),
    ("teams.exe", "Teams", "工作"),
    ("wemeetapp.exe", "腾讯会议", "工作"),
    ("zoom.exe", "Zoom", "工作"),
    ("notepad.exe", "记事本", "工具"),
    ("notepad++.exe", "Notepad++", "工具"),
    ("code.exe", "VS Code", "工具"),
    ("devenv.exe", "Visual Studio", "工具"),
    ("idea64.exe", "IntelliJ IDEA", "工具"),
    ("pycharm64.exe", "PyCharm", "工具"),
    ("clion64.exe", "CLion", "工具"),
    ("webstorm64.exe", "WebStorm", "工具"),
    ("goland64.exe", "GoLand", "工具"),
    ("rider64.exe", "Rider", "工具"),
    ("androidstudio64.exe", "Android Studio", "工具"),
    ("windowsterminal.exe", "Windows Terminal", "工具"),
    ("wt.exe", "Windows Terminal", "工具"),
    ("cmd.exe", "命令提示符", "工具"),
    ("powershell.exe", "PowerShell", "工具"),
    ("pwsh.exe", "PowerShell", "工具"),
    ("mspaint.exe", "画图", "工具"),
    ("snippingtool.exe", "截图工具", "工具"),
    ("windowscamera.exe", "相机", "工具"),
    ("calculatorapp.exe", "计算器", "工具"),
    ("calculator.exe", "计算器", "工具"),
    ("taskmgr.exe", "任务管理器", "系统"),
    ("systemsettings.exe", "设置", "系统"),
    ("winstore.app.exe", "Microsoft Store", "系统"),
    ("explorer.exe", "文件资源管理器", "系统"),
    ("searchhost.exe", "搜索", "系统"),
    ("startmenuexperiencehost.exe", "开始菜单", "系统"),
    ("shellexperiencehost.exe", "系统界面", "系统"),
    ("textinputhost.exe", "输入法", "系统"),
    ("applicationframehost.exe", "UWP 应用", "系统"),
    ("dwm.exe", "桌面窗口管理", "系统"),
    ("wechat.exe", "微信", "社交"),
    ("weixin.exe", "微信", "社交"),
    ("qq.exe", "QQ", "社交"),
    ("tim.exe", "TIM", "社交"),
    ("dingtalk.exe", "钉钉", "工作"),
    ("feishu.exe", "飞书", "工作"),
    ("lark.exe", "飞书", "工作"),
    ("telegram.exe", "Telegram", "社交"),
    ("discord.exe", "Discord", "社交"),
    ("slack.exe", "Slack", "工作"),
    ("whatsapp.exe", "WhatsApp", "社交"),
    ("wps.exe", "WPS 文字", "工作"),
    ("et.exe", "WPS 表格", "工作"),
    ("wpp.exe", "WPS 演示", "工作"),
    ("acrord32.exe", "Acrobat Reader", "工具"),
    ("foxitreader.exe", "Foxit Reader", "工具"),
    ("sumatrapdf.exe", "SumatraPDF", "工具"),
    ("obs64.exe", "OBS", "工具"),
    ("potoplayer.exe", "PotPlayer", "娱乐"),
    ("vlc.exe", "VLC", "娱乐"),
    ("mpc-hc64.exe", "MPC-HC", "娱乐"),
    ("bilibili.exe", "哔哩哔哩", "娱乐"),
    ("cloudmusic.exe", "网易云音乐", "娱乐"),
    ("qqmusic.exe", "QQ 音乐", "娱乐"),
    ("spotify.exe", "Spotify", "娱乐"),
    ("microsoft.media.player.exe", "媒体播放器", "娱乐"),
    ("steam.exe", "Steam", "游戏"),
    ("steamwebhelper.exe", "Steam", "游戏"),
    ("epicgameslauncher.exe", "Epic Games", "游戏"),
    ("photos.exe", "照片", "工具"),
    ("photoshop.exe", "Photoshop", "工具"),
    ("illustrator.exe", "Illustrator", "工具"),
    ("marvis.exe", "Marvis", "工具"),
    ("marvisagent.exe", "Marvis Agent", "工具"),
    ("marvishost.exe", "Marvis Host", "工具"),
    ("marvismcp.exe", "Marvis MCP", "工具"),
    ("marvissvr.exe", "Marvis 服务", "系统"),
    ("marvisdlSvr.exe", "Marvis 下载", "系统"),
];

pub fn display_name(app: &str) -> String {
    for (key, name, _) in NAME_MAP {
        if key.eq_ignore_ascii_case(app) {
            return name.to_string();
        }
    }
    let stem = app.trim_end_matches(".exe").trim_end_matches(".EXE");
    if stem.is_empty() {
        return app.to_string();
    }
    let mut chars = stem.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => app.to_string(),
    }
}

pub fn category(app: &str) -> &'static str {
    for (key, _, cat) in NAME_MAP {
        if key.eq_ignore_ascii_case(app) {
            return cat;
        }
    }
    "其他"
}

/// Number of days with at least 10 minutes of recorded activity.
pub fn valid_days(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM (SELECT substr(ts,1,10) AS day FROM active_minute GROUP BY substr(ts,1,10) HAVING SUM(seconds) >= 600)",
        [],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
}

pub fn list_rules(conn: &Connection) -> Result<Vec<Rule>, String> {
    let mut stmt = conn
        .prepare("SELECT id, kind, pattern, value FROM app_rules ORDER BY kind, pattern")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Rule {
                id: r.get(0)?,
                kind: r.get(1)?,
                pattern: r.get(2)?,
                value: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

pub fn save_rule(
    conn: &Connection,
    kind: &str,
    pattern: &str,
    value: Option<&str>,
) -> Result<Rule, String> {
    let kind = kind.trim().to_lowercase();
    let pattern = rules::normalize_exe(pattern);
    if pattern.is_empty() || pattern.len() > 120 || pattern.contains(['/', '\\', ' ', '\t', '\n']) {
        return Err("请输入有效的 exe 名称（例如 chrome.exe）".to_string());
    }
    let rules_snapshot = Rules::load(conn);
    let val: Option<String> = match kind.as_str() {
        "ignore" | "allow_bg" => None,
        "rename" => {
            let v = value.unwrap_or("").trim().to_string();
            if v.is_empty() || v.chars().count() > 40 {
                return Err("显示名不能为空，且不超过 40 个字符".to_string());
            }
            Some(v)
        }
        "category" => {
            let v = value.unwrap_or("").trim().to_string();
            if !rules_snapshot.category_exists(&v) {
                return Err("分类不存在".to_string());
            }
            Some(v)
        }
        "merge" => {
            let target = rules::normalize_exe(value.unwrap_or(""));
            if target.is_empty() {
                return Err("请选择要合并到的目标应用".to_string());
            }
            if target == pattern {
                return Err("不能把应用合并到自己".to_string());
            }
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM (SELECT app FROM app_meta WHERE app=?1 UNION SELECT app FROM usage_minute WHERE app=?1)",
                    params![target],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if exists == 0 {
                return Err("合并目标必须是已记录的应用".to_string());
            }
            let target_is_merged: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM app_rules WHERE kind='merge' AND pattern=?1",
                    params![target],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if target_is_merged > 0 {
                return Err("合并目标已被合并到其他应用，不能链式合并".to_string());
            }
            let source_is_target: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM app_rules WHERE kind='merge' AND value=?1 AND pattern<>?1",
                    params![pattern],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if source_is_target > 0 {
                return Err("该应用正被其他应用合并，不能再次合并".to_string());
            }
            let has_ignore: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM app_rules WHERE kind='ignore' AND pattern=?1",
                    params![pattern],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if has_ignore > 0 {
                return Err("请先取消忽略该应用，再进行合并".to_string());
            }
            Some(target)
        }
        _ => return Err("未知的规则类型".to_string()),
    };
    if kind == "ignore" {
        let has_merge: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM app_rules WHERE kind='merge' AND pattern=?1",
                params![pattern],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_merge > 0 {
            return Err("请先取消该应用的合并规则，再进行忽略".to_string());
        }
    }

    conn.execute(
        "INSERT INTO app_rules(kind, pattern, action, value) VALUES(?1,?2,?3,?4)
         ON CONFLICT(kind, pattern) DO UPDATE SET action=excluded.action, value=excluded.value",
        params![kind, pattern, kind, val],
    )
    .map_err(|e| e.to_string())?;

    if kind == "merge" {
        let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
        conn.execute(
            "INSERT INTO app_meta(app, merged_into, first_seen, last_seen) VALUES(?1,?2,?3,?3)
             ON CONFLICT(app) DO UPDATE SET merged_into=excluded.merged_into",
            params![pattern, val, now],
        )
        .map_err(|e| e.to_string())?;
    }

    let id: i64 = conn
        .query_row(
            "SELECT id FROM app_rules WHERE kind=?1 AND pattern=?2",
            params![kind, pattern],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(Rule {
        id,
        kind,
        pattern,
        value: val,
    })
}

pub fn delete_rule(conn: &Connection, id: i64) -> Result<(), String> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT kind, pattern FROM app_rules WHERE id=?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    let Some((kind, pattern)) = row else {
        return Err("规则不存在".to_string());
    };
    conn.execute("DELETE FROM app_rules WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    if kind == "merge" {
        conn.execute(
            "UPDATE app_meta SET merged_into=NULL WHERE app=?1",
            params![pattern],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn valid_hex_color(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

pub fn save_category(
    conn: &Connection,
    id: Option<i64>,
    name: &str,
    color: &str,
) -> Result<i64, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 20 {
        return Err("分类名称不能为空，且不超过 20 个字符".to_string());
    }
    if BUILTIN_CATEGORIES.iter().any(|(n, _)| *n == name) {
        return Err("内置分类不可改名或覆盖".to_string());
    }
    let color = if valid_hex_color(color.trim()) {
        color.trim().to_lowercase()
    } else {
        "#5856d6".to_string()
    };
    let dup: i64 = match id {
        Some(id) => conn
            .query_row(
                "SELECT COUNT(*) FROM categories WHERE name=?1 AND id<>?2",
                params![name, id],
                |r| r.get(0),
            )
            .unwrap_or(0),
        None => conn
            .query_row(
                "SELECT COUNT(*) FROM categories WHERE name=?1",
                params![name],
                |r| r.get(0),
            )
            .unwrap_or(0),
    };
    if dup > 0 {
        return Err("已存在同名分类".to_string());
    }
    match id {
        Some(id) => {
            conn.execute(
                "UPDATE categories SET name=?1, color=?2 WHERE id=?3",
                params![name, color, id],
            )
            .map_err(|e| e.to_string())?;
            Ok(id)
        }
        None => {
            conn.execute(
                "INSERT INTO categories(name, color) VALUES(?1,?2)",
                params![name, color],
            )
            .map_err(|e| e.to_string())?;
            Ok(conn.last_insert_rowid())
        }
    }
}

pub fn delete_category(conn: &Connection, id: i64) -> Result<(), String> {
    let name: String = conn
        .query_row(
            "SELECT name FROM categories WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|_| "分类不存在".to_string())?;
    conn.execute(
        "DELETE FROM app_rules WHERE kind='category' AND value=?1",
        params![name],
    )
    .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM categories WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_known_apps(conn: &Connection) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT app FROM app_meta UNION SELECT DISTINCT app FROM usage_minute ORDER BY app",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for app in rows.flatten() {
                if !app.starts_with("uwp:") {
                    out.push(app);
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct PruneCounts {
    pub usage: usize,
    pub active: usize,
    pub sessions: usize,
    pub notifications: usize,
}

pub fn prune_old(conn: &Connection, retention_days: i64) -> Result<PruneCounts, String> {
    if retention_days <= 0 {
        return Ok(PruneCounts::default());
    }
    let cutoff = Local::now().date_naive() - Duration::days(retention_days);
    let cutoff_day = cutoff.format("%Y-%m-%d").to_string();
    let cutoff_ms = cutoff
        .and_hms_opt(0, 0, 0)
        .and_then(|dt| dt.and_local_timezone(Local).single())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0);
    let usage = conn
        .execute(
            "DELETE FROM usage_minute WHERE day < ?1",
            params![cutoff_day],
        )
        .map_err(|e| e.to_string())?;
    let active = conn
        .execute(
            "DELETE FROM active_minute WHERE substr(ts,1,10) < ?1",
            params![cutoff_day],
        )
        .map_err(|e| e.to_string())?;
    let sessions = conn
        .execute(
            "DELETE FROM sessions WHERE started_at < ?1",
            params![cutoff_ms],
        )
        .map_err(|e| e.to_string())?;
    let notifications = conn
        .execute(
            "DELETE FROM notifications WHERE substr(ts,1,10) < ?1",
            params![cutoff_day],
        )
        .map_err(|e| e.to_string())?;
    Ok(PruneCounts {
        usage,
        active,
        sessions,
        notifications,
    })
}

pub fn backup_to(conn: &Connection, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    conn.execute_batch(&format!("VACUUM INTO '{}'", sql_quote_path(path)))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn validate_backup(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("备份文件不存在".to_string());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("无法打开备份文件：{e}"))?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|e| format!("备份完整性检查失败：{e}"))?;
    if !integrity.eq_ignore_ascii_case("ok") {
        return Err(format!("备份完整性检查未通过：{integrity}"));
    }
    if !has_table(&conn, "usage_minute") || !has_table(&conn, "active_minute") {
        return Err("该文件不是 ScreenTime 数据备份".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_v1(conn: &Connection) {
        conn.execute_batch(
            "CREATE TABLE usage_minute(ts TEXT NOT NULL, day TEXT NOT NULL, app TEXT NOT NULL, fg REAL NOT NULL DEFAULT 0, bg REAL NOT NULL DEFAULT 0, opens INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(ts, app));
             CREATE TABLE active_minute(ts TEXT PRIMARY KEY, seconds REAL NOT NULL DEFAULT 0);
             CREATE TABLE notifications(id TEXT PRIMARY KEY, ts TEXT NOT NULL, aumid TEXT, app TEXT, title TEXT, kind TEXT);
             CREATE TABLE app_meta(app TEXT PRIMARY KEY, display TEXT, exe TEXT, category TEXT, first_seen TEXT, last_seen TEXT);
             CREATE TABLE settings(k TEXT PRIMARY KEY, v TEXT);
             CREATE TABLE state(k TEXT PRIMARY KEY, v TEXT);
             CREATE TABLE heartbeat(id INTEGER PRIMARY KEY CHECK(id=1), ts TEXT, pid INTEGER, epoch INTEGER);
             INSERT INTO usage_minute(ts, day, app, fg, bg, opens) VALUES('2026-12-01 10:00','2026-12-01','chrome.exe',60,0,1);
             INSERT INTO app_meta(app, display) VALUES('chrome.exe','Chrome');",
        )
        .unwrap();
    }

    #[test]
    fn migrates_v1_schema_and_keeps_data() {
        let mut conn = Connection::open_in_memory().unwrap();
        make_v1(&conn);
        assert_eq!(schema_version(&conn), 0);
        migrate_schema(&mut conn).unwrap();
        assert_eq!(schema_version(&conn), SCHEMA_VERSION);
        let total: f64 = conn
            .query_row("SELECT SUM(fg) FROM usage_minute", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 60.0);
        assert!(has_table(&conn, "sessions"));
        assert!(has_table(&conn, "categories"));
        assert!(has_table(&conn, "app_rules"));
        assert!(has_column(&conn, "app_meta", "merged_into"));
    }

    #[test]
    fn fresh_schema_is_v3() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_schema(&mut conn).unwrap();
        assert_eq!(schema_version(&conn), SCHEMA_VERSION);
        assert!(has_table(&conn, "sessions"));
        assert!(has_table(&conn, "app_limits"));
    }

    #[test]
    fn migrates_v2_to_v3_keeps_data_and_is_idempotent() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE usage_minute(ts TEXT NOT NULL, day TEXT NOT NULL, app TEXT NOT NULL, fg REAL NOT NULL DEFAULT 0, bg REAL NOT NULL DEFAULT 0, opens INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(ts, app));
             CREATE TABLE active_minute(ts TEXT PRIMARY KEY, seconds REAL NOT NULL DEFAULT 0);
             CREATE TABLE notifications(id TEXT PRIMARY KEY, ts TEXT NOT NULL, aumid TEXT, app TEXT, title TEXT, kind TEXT);
             CREATE TABLE app_meta(app TEXT PRIMARY KEY, display TEXT, exe TEXT, category TEXT, first_seen TEXT, last_seen TEXT, merged_into TEXT);
             CREATE TABLE settings(k TEXT PRIMARY KEY, v TEXT);
             CREATE TABLE state(k TEXT PRIMARY KEY, v TEXT);
             CREATE TABLE heartbeat(id INTEGER PRIMARY KEY CHECK(id=1), ts TEXT, pid INTEGER, epoch INTEGER);
             CREATE TABLE sessions(id INTEGER PRIMARY KEY, app TEXT NOT NULL, title TEXT, started_at INTEGER NOT NULL, ended_at INTEGER, fg_secs REAL NOT NULL DEFAULT 0, source TEXT NOT NULL DEFAULT 'win');
             CREATE TABLE categories(id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, color TEXT);
             CREATE TABLE app_rules(id INTEGER PRIMARY KEY, kind TEXT NOT NULL, pattern TEXT NOT NULL, action TEXT NOT NULL, value TEXT, UNIQUE(kind, pattern));
             INSERT INTO usage_minute(ts, day, app, fg, bg, opens) VALUES('2026-12-30 09:00','2026-12-30','chrome.exe',120,0,1);
             INSERT INTO settings(k, v) VALUES('theme','dark');
             INSERT INTO app_rules(kind, pattern, action, value) VALUES('ignore','bad.exe','ignore',NULL);
             PRAGMA user_version=2;",
        )
        .unwrap();
        migrate_schema(&mut conn).unwrap();
        assert_eq!(schema_version(&conn), 3);
        assert!(has_table(&conn, "app_limits"));
        let total: f64 = conn
            .query_row("SELECT SUM(fg) FROM usage_minute", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 120.0);
        let rule_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM app_rules", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rule_count, 1);
        // Running migration again is idempotent and keeps data.
        migrate_schema(&mut conn).unwrap();
        assert_eq!(schema_version(&conn), 3);
        let total: f64 = conn
            .query_row("SELECT SUM(fg) FROM usage_minute", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 120.0);
    }

    #[test]
    fn migration_backup_creates_pre_v3_file_and_fails_cleanly() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_schema(&mut conn).unwrap();
        upsert_usage(&conn, "2026-12-30 09:00", "chrome.exe", 5.0, 0.0, 1).unwrap();
        let base =
            std::env::temp_dir().join(format!("screentime_pre_v3_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let path = backup_before_migration_to(&conn, &base, "pre-v3").unwrap();
        assert!(path.exists());
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("pre-v3-") && name.ends_with(".db"));
        let bconn = Connection::open(&path).unwrap();
        let total: f64 = bconn
            .query_row("SELECT SUM(fg) FROM usage_minute", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 5.0);
        drop(bconn);
        // Backup into a file path must fail rather than silently succeeding.
        let blocker = base.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        assert!(backup_before_migration_to(&conn, &blocker, "pre-v3").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn limits_validate_upsert_and_today_mapped_fg_uses_rules() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_schema(&mut conn).unwrap();
        assert_eq!(
            save_limit(&conn, "Chrome", 90).unwrap(),
            ("chrome.exe".to_string(), 90)
        );
        assert_eq!(
            save_limit(&conn, "chrome.exe", 120).unwrap(),
            ("chrome.exe".to_string(), 120)
        );
        assert_eq!(list_limits(&conn), vec![("chrome.exe".to_string(), 120)]);
        assert!(save_limit(&conn, "chrome.exe", 0).is_err());
        assert!(save_limit(&conn, "chrome.exe", 1441).is_err());
        assert!(save_limit(&conn, "   ", 30).is_err());

        upsert_usage(&conn, "2026-12-30 10:00", "a.exe", 40.0, 0.0, 1).unwrap();
        upsert_usage(&conn, "2026-12-30 10:01", "b.exe", 30.0, 0.0, 1).unwrap();
        upsert_usage(&conn, "2026-12-30 10:02", "bad.exe", 50.0, 0.0, 1).unwrap();
        save_rule(&conn, "merge", "a", Some("b")).unwrap();
        save_rule(&conn, "ignore", "bad", None).unwrap();
        let rules = Rules::load(&conn);
        let totals = today_mapped_fg(&conn, &rules, "2026-12-30");
        assert_eq!(totals.get("b.exe").copied().unwrap_or(0.0), 70.0);
        assert!(!totals.contains_key("bad.exe"));
        assert!(!totals.contains_key("a.exe"));

        delete_limit(&conn, "chrome").unwrap();
        assert!(list_limits(&conn).is_empty());
    }

    #[test]
    fn upsert_usage_and_active_accumulate() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_schema(&mut conn).unwrap();
        upsert_usage(&conn, "2026-12-28 10:00", "chrome.exe", 1.5, 0.0, 1).unwrap();
        upsert_usage(&conn, "2026-12-28 10:00", "chrome.exe", 2.5, 1.0, 0).unwrap();
        let (fg, bg, opens): (f64, f64, i64) = conn
            .query_row(
                "SELECT fg, bg, opens FROM usage_minute WHERE ts='2026-12-28 10:00' AND app='chrome.exe'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((fg, bg, opens), (4.0, 1.0, 1));
        upsert_active(&conn, "2026-12-28 10:00", 2.0).unwrap();
        upsert_active(&conn, "2026-12-28 10:00", 3.0).unwrap();
        let secs: f64 = conn
            .query_row("SELECT seconds FROM active_minute", [], |r| r.get(0))
            .unwrap();
        assert_eq!(secs, 5.0);
    }

    #[test]
    fn rule_validation_and_merge_undo() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_schema(&mut conn).unwrap();
        upsert_usage(&conn, "2026-12-28 10:00", "a.exe", 10.0, 0.0, 1).unwrap();
        upsert_usage(&conn, "2026-12-28 10:00", "b.exe", 5.0, 0.0, 1).unwrap();
        let r = save_rule(&conn, "merge", "a", Some("b")).unwrap();
        assert_eq!(r.pattern, "a.exe");
        let merged: Option<String> = conn
            .query_row(
                "SELECT merged_into FROM app_meta WHERE app='a.exe'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(merged.as_deref(), Some("b.exe"));
        assert!(save_rule(&conn, "merge", "b", Some("a")).is_err());
        assert!(save_rule(&conn, "merge", "a", Some("a")).is_err());
        delete_rule(&conn, r.id).unwrap();
        let merged: Option<String> = conn
            .query_row(
                "SELECT merged_into FROM app_meta WHERE app='a.exe'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(merged.is_none());
    }

    #[test]
    fn backup_and_validate_snapshot() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_schema(&mut conn).unwrap();
        upsert_usage(&conn, "2026-12-28 10:00", "chrome.exe", 1.0, 0.0, 1).unwrap();
        let path =
            std::env::temp_dir().join(format!("screentime_backup_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        backup_to(&conn, &path).unwrap();
        validate_backup(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let bad =
            std::env::temp_dir().join(format!("screentime_bad_backup_{}.db", std::process::id()));
        std::fs::write(&bad, b"not a sqlite database").unwrap();
        assert!(validate_backup(&bad).is_err());
        let _ = std::fs::remove_file(&bad);
    }

    #[test]
    fn prune_removes_old_rows() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate_schema(&mut conn).unwrap();
        upsert_usage(&conn, "2020-01-01 10:00", "chrome.exe", 1.0, 0.0, 1).unwrap();
        upsert_usage(&conn, "2026-12-28 10:00", "chrome.exe", 1.0, 0.0, 1).unwrap();
        let counts = prune_old(&conn, 30).unwrap();
        assert_eq!(counts.usage, 1);
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM usage_minute", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 1);
    }
}
