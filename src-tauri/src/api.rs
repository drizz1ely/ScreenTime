use crate::rules::Rules;
use crate::{dash, db, export, limits, paths, update, Shared};
use chrono::Local;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{Manager, State, Theme};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub struct SysSnapshot {
    cpu: f32,
    mem_percent: f32,
    mem_used: u64,
    mem_total: u64,
    self_cpu: f32,
    self_mem: u64,
    samples: Vec<(f32, f32)>,
    updated: i64,
}

impl SysSnapshot {
    pub fn new() -> Self {
        SysSnapshot {
            cpu: 0.0,
            mem_percent: 0.0,
            mem_used: 0,
            mem_total: 0,
            self_cpu: 0.0,
            self_mem: 0,
            samples: Vec::new(),
            updated: 0,
        }
    }

    pub fn push(&mut self, cpu: f32, used: u64, total: u64, self_cpu: f32, self_mem: u64) {
        let mem_percent = if total > 0 {
            (used as f64 / total as f64 * 100.0) as f32
        } else {
            0.0
        };
        self.cpu = cpu;
        self.mem_percent = mem_percent;
        self.mem_used = used;
        self.mem_total = total;
        self.self_cpu = self_cpu;
        self.self_mem = self_mem;
        self.samples.push((cpu, mem_percent));
        if self.samples.len() > 60 {
            self.samples.remove(0);
        }
        self.updated = Local::now().timestamp();
    }

    pub fn cpu_value(&self) -> f32 {
        let n = self.samples.len().min(5);
        if n == 0 {
            0.0
        } else {
            self.samples[self.samples.len() - n..]
                .iter()
                .map(|s| s.0)
                .sum::<f32>()
                / n as f32
        }
    }

    pub fn mem_value(&self) -> f32 {
        let n = self.samples.len().min(5);
        if n == 0 {
            0.0
        } else {
            self.samples[self.samples.len() - n..]
                .iter()
                .map(|s| s.1)
                .sum::<f32>()
                / n as f32
        }
    }

    pub fn is_fresh(&self) -> bool {
        self.updated > 0 && Local::now().timestamp() - self.updated < 6
    }

    pub fn to_json(&self) -> Value {
        let n = self.samples.len();
        let take = n.min(5);
        let cpu5 = if take > 0 {
            self.samples[n - take..].iter().map(|s| s.0).sum::<f32>() / take as f32
        } else {
            0.0
        };
        let mem5 = if take > 0 {
            self.samples[n - take..].iter().map(|s| s.1).sum::<f32>() / take as f32
        } else {
            0.0
        };
        let fresh = self.updated > 0 && Local::now().timestamp() - self.updated < 6;
        json!({
            "available": fresh,
            "cpu": self.cpu,
            "cpu5": cpu5,
            "mem": self.mem_percent,
            "mem5": mem5,
            "mem_used": self.mem_used,
            "mem_total": self.mem_total,
            "cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
            "self_cpu": self.self_cpu,
            "self_mem": self.self_mem,
            "cpu_series": self.samples.iter().map(|s| s.0).collect::<Vec<f32>>(),
            "mem_series": self.samples.iter().map(|s| s.1).collect::<Vec<f32>>(),
            "updated_at": self.updated,
        })
    }
}

