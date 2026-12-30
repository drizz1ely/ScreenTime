use crate::datadir;
use crate::db::{self, PruneCounts, SessionRow};
use crate::paths;
use crate::rules::Rule;
use chrono::Local;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct NotificationRow {
    pub id: String,
    pub ts: String,
    pub aumid: String,
    pub app: String,
    pub title: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default)]
pub struct Batch {
    pub usage: Vec<(String, String, f64, f64, i64)>,
    pub active: Vec<(String, f64)>,
    pub paths: Vec<(String, String)>,
    pub sessions: Vec<SessionRow>,
    pub heartbeat: Option<i64>,
}

enum WriteCmd {
    Batch(Batch),
    Notifications(Vec<NotificationRow>),
    SetSetting {
        key: String,
        value: String,
        reply: Sender<Result<(), String>>,
    },
    SetRetention {
        days: i64,
        reply: Sender<Result<PruneCounts, String>>,
    },
    PruneNow {
        reply: Sender<Result<PruneCounts, String>>,
    },
    RuleSave {
        kind: String,
        pattern: String,
        value: Option<String>,
        reply: Sender<Result<Rule, String>>,
    },
    RuleDelete {
        id: i64,
        reply: Sender<Result<(), String>>,
    },
    CategorySave {
        id: Option<i64>,
        name: String,
        color: String,
        reply: Sender<Result<i64, String>>,
    },
    CategoryDelete {
        id: i64,
        reply: Sender<Result<(), String>>,
    },
    SaveLimit {
        app: String,
        daily_minutes: i64,
        reply: Sender<Result<(String, i64), String>>,
    },
    DeleteLimit {
        app: String,
        reply: Sender<Result<(), String>>,
    },
    MigrateDataDir {
        target: PathBuf,
        reply: Sender<Result<PathBuf, String>>,
    },
    Flush(Sender<()>),
    Shutdown(Sender<()>),
}

#[derive(Clone)]
pub struct Writer {
    tx: Sender<WriteCmd>,
}

