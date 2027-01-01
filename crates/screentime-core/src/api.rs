//! Daemon-side command handlers. Everything that mutates state or runs in the
//! daemon process goes through these functions (shared by IPC and tray).

use crate::state::Shared;
use crate::{db, limits, paths, update};
use chrono::Local;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub fn runtime(shared: &Arc<Shared>) -> Value {
    shared.runtime_json()
}

pub fn system(shared: &Arc<Shared>) -> Value {
    match shared.sys.lock() {
        Ok(s) => s.to_json(),
        Err(_) => json!({ "available": false }),
    }
}

pub fn set_paused(shared: &Arc<Shared>, paused: bool) -> Value {
    shared.paused.store(paused, Ordering::Relaxed);
    if paused {
        shared.sedentary_reset.store(true, Ordering::Relaxed);
    }
    let _ = shared
        .writer
        .set_setting("paused", if paused { "1" } else { "0" });
    shared.refresh_tray();
    json!({ "paused": paused })
}

pub fn set_autostart(shared: &Arc<Shared>, enabled: bool) -> Result<Value, String> {
    if enabled {
        crate::autostart::enable()?;
    } else {
        crate::autostart::disable();
    }
    let _ = shared
        .writer
        .set_setting("autostart", if enabled { "1" } else { "0" });
    shared.refresh_tray();
    Ok(json!({ "autostart": enabled }))
}

pub fn set_theme(shared: &Arc<Shared>, mode: String) -> Result<Value, String> {
    let mode = match mode.as_str() {
        "light" | "dark" | "system" => mode,
        _ => return Err("无效的主题模式".to_string()),
    };
    shared.writer.set_setting("theme", &mode)?;
    Ok(json!({ "theme": mode }))
}

pub fn set_title_capture(shared: &Arc<Shared>, enabled: bool) -> Result<Value, String> {
    shared.title_capture.store(enabled, Ordering::Relaxed);
    shared
        .writer
        .set_setting("title_capture", if enabled { "1" } else { "0" })?;
    Ok(json!({ "title_capture": enabled }))
}

pub fn set_notif_paused(shared: &Arc<Shared>, paused: bool) -> Result<Value, String> {
    shared.notif_paused.store(paused, Ordering::Relaxed);
    shared
        .writer
        .set_setting("notif_paused", if paused { "1" } else { "0" })?;
    Ok(json!({ "notif_paused": paused }))
}

pub fn set_retention(shared: &Arc<Shared>, days: i64) -> Result<Value, String> {
    let counts = shared.writer.set_retention(days)?;
    Ok(json!({
        "retention_days": days,
        "pruned": counts,
    }))
}

pub fn prune_now(shared: &Arc<Shared>) -> Result<Value, String> {
    let counts = shared.writer.prune_now()?;
    Ok(json!({ "pruned": counts }))
}

pub fn save_rule(
    shared: &Arc<Shared>,
    kind: String,
    pattern: String,
    value: Option<String>,
) -> Result<Value, String> {
    let rule = shared.writer.save_rule(&kind, &pattern, value.as_deref())?;
    shared.reload_rules();
    shared.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({
        "id": rule.id,
        "kind": rule.kind,
        "pattern": rule.pattern,
        "value": rule.value,
    }))
}

pub fn delete_rule(shared: &Arc<Shared>, id: i64) -> Result<Value, String> {
    shared.writer.delete_rule(id)?;
    shared.reload_rules();
    shared.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "ok": true }))
}

pub fn save_category(
    shared: &Arc<Shared>,
    id: Option<i64>,
    name: String,
    color: String,
) -> Result<Value, String> {
    let id = shared.writer.save_category(id, &name, &color)?;
    shared.reload_rules();
    Ok(json!({ "id": id }))
}

pub fn delete_category(shared: &Arc<Shared>, id: i64) -> Result<Value, String> {
    shared.writer.delete_category(id)?;
    shared.reload_rules();
    Ok(json!({ "ok": true }))
}

pub fn set_limits_enabled(shared: &Arc<Shared>, enabled: bool) -> Result<Value, String> {
    shared
        .writer
        .set_setting("limits_enabled", if enabled { "1" } else { "0" })?;
    shared.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "limits_enabled": enabled }))
}