fn reload_rules(shared: &Arc<Shared>) {
    if let Ok(conn) = db::open_readonly() {
        let rules = Rules::load(&conn);
        if let Ok(mut guard) = shared.rules.write() {
            *guard = rules;
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn dashboard(
    state: State<'_, Arc<Shared>>,
    range: String,
    sel: Option<String>,
    anchor: Option<String>,
    tz_offset: Option<i32>,
) -> Result<Value, String> {
    let conn = db::open_readonly().map_err(|e| format!("db busy: {e}"))?;
    let mut value = dash::build(&conn, &range, sel.as_deref(), anchor.as_deref())?;
    let _ = tz_offset;
    if let Some(obj) = value.as_object_mut() {
        obj.insert(
            "paused".to_string(),
            json!(state.paused.load(Ordering::Relaxed)),
        );
        obj.insert(
            "today_secs".to_string(),
            json!(state.today_secs.load(Ordering::Relaxed)),
        );
    }
    Ok(value)
}

#[tauri::command]
pub fn system(state: State<'_, Arc<Shared>>) -> Value {
    match state.sys.lock() {
        Ok(s) => s.to_json(),
        Err(_) => json!({"available": false}),
    }
}

#[tauri::command]
pub async fn icon(state: State<'_, Arc<Shared>>, app: String) -> Result<String, String> {
    let exe: Option<PathBuf> = db::open_readonly()
        .ok()
        .and_then(|c| db::exe_of(&c, &app));
    let icons = state.icons.clone();
    tauri::async_runtime::spawn_blocking(move || icons.get_or_load(&app, exe.as_ref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_settings(state: State<'_, Arc<Shared>>) -> Value {
    let autostart = crate::autostart::is_enabled();
    let days = db::open_readonly()
        .map(|c| db::valid_days(&c))
        .unwrap_or(0);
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
    let update_enabled = state
        .update
        .lock()
        .map(|u| u.enabled)
        .unwrap_or(false);
    let update_json = update::current_json(state.inner());
    json!({
        "version": state.version,
        "paused": state.paused.load(Ordering::Relaxed),
        "theme": theme,
        "title_capture": state.title_capture.load(Ordering::Relaxed),
        "notif_paused": state.notif_paused.load(Ordering::Relaxed),
        "retention_days": retention,
        "autostart": autostart,
        "days": days,
        "limits_enabled": limits_enabled,
        "sedentary_enabled": state.sedentary_enabled.load(Ordering::Relaxed),
        "sedentary_minutes": state.sedentary_minutes.load(Ordering::Relaxed),
        "update_check": update_enabled,
        "update": update_json,
        "data_dir": paths::data_dir().to_string_lossy().to_string(),
        "data_dir_is_default": paths::is_default_data_dir(),
        "started_at": state.started_at,
        "collector_alive": Local::now().timestamp()
            - state.collector_beat.load(Ordering::Relaxed)
            < 15,
    })
}

#[tauri::command]
pub fn set_paused(state: State<'_, Arc<Shared>>, paused: bool) -> Value {
    state.paused.store(paused, Ordering::Relaxed);
    if paused {
        state.sedentary_reset.store(true, Ordering::Relaxed);
    }
    let _ = state
        .writer
        .set_setting("paused", if paused { "1" } else { "0" });
    json!({ "paused": paused })
}

#[tauri::command]
pub fn set_autostart(state: State<'_, Arc<Shared>>, enabled: bool) -> Result<Value, String> {
    if enabled {
        crate::autostart::enable()?;
    } else {
        crate::autostart::disable();
    }
    let _ = state
        .writer
        .set_setting("autostart", if enabled { "1" } else { "0" });
    Ok(json!({ "autostart": enabled }))
}

#[tauri::command]
pub fn set_theme(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
    mode: String,
) -> Result<Value, String> {
    let mode = match mode.as_str() {
        "light" | "dark" | "system" => mode,
        _ => return Err("无效的主题模式".to_string()),
    };
    state.writer.set_setting("theme", &mode)?;
    if let Some(w) = app.get_webview_window("main") {
        let t = match mode.as_str() {
            "light" => Some(Theme::Light),
            "dark" => Some(Theme::Dark),
            _ => None,
        };
        w.set_theme(t).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "theme": mode }))
}

#[tauri::command]
pub fn set_title_capture(
    state: State<'_, Arc<Shared>>,
    enabled: bool,
) -> Result<Value, String> {
    state.title_capture.store(enabled, Ordering::Relaxed);
    state
        .writer
        .set_setting("title_capture", if enabled { "1" } else { "0" })?;
    Ok(json!({ "title_capture": enabled }))
}

#[tauri::command]
pub fn set_notif_paused(state: State<'_, Arc<Shared>>, paused: bool) -> Result<Value, String> {
    state.notif_paused.store(paused, Ordering::Relaxed);
    state
        .writer
        .set_setting("notif_paused", if paused { "1" } else { "0" })?;
    Ok(json!({ "notif_paused": paused }))
}

#[tauri::command]
pub fn set_retention(state: State<'_, Arc<Shared>>, days: i64) -> Result<Value, String> {
    let counts = state.writer.set_retention(days)?;
    Ok(json!({
        "retention_days": days,
        "pruned": counts,
    }))
}

#[tauri::command]
pub fn prune_now(state: State<'_, Arc<Shared>>) -> Result<Value, String> {
    let counts = state.writer.prune_now()?;
    Ok(json!({ "pruned": counts }))
}

#[tauri::command]
pub fn open_data_dir() -> Result<(), String> {
    std::process::Command::new("explorer")
        .arg(paths::data_dir())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn quit_app(app: tauri::AppHandle, state: State<'_, Arc<Shared>>) {
    let _ = state.writer.flush();
    app.exit(0);
}

#[tauri::command]
pub fn app_detail(
    _state: State<'_, Arc<Shared>>,
    app: String,
    range: String,
    anchor: Option<String>,
) -> Result<Value, String> {
    let conn = db::open_readonly().map_err(|e| format!("db busy: {e}"))?;
    dash::app_detail(&conn, &app, &range, anchor.as_deref())
}

#[tauri::command]
pub fn manage_data(_state: State<'_, Arc<Shared>>) -> Result<Value, String> {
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

#[tauri::command]
pub fn save_rule(
    state: State<'_, Arc<Shared>>,
    kind: String,
    pattern: String,
    value: Option<String>,
) -> Result<Value, String> {
    let rule = state.writer.save_rule(&kind, &pattern, value.as_deref())?;
    reload_rules(state.inner());
    state.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({
        "id": rule.id,
        "kind": rule.kind,
        "pattern": rule.pattern,
        "value": rule.value,
    }))
}

#[tauri::command]
pub fn delete_rule(state: State<'_, Arc<Shared>>, id: i64) -> Result<Value, String> {
    state.writer.delete_rule(id)?;
    reload_rules(state.inner());
    state.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub fn save_category(
    state: State<'_, Arc<Shared>>,
    id: Option<i64>,
    name: String,
    color: String,
) -> Result<Value, String> {
    let id = state.writer.save_category(id, &name, &color)?;
    reload_rules(state.inner());
    Ok(json!({ "id": id }))
}

#[tauri::command]
pub fn delete_category(state: State<'_, Arc<Shared>>, id: i64) -> Result<Value, String> {
    state.writer.delete_category(id)?;
    reload_rules(state.inner());
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub fn get_limits(state: State<'_, Arc<Shared>>) -> Result<Value, String> {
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
    let _ = state;
    Ok(json!({ "enabled": enabled, "limits": limits, "apps": apps }))
}

#[tauri::command]
pub fn set_limits_enabled(state: State<'_, Arc<Shared>>, enabled: bool) -> Result<Value, String> {
    state
        .writer
        .set_setting("limits_enabled", if enabled { "1" } else { "0" })?;
    state.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "limits_enabled": enabled }))
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_app_limit(
    state: State<'_, Arc<Shared>>,
    app: String,
    daily_minutes: i64,
) -> Result<Value, String> {
    let (app, daily_minutes) = state.writer.save_limit(&app, daily_minutes)?;
    state.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "app": app, "daily_minutes": daily_minutes }))
}

#[tauri::command]
pub fn delete_app_limit(state: State<'_, Arc<Shared>>, app: String) -> Result<Value, String> {
    state.writer.delete_limit(&app)?;
    state.limits_dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "app": app }))
}