fn apply_batch(conn: &mut Connection, batch: &Batch) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for (ts, app, fg, bg, opens) in &batch.usage {
        db::upsert_usage(&tx, ts, app, *fg, *bg, *opens).map_err(|e| e.to_string())?;
    }
    for (ts, secs) in &batch.active {
        db::upsert_active(&tx, ts, *secs).map_err(|e| e.to_string())?;
    }
    let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
    for (app, path) in &batch.paths {
        db::remember_app(&tx, app, path, &now).map_err(|e| e.to_string())?;
    }
    for s in &batch.sessions {
        db::upsert_session(&tx, s).map_err(|e| e.to_string())?;
    }
    if let Some(ts) = batch.heartbeat {
        db::write_heartbeat(&tx, ts).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

fn prune_for_retention(conn: &Connection, days: i64) -> Result<PruneCounts, String> {
    let counts = db::prune_old(conn, days)?;
    if counts.usage + counts.active + counts.sessions + counts.notifications > 0 {
        paths::log(&format!(
            "retention prune ({days}d): usage={} active={} sessions={} notifications={}",
            counts.usage, counts.active, counts.sessions, counts.notifications
        ));
    }
    Ok(counts)
}

pub fn spawn(mut conn: Connection) -> Writer {
    let (tx, rx) = mpsc::channel::<WriteCmd>();
    std::thread::spawn(move || {
        let mut retention: i64 = db::get_setting(&conn, "retention_days")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let mut last_prune_day = Local::now().format("%Y-%m-%d").to_string();
        let _ = db::write_heartbeat(&conn, Local::now().timestamp());
        if retention > 0 {
            let _ = prune_for_retention(&conn, retention);
        }
        loop {
            let cmd = match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(c) => c,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let today = Local::now().format("%Y-%m-%d").to_string();
                    if today != last_prune_day {
                        last_prune_day = today;
                        if retention > 0 {
                            let _ = prune_for_retention(&conn, retention);
                        }
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            match cmd {
                WriteCmd::Batch(batch) => {
                    if let Err(e) = apply_batch(&mut conn, &batch) {
                        paths::log(&format!("writer batch error: {e}"));
                    }
                    let today = Local::now().format("%Y-%m-%d").to_string();
                    if today != last_prune_day {
                        last_prune_day = today;
                        if retention > 0 {
                            let _ = prune_for_retention(&conn, retention);
                        }
                    }
                }
                WriteCmd::Notifications(rows) => {
                    let res = (|| -> Result<(), String> {
                        let tx = conn.transaction().map_err(|e| e.to_string())?;
                        for r in &rows {
                            tx.execute(
                                "INSERT OR IGNORE INTO notifications(id, ts, aumid, app, title, kind) VALUES(?1,?2,?3,?4,?5,?6)",
                                rusqlite::params![r.id, r.ts, r.aumid, r.app, r.title, r.kind],
                            )
                            .map_err(|e| e.to_string())?;
                        }
                        tx.commit().map_err(|e| e.to_string())
                    })();
                    if let Err(e) = res {
                        paths::log(&format!("writer notifications error: {e}"));
                    }
                }
                WriteCmd::SetSetting { key, value, reply } => {
                    if key == "retention_days" {
                        retention = value.parse().unwrap_or(0);
                    }
                    let res = db::set_setting(&conn, &key, &value).map_err(|e| e.to_string());
                    let _ = reply.send(res);
                }
                WriteCmd::SetRetention { days, reply } => {
                    let res = (|| -> Result<PruneCounts, String> {
                        if days != 0 && days < 30 {
                            return Err("保留天数需为 0（永久）或至少 30 天".to_string());
                        }
                        db::set_setting(&conn, "retention_days", &days.to_string())
                            .map_err(|e| e.to_string())?;
                        retention = days;
                        prune_for_retention(&conn, days)
                    })();
                    let _ = reply.send(res);
                }
                WriteCmd::PruneNow { reply } => {
                    let res = prune_for_retention(&conn, retention);
                    let _ = reply.send(res);
                }
                WriteCmd::RuleSave {
                    kind,
                    pattern,
                    value,
                    reply,
                } => {
                    let res = db::save_rule(&conn, &kind, &pattern, value.as_deref());
                    let _ = reply.send(res);
                }
                WriteCmd::RuleDelete { id, reply } => {
                    let res = db::delete_rule(&conn, id);
                    let _ = reply.send(res);
                }
                WriteCmd::CategorySave {
                    id,
                    name,
                    color,
                    reply,
                } => {
                    let res = db::save_category(&conn, id, &name, &color);
                    let _ = reply.send(res);
                }
                WriteCmd::CategoryDelete { id, reply } => {
                    let res = db::delete_category(&conn, id);
                    let _ = reply.send(res);
                }
                WriteCmd::SaveLimit {
                    app,
                    daily_minutes,
                    reply,
                } => {
                    let res = db::save_limit(&conn, &app, daily_minutes);
                    let _ = reply.send(res);
                }
                WriteCmd::DeleteLimit { app, reply } => {
                    let res = db::delete_limit(&conn, &app);
                    let _ = reply.send(res);
                }
                WriteCmd::MigrateDataDir { target, reply } => {
                    let res = datadir::migrate(&mut conn, &target);
                    let _ = reply.send(res);
                }
                WriteCmd::Flush(reply) => {
                    let _ = reply.send(());
                }
                WriteCmd::Shutdown(reply) => {
                    let _ = reply.send(());
                    break;
                }
            }
        }
    });
    Writer { tx }
}

impl Writer {
    fn wait<T>(rx: mpsc::Receiver<T>) -> Result<T, String> {
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "数据库写入超时".to_string())
    }

    pub fn send_batch(&self, batch: Batch) {
        if self.tx.send(WriteCmd::Batch(batch)).is_err() {
            paths::log("writer channel closed (batch dropped)");
        }
    }

    pub fn send_notifications(&self, rows: Vec<NotificationRow>) {
        if !rows.is_empty() {
            let _ = self.tx.send(WriteCmd::Notifications(rows));
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::SetSetting {
                key: key.to_string(),
                value: value.to_string(),
                reply: rtx,
            })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn set_retention(&self, days: i64) -> Result<PruneCounts, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::SetRetention {
                days,
                reply: rtx,
            })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn prune_now(&self) -> Result<PruneCounts, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::PruneNow { reply: rtx })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn save_rule(
        &self,
        kind: &str,
        pattern: &str,
        value: Option<&str>,
    ) -> Result<Rule, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::RuleSave {
                kind: kind.to_string(),
                pattern: pattern.to_string(),
                value: value.map(|s| s.to_string()),
                reply: rtx,
            })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn delete_rule(&self, id: i64) -> Result<(), String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::RuleDelete { id, reply: rtx })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn save_category(
        &self,
        id: Option<i64>,
        name: &str,
        color: &str,
    ) -> Result<i64, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::CategorySave {
                id,
                name: name.to_string(),
                color: color.to_string(),
                reply: rtx,
            })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn delete_category(&self, id: i64) -> Result<(), String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::CategoryDelete { id, reply: rtx })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn save_limit(&self, app: &str, daily_minutes: i64) -> Result<(String, i64), String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::SaveLimit {
                app: app.to_string(),
                daily_minutes,
                reply: rtx,
            })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn delete_limit(&self, app: &str) -> Result<(), String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::DeleteLimit {
                app: app.to_string(),
                reply: rtx,
            })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)?
    }

    pub fn migrate_data_dir(&self, target: &Path) -> Result<PathBuf, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::MigrateDataDir {
                target: target.to_path_buf(),
                reply: rtx,
            })
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        rrx.recv_timeout(Duration::from_secs(180))
            .map_err(|_| "数据目录迁移超时".to_string())?
    }

    pub fn flush(&self) -> Result<(), String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::Flush(rtx))
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)
    }

    pub fn shutdown(&self) -> Result<(), String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(WriteCmd::Shutdown(rtx))
            .map_err(|_| "数据库写入通道已关闭".to_string())?;
        Self::wait(rrx)
    }
}