pub fn save_app_limit(
    shared: &Arc<Shared>,
    app: String,
    daily_minutes: i64,
) -> Result<Value, String> {
    let (app, daily_minutes) = shared.writer.save_limit(&app, daily_minutes)?;
    shared.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "app": app, "daily_minutes": daily_minutes }))
}

pub fn delete_app_limit(shared: &Arc<Shared>, app: String) -> Result<Value, String> {
    shared.writer.delete_limit(&app)?;
    shared.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "app": app }))
}

pub fn set_sedentary(shared: &Arc<Shared>, enabled: bool, minutes: i64) -> Result<Value, String> {
    let minutes = limits::validate_sedentary_minutes(minutes)?;
    shared
        .writer
        .set_setting("sedentary_enabled", if enabled { "1" } else { "0" })?;
    shared
        .writer
        .set_setting("sedentary_minutes", &minutes.to_string())?;
    shared.sedentary_enabled.store(enabled, Ordering::Relaxed);
    shared.sedentary_minutes.store(minutes, Ordering::Relaxed);
    shared.sedentary_reset.store(true, Ordering::Relaxed);
    Ok(json!({ "sedentary_enabled": enabled, "sedentary_minutes": minutes }))
}

pub fn migrate_data_dir(shared: &Arc<Shared>, target: &Path) -> Value {
    let result = shared.writer.migrate_data_dir(target);
    match result {
        Ok(new_root) => json!({
            "ok": true,
            "data_dir": new_root.to_string_lossy(),
            "data_dir_is_default": paths::is_default_data_dir(),
        }),
        Err(e) => json!({
            "ok": false,
            "error": e,
            "data_dir": paths::data_dir().to_string_lossy(),
        }),
    }
}

pub fn set_update_check(shared: &Arc<Shared>, enabled: bool) -> Result<Value, String> {
    update::set_enabled(shared, enabled)?;
    Ok(json!({ "update_check": enabled }))
}

pub fn check_update(shared: &Arc<Shared>) -> Result<Value, String> {
    let out = update::check_now(shared, true);
    let update_json = serde_json::to_value(&out).unwrap_or(Value::Null);
    if let Some(err) = &out.last_error {
        Ok(json!({ "ok": false, "update": update_json, "error": err }))
    } else {
        Ok(json!({ "ok": true, "update": update_json }))
    }
}

pub fn flush(shared: &Arc<Shared>) -> Result<(), String> {
    shared.writer.flush()
}

pub fn backup_data(shared: &Arc<Shared>, path: &Path) -> Result<Value, String> {
    shared.writer.flush()?;
    let conn = db::open_existing().map_err(|e| e.to_string())?;
    db::backup_to(&conn, path)?;
    Ok(json!({ "cancelled": false, "path": path.to_string_lossy() }))
}

/// Performs the destructive part of restore. The daemon restarts itself right
/// after this returns Ok (the writer has been shut down).
pub fn restore_data(shared: &Arc<Shared>, path: &Path) -> Result<Value, String> {
    shared.writer.flush()?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let auto = paths::backups_dir().join(format!("pre-restore-{stamp}.db"));
    {
        let conn = db::open_existing().map_err(|e| e.to_string())?;
        db::backup_to(&conn, &auto)?;
    }
    shared.writer.shutdown()?;
    let dbp = paths::db_path();
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{}", dbp.display(), suffix));
    }
    std::fs::copy(path, &dbp).map_err(|e| format!("恢复失败，当前数据库未被修改：{e}"))?;
    paths::log(&format!(
        "restore backup from {} (auto backup {})",
        path.display(),
        auto.display()
    ));
    Ok(json!({
        "cancelled": false,
        "auto_backup": auto.to_string_lossy(),
    }))
}

pub fn open_data_dir() -> Result<(), String> {
    std::process::Command::new("explorer")
        .arg(paths::data_dir())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn open_release_page(shared: &Arc<Shared>) {
    update::open_release(shared, None);
}

pub fn open_project_page() {
    crate::notify::open_url(update::PROJECT_URL);
}