#[tauri::command]
pub fn set_sedentary(
    state: State<'_, Arc<Shared>>,
    enabled: bool,
    minutes: i64,
) -> Result<Value, String> {
    let minutes = limits::validate_sedentary_minutes(minutes)?;
    state
        .writer
        .set_setting("sedentary_enabled", if enabled { "1" } else { "0" })?;
    state
        .writer
        .set_setting("sedentary_minutes", &minutes.to_string())?;
    state.sedentary_enabled.store(enabled, Ordering::Relaxed);
    state.sedentary_minutes.store(minutes, Ordering::Relaxed);
    state.sedentary_reset.store(true, Ordering::Relaxed);
    Ok(json!({ "sedentary_enabled": enabled, "sedentary_minutes": minutes }))
}

#[tauri::command]
pub async fn choose_data_dir(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
) -> Result<Value, String> {
    let handle = app.clone();
    let dir = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .set_title("选择新的数据目录")
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(dir) = dir else {
        return Ok(json!({ "canceled": true }));
    };
    let h2 = app.clone();
    let target_display = dir.to_string_lossy().to_string();
    let confirmed = tauri::async_runtime::spawn_blocking(move || {
        h2.dialog()
            .message(format!(
                "确定将数据目录迁移到：\n{target_display}\n\n迁移期间将暂停写入，无需重启应用。是否继续？"
            ))
            .title("更改数据目录")
            .kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "开始迁移".to_string(),
                "取消".to_string(),
            ))
            .blocking_show()
    })
    .await
    .map_err(|e| e.to_string())?;
    if !confirmed {
        return Ok(json!({ "canceled": true }));
    }
    let shared = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        shared.writer.migrate_data_dir(&dir)
    })
    .await
    .map_err(|e| e.to_string())?;
    match result {
        Ok(new_root) => Ok(json!({
            "ok": true,
            "data_dir": new_root.to_string_lossy(),
            "data_dir_is_default": paths::is_default_data_dir(),
        })),
        Err(e) => Ok(json!({
            "ok": false,
            "error": e,
            "data_dir": paths::data_dir().to_string_lossy(),
        })),
    }
}

#[tauri::command]
pub async fn restore_default_data_dir(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
) -> Result<Value, String> {
    let target = paths::default_data_dir();
    let h2 = app.clone();
    let target_display = target.to_string_lossy().to_string();
    let confirmed = tauri::async_runtime::spawn_blocking(move || {
        h2.dialog()
            .message(format!(
                "确定将数据目录恢复为默认目录：\n{target_display}\n\n迁移期间将暂停写入，无需重启应用。是否继续？"
            ))
            .title("恢复默认目录")
            .kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "开始迁移".to_string(),
                "取消".to_string(),
            ))
            .blocking_show()
    })
    .await
    .map_err(|e| e.to_string())?;
    if !confirmed {
        return Ok(json!({ "canceled": true }));
    }
    let shared = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        shared.writer.migrate_data_dir(&target)
    })
    .await
    .map_err(|e| e.to_string())?;
    match result {
        Ok(new_root) => Ok(json!({
            "ok": true,
            "data_dir": new_root.to_string_lossy(),
            "data_dir_is_default": paths::is_default_data_dir(),
        })),
        Err(e) => Ok(json!({
            "ok": false,
            "error": e,
            "data_dir": paths::data_dir().to_string_lossy(),
        })),
    }
}

#[tauri::command]
pub fn set_update_check(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
    enabled: bool,
) -> Result<Value, String> {
    update::set_enabled(state.inner(), &app, enabled)?;
    Ok(json!({ "update_check": enabled }))
}

#[tauri::command]
pub async fn check_update(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
) -> Result<Value, String> {
    let shared = state.inner().clone();
    let out = tauri::async_runtime::spawn_blocking(move || {
        update::check_now(&shared, &app, true)
    })
    .await
    .map_err(|e| e.to_string())?;
    let update_json = serde_json::to_value(&out).unwrap_or(Value::Null);
    if let Some(err) = &out.last_error {
        Ok(json!({ "ok": false, "update": update_json, "error": err }))
    } else {
        Ok(json!({ "ok": true, "update": update_json }))
    }
}

#[tauri::command]
pub fn ui_ready(app: tauri::AppHandle, state: State<'_, Arc<Shared>>) -> Value {
    crate::mark_ui_ready(state.inner(), &app);
    json!({ "ok": true })
}

#[tauri::command]
pub fn open_release_page(state: State<'_, Arc<Shared>>) -> Value {
    update::open_release(state.inner(), None);
    json!({ "ok": true })
}

#[tauri::command]
pub fn open_project_page() -> Value {
    crate::notify::open_url(update::PROJECT_URL);
    json!({ "ok": true })
}

#[tauri::command]
pub async fn confirm_action(
    app: tauri::AppHandle,
    title: String,
    message: String,
) -> Result<bool, String> {
    let handle = app.clone();
    let ok = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .message(message)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "确定".to_string(),
                "取消".to_string(),
            ))
            .blocking_show()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(ok)
}

#[tauri::command]
pub async fn export_data(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
) -> Result<Value, String> {
    let shared = state.inner().clone();
    let handle = app.clone();
    let dir = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .set_title("选择导出目录")
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(dir) = dir else {
        return Ok(json!({ "cancelled": true }));
    };
    shared.writer.flush()?;
    let conn = db::open_readonly().map_err(|e| e.to_string())?;
    let res = export::export_to_dir(&conn, &dir)?;
    Ok(json!({
        "cancelled": false,
        "dir": res.dir.to_string_lossy(),
        "summary_rows": res.summary_rows,
        "session_rows": res.session_rows,
    }))
}

#[tauri::command]
pub async fn backup_data(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
) -> Result<Value, String> {
    let shared = state.inner().clone();
    let handle = app.clone();
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let path = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .add_filter("ScreenTime 备份", &["db"])
            .set_title("备份数据")
            .set_file_name(format!("screentime-backup-{stamp}.db"))
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = path else {
        return Ok(json!({ "cancelled": true }));
    };
    shared.writer.flush()?;
    let conn = db::open_existing().map_err(|e| e.to_string())?;
    db::backup_to(&conn, &path)?;
    Ok(json!({ "cancelled": false, "path": path.to_string_lossy() }))
}

#[tauri::command]
pub async fn restore_data(
    app: tauri::AppHandle,
    state: State<'_, Arc<Shared>>,
) -> Result<Value, String> {
    let shared = state.inner().clone();
    let handle = app.clone();
    let path = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .add_filter("ScreenTime 备份", &["db"])
            .set_title("选择要恢复的备份文件")
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok())
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = path else {
        return Ok(json!({ "cancelled": true }));
    };
    db::validate_backup(&path)?;
    let h2 = app.clone();
    let ok = tauri::async_runtime::spawn_blocking(move || {
        h2.dialog()
            .message("恢复备份会覆盖当前全部数据（将先自动备份当前数据），并重启应用。是否继续？")
            .title("恢复备份")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "恢复并重启".to_string(),
                "取消".to_string(),
            ))
            .blocking_show()
    })
    .await
    .map_err(|e| e.to_string())?;
    if !ok {
        return Ok(json!({ "cancelled": true }));
    }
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
    std::fs::copy(&path, &dbp).map_err(|e| format!("恢复失败，当前数据库未被修改：{e}"))?;
    paths::log(&format!(
        "restore backup from {} (auto backup {})",
        path.display(),
        auto.display()
    ));
    app.restart()
}
