use crate::host;
use crate::{
    AdviceItem, AppOption, AppRow, AppWindow, BucketItem, CategoryRow, DetailPoint, LimitRow,
    MetricItem, NotifSource, PickerOption, RuleRow, St,
};
use base64::Engine;
use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use screentime_core::icons::IconCache;
use screentime_core::ipc::{self, Request};
use screentime_core::{paths, query, update};
use serde_json::{json, Value};
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WEEKDAYS: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
const KIND_LABEL: [(&str, &str); 5] = [
    ("ignore", "忽略应用"),
    ("allow_bg", "允许后台"),
    ("category", "改分类"),
    ("rename", "改名"),
    ("merge", "合并到"),
];

enum PendingConfirm {
    None,
    Prune,
    DeleteCategory(i64),
    MigrateDir(PathBuf),
    RestoreData(PathBuf),
}

enum AsyncKind {
    CheckUpdate,
    Migrate,
    Restore,
    Backup,
    Export,
    Prune,
}

struct Ctx {
    ui: AppWindow,
    icons: Arc<IconCache>,
    icon_images: HashMap<String, Image>,
    icon_tries: HashMap<String, u32>,
    icons_inflight: bool,
    range: String,
    anchor: Option<String>,
    sel: Option<String>,
    last_page_key: Option<String>,
    data: Option<Value>,
    settings: Option<Value>,
    sys: Value,
    expanded: Option<String>,
    detail: Option<Value>,
    manage: Option<Value>,
    limits: Option<Value>,
    limit_apps: Vec<(String, String)>,
    editing_cat_id: Option<i64>,
    editing_limit_app: Option<String>,
    picker_context: String,
    pending_confirm: PendingConfirm,
    migrating: bool,
    update_dot_cleared: bool,
    about_dot_cleared: bool,
    loading: bool,
    dark: bool,
    toast_gen: Arc<AtomicU64>,
    snapshot_path: Option<PathBuf>,
    snapshot_view: Option<String>,
    sys_timer: Option<slint::Timer>,
    dash_timer: Option<slint::Timer>,
    settings_timer: Option<slint::Timer>,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

fn with_ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|cell| {
        let mut slot = cell.borrow_mut();
        let ctx = slot.as_mut().expect("controller not initialized");
        f(ctx)
    })
}

// ---------------------------------------------------------------------------
// formatting helpers
// ---------------------------------------------------------------------------

fn jstr(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn jbool(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
}

fn jf64(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn ji64(v: &Value, k: &str) -> i64 {
    v.get(k)
        .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)))
        .unwrap_or(0)
}

fn fmt_dur(secs: f64) -> String {
    let s = secs.max(0.0).round() as i64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    if h > 0 {
        format!("{h} 小时 {m} 分")
    } else if m > 0 {
        format!("{m} 分钟")
    } else if s > 0 {
        format!("{s} 秒")
    } else {
        "0 分钟".to_string()
    }
}

fn fmt_hero(secs: f64) -> String {
    let s = secs.max(0.0).round() as i64;
    if s == 0 {
        return "0 分钟".to_string();
    }
    if s < 60 {
        return format!("{s} 秒");
    }
    let m = s / 60;
    if m < 60 {
        return format!("{m} 分钟");
    }
    let h = m / 60;
    let mm = m % 60;
    if mm > 0 {
        format!("{h} 小时 {mm} 分")
    } else {
        format!("{h} 小时")
    }
}

fn gb(bytes: f64) -> String {
    format!("{:.1}", bytes / 1024.0 / 1024.0 / 1024.0)
}

fn initials(name: &str) -> String {
    let s = name.trim();
    s.chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

fn parse_color(c: &str) -> Color {
    let s = c.trim();
    if s.len() == 7 && s.starts_with('#') {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[1..3], 16),
            u8::from_str_radix(&s[3..5], 16),
            u8::from_str_radix(&s[5..7], 16),
        ) {
            return Color::from_rgb_u8(r, g, b);
        }
    }
    Color::from_rgb_u8(0x9A, 0x9A, 0xA0)
}

fn safe_color(c: &str) -> String {
    let s = c.trim();
    if s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|ch| ch.is_ascii_hexdigit()) {
        s.to_string()
    } else {
        "#9A9AA0".to_string()
    }
}

fn app_tone(app: &str) -> Color {
    match app.to_lowercase().as_str() {
        "wechat.exe" | "weixin.exe" => Color::from_rgb_u8(0x07, 0xC1, 0x60),
        "steam.exe" => Color::from_rgb_u8(0x1B, 0x28, 0x38),
        "spotify.exe" => Color::from_rgb_u8(0x1D, 0xB9, 0x54),
        "qq.exe" => Color::from_rgb_u8(0x12, 0xB7, 0xF5),
        _ => Color::from_rgb_u8(0x8E, 0x8E, 0x93),
    }
}

fn parse_day(key: &str) -> Option<NaiveDate> {
    let day: String = key.chars().take(10).collect();
    NaiveDate::parse_from_str(&day, "%Y-%m-%d").ok()
}

fn weekday_cn(d: NaiveDate) -> &'static str {
    let idx = d.weekday().num_days_from_sunday() as usize;
    WEEKDAYS[idx]
}

fn full_date_label(day_key: &str) -> String {
    match parse_day(day_key) {
        Some(d) => format!(
            "{}年{}月{}日 {}",
            d.year(),
            d.month(),
            d.day(),
            weekday_cn(d)
        ),
        None => day_key.to_string(),
    }
}

fn page_title(d: &Value) -> String {
    let range = jstr(d, "range");
    if jbool(d, "is_current") {
        return match range.as_str() {
            "week" => "本周使用",
            "month" => "本月使用",
            _ => "今日使用",
        }
        .to_string();
    }
    let start_key = {
        let s = jstr(d, "period_start");
        if s.is_empty() {
            jstr(d, "anchor")
        } else {
            s
        }
    };
    let day = parse_day(&start_key);
    match range.as_str() {
        "today" => match day {
            Some(d) => format!("{}月{}日使用", d.month(), d.day()),
            None => "今日使用".to_string(),
        },
        "week" => "当周使用".to_string(),
        _ => match day {
            Some(d) => format!("{}年{}月使用", d.year(), d.month()),
            None => "本月使用".to_string(),
        },
    }
}

fn page_caption(d: &Value) -> String {
    let range = jstr(d, "range");
    let start_key = {
        let s = jstr(d, "period_start");
        if s.is_empty() {
            jstr(d, "anchor")
        } else {
            s
        }
    };
    let Some(s) = parse_day(&start_key) else {
        return start_key;
    };
    if range == "today" {
        return format!("{}月{}日 {}", s.month(), s.day(), weekday_cn(s));
    }
    if range == "week" {
        let end_key = {
            let e = jstr(d, "period_end");
            if e.is_empty() {
                start_key.clone()
            } else {
                e
            }
        };
        let e = parse_day(&end_key).unwrap_or(s);
        if s.year() == e.year() {
            return format!(
                "{}年{}月{}日 – {}月{}日",
                s.year(),
                s.month(),
                s.day(),
                e.month(),
                e.day()
            );
        }
        return format!(
            "{}年{}月{}日 – {}年{}月{}日",
            s.year(),
            s.month(),
            s.day(),
            e.year(),
            e.month(),
            e.day()
        );
    }
    format!("{}年{}月", s.year(), s.month())
}

fn sel_short_label(sel: &str, range: &str) -> String {
    if range == "today" {
        if sel.len() >= 16 {
            sel[11..16].to_string()
        } else {
            sel.to_string()
        }
    } else {
        match parse_day(sel) {
            Some(d) => format!("{}月{}日", d.month(), d.day()),
            None => sel.to_string(),
        }
    }
}

fn tick_label(bucket: &Value, range: &str) -> String {
    let key = jstr(bucket, "key");
    if range == "today" {
        let h: i64 = key.get(11..13).and_then(|s| s.parse().ok()).unwrap_or(0);
        if h % 3 == 0 {
            h.to_string()
        } else {
            String::new()
        }
    } else {
        let day = parse_day(&key);
        match range {
            "week" => day.map(|d| weekday_cn(d).to_string()).unwrap_or_default(),
            _ => match day {
                Some(d) => {
                    let dom = d.day();
                    if dom == 1 || dom % 5 == 0 {
                        dom.to_string()
                    } else {
                        String::new()
                    }
                }
                None => String::new(),
            },
        }
    }
}

fn bar_title(bucket: &Value, range: &str) -> String {
    let key = jstr(bucket, "key");
    let day = key.chars().take(10).collect::<String>();
    if range == "today" {
        let h: i64 = key.get(11..13).and_then(|s| s.parse().ok()).unwrap_or(0);
        format!("{} {:02}:00–{:02}:00", full_date_label(&day), h, h + 1)
    } else {
        full_date_label(&day)
    }
}

fn format_checked_time(ts: i64) -> String {
    if ts <= 0 {
        return "刚刚".to_string();
    }
    match Local.timestamp_opt(ts, 0).single() {
        Some(dt) => format!(
            "{:02}-{:02} {:02}:{:02}",
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute()
        ),
        None => "刚刚".to_string(),
    }
}

fn counts_text(p: &Value) -> String {
    if !p.is_object() {
        return String::new();
    }
    let total =
        ji64(p, "usage") + ji64(p, "active") + ji64(p, "sessions") + ji64(p, "notifications");
    if total > 0 {
        format!("，清理 {total} 条旧记录")
    } else {
        "，没有需要清理的旧记录".to_string()
    }
}

fn error_text(s: &str) -> String {
    let t = s.trim();
    let t = t.strip_prefix("Error: ").unwrap_or(t);
    t.chars().take(160).collect()
}

fn ring_arc(pct: f64) -> String {
    let p = pct.clamp(0.0, 100.0);
    if p <= 0.0 {
        return String::new();
    }
    if p >= 99.99 {
        return "M 44 5 A 39 39 0 1 1 43.99 5".to_string();
    }
    let end = -90.0 + 360.0 * p / 100.0;
    let rad = end.to_radians();
    let x = 44.0 + 39.0 * rad.cos();
    let y = 44.0 + 39.0 * rad.sin();
    let large = if p > 50.0 { 1 } else { 0 };
    format!("M 44 5 A 39 39 0 {large} 1 {x:.2} {y:.2}")
}

fn spark_path(arr: &[f64]) -> String {
    if arr.is_empty() {
        return String::new();
    }
    let n = arr.len();
    let mut out = String::new();
    for (i, v) in arr.iter().enumerate() {
        let x = if n > 1 {
            i as f64 / (n - 1) as f64 * 300.0
        } else {
            0.0
        };
        let pct = v.clamp(0.0, 100.0);
        let y = 52.0 - pct / 100.0 * 48.0;
        if i == 0 {
            out.push_str(&format!("M {x:.1} {y:.1}"));
        } else {
            out.push_str(&format!(" L {x:.1} {y:.1}"));
        }
    }
    out
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref().to_string())
}

// ---------------------------------------------------------------------------
// IPC helpers
// ---------------------------------------------------------------------------

fn runtime_short() -> Result<Value, String> {
    ipc::request_with_timeout(&Request::Runtime, Duration::from_millis(500))
}

fn request_short(req: &Request) -> Result<Value, String> {
    ipc::request_with_timeout(req, Duration::from_millis(1500))
}

fn ensure_daemon(timeout: Duration) -> Result<(), String> {
    if ipc::connect(Duration::from_millis(150)).is_ok() {
        return Ok(());
    }
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .map(|p| p.join("ScreenTimeDaemon.exe"))
        .ok_or_else(|| "无法定位程序目录".to_string())?;
    if !exe.exists() {
        return Err(format!("找不到后台服务：{}", exe.display()));
    }
    std::process::Command::new(&exe)
        .spawn()
        .map_err(|e| format!("无法启动后台服务：{e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        if ipc::connect(Duration::from_millis(100)).is_ok() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("后台服务启动超时".to_string());
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

fn wait_for_daemon(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if ipc::connect(Duration::from_millis(150)).is_ok() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

// ---------------------------------------------------------------------------
// toast / async plumbing
// ---------------------------------------------------------------------------

fn show_toast(ctx: &mut Ctx, msg: impl AsRef<str>) {
    let text = msg.as_ref().chars().take(180).collect::<String>();
    ctx.ui.set_toast_text(ss(text));
    ctx.ui.set_toast_visible(true);
    let gen = ctx.toast_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let counter = ctx.toast_gen.clone();
    slint::Timer::single_shot(Duration::from_millis(2600), move || {
        if counter.load(Ordering::SeqCst) == gen {
            let _ = slint::invoke_from_event_loop(|| {
                with_ctx(|ctx| ctx.ui.set_toast_visible(false));
            });
        }
    });
}

fn spawn_value<F>(kind: AsyncKind, work: F)
where
    F: FnOnce() -> Result<Value, String> + Send + 'static,
{
    std::thread::spawn(move || {
        let res = work();
        let _ = slint::invoke_from_event_loop(move || {
            on_async_done(kind, res);
        });
    });
}

// ---------------------------------------------------------------------------
// theme
// ---------------------------------------------------------------------------

fn system_uses_dark() -> bool {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let name: Vec<u16> = "AppsUseLightTheme"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut core::ffi::c_void,
            &mut size,
        )
    };
    if rc == ERROR_SUCCESS {
        value == 0
    } else {
        false
    }
}

fn is_dark_for(mode: &str) -> bool {
    match mode {
        "dark" => true,
        "light" => false,
        _ => system_uses_dark(),
    }
}

fn apply_dark(ctx: &mut Ctx, dark: bool, force_window: bool) {
    let changed = ctx.dark != dark;
    ctx.dark = dark;
    ctx.ui.set_dark(dark);
    ctx.ui.global::<St>().set_dark(dark);
    if (changed || force_window) && !host::apply_window_theme(dark) {
        schedule_theme_retry(3);
    }
}

fn schedule_theme_retry(remaining: u32) {
    if remaining == 0 {
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(220), move || {
        let dark = with_ctx(|ctx| ctx.dark);
        if !host::apply_window_theme(dark) {
            schedule_theme_retry(remaining - 1);
        }
    });
}

// ---------------------------------------------------------------------------
// settings
// ---------------------------------------------------------------------------

fn merge_settings(base: &Value, runtime: &Value) -> Value {
    let mut out = base.clone();
    if let (Some(o), Some(r)) = (out.as_object_mut(), runtime.as_object()) {
        for (k, v) in r {
            o.insert(k.clone(), v.clone());
        }
    }
    out
}

fn load_settings_value() -> Result<Value, String> {
    let base = query::get_settings_base();
    let runtime = runtime_short()?;
    Ok(merge_settings(&base, &runtime))
}

fn apply_settings(ui: &AppWindow, ctx: &mut Ctx, s: Value, force_inputs: bool) {
    ctx.settings = Some(s.clone());
    let theme_mode = {
        let t = jstr(&s, "theme");
        if t == "light" || t == "dark" {
            t
        } else {
            "system".to_string()
        }
    };
    let dark = is_dark_for(&theme_mode);
    apply_dark(ctx, dark, false);
    let theme_display = match theme_mode.as_str() {
        "light" => "浅色",
        "dark" => "深色",
        _ => "跟随系统",
    };
    ui.set_theme_mode(ss(&theme_mode));
    ui.set_theme_display(ss(theme_display));

    let paused = jbool(&s, "paused");
    let collector_alive = s
        .get("collector_alive")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let autostart_on = jbool(&s, "autostart");
    let title_capture = jbool(&s, "title_capture");
    let notif_paused = jbool(&s, "notif_paused");
    let limits_enabled = jbool(&s, "limits_enabled");
    let sedentary_enabled = s
        .get("sedentary_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let sedentary_minutes = ji64(&s, "sedentary_minutes");
    let sedentary_minutes = if (15..=240).contains(&sedentary_minutes) {
        sedentary_minutes
    } else {
        60
    };
    let retention_days = ji64(&s, "retention_days");
    let update_check = s
        .get("update_check")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let version = jstr(&s, "version");
    let data_dir = jstr(&s, "data_dir");
    let data_dir_is_default = jbool(&s, "data_dir_is_default");

    ui.set_paused(paused);
    ui.set_collector_alive(collector_alive);
    ui.set_collector_status(ss(if collector_alive {
        "采集线程运行中"
    } else {
        "采集线程未运行"
    }));
    ui.set_capture_state_text(ss(if paused { "已暂停" } else { "采集中" }));
    ui.set_autostart(autostart_on);
    ui.set_title_capture(title_capture);
    ui.set_notif_paused(notif_paused);
    ui.set_limits_enabled(limits_enabled);
    ui.set_sedentary_enabled(sedentary_enabled);
    ui.set_update_check(update_check);
    ui.set_version(ss(if version.is_empty() {
        env!("CARGO_PKG_VERSION")
    } else {
        &version
    }));
    ui.set_data_dir(ss(&data_dir));
    ui.set_data_dir_is_default(data_dir_is_default);
    ui.set_migrating(ctx.migrating);
    if force_inputs {
        ui.set_retention_text(ss(retention_days.to_string()));
        ui.set_sedentary_minutes_text(ss(sedentary_minutes.to_string()));
    }

    let u = s.get("update").cloned().unwrap_or_else(|| json!({}));
    let checking = jbool(&u, "checking");
    let last_error = jstr(&u, "last_error");
    let has_update = jbool(&u, "has_update");
    let latest = jstr(&u, "latest_version");
    let last_checked = ji64(&u, "last_checked");
    let checked_text = if last_checked > 0 {
        format_checked_time(last_checked)
    } else {
        "刚刚".to_string()
    };
    ui.set_update_checking(checking);
    let (status, tone, link) = if checking {
        ("正在检查更新…".to_string(), 0, false)
    } else if !last_error.is_empty() {
        (format!("检查失败：{last_error}"), 1, false)
    } else if has_update {
        (
            format!("发现新版本 {}（{}）", latest, checked_text),
            2,
            true,
        )
    } else if last_checked > 0 {
        (
            format!("已是最新版本 v{version}（{}）", checked_text),
            0,
            false,
        )
    } else if !update_check {
        ("自动检查已关闭".to_string(), 0, false)
    } else {
        ("尚未检查".to_string(), 0, false)
    };
    ui.set_update_status(ss(status));
    ui.set_update_status_tone(tone);
    ui.set_release_link_visible(link);
    let found = update_check && has_update;
    ui.set_update_dot_visible(found && !ctx.update_dot_cleared);
    ui.set_about_dot_visible(found && !ctx.about_dot_cleared);

    if let Some(d) = ctx.data.clone() {
        let mut d2 = d;
        if let Some(obj) = d2.as_object_mut() {
            obj.insert("paused".into(), json!(paused));
        }
        ctx.data = Some(d2);
    }
    update_status_and_notice(ui, ctx);
}

fn refresh_settings_inner(ctx: &mut Ctx, force_inputs: bool) -> Result<(), String> {
    let s = load_settings_value()?;
    let ui = ctx.ui.clone_strong();
    apply_settings(&ui, ctx, s, force_inputs);
    Ok(())
}

fn refresh_settings(force_inputs: bool) -> Result<(), String> {
    with_ctx(|ctx| refresh_settings_inner(ctx, force_inputs))
}

fn update_status_and_notice(ui: &AppWindow, ctx: &mut Ctx) {
    let s = ctx.settings.clone().unwrap_or_else(|| json!({}));
    let collector_alive = s
        .get("collector_alive")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let paused = s.get("paused").and_then(|v| v.as_bool()).unwrap_or(false);
    if !collector_alive {
        ui.set_notice_kind(2);
        ui.set_notice_text(ss("采集未运行，正在显示最后一次成功数据。"));
        ui.set_status_line(ss("采集未运行"));
    } else if paused {
        ui.set_notice_kind(1);
        ui.set_notice_text(ss("采集已暂停，休息时间不会计入。"));
    } else {
        ui.set_notice_kind(0);
        ui.set_notice_text(ss(""));
    }
    if collector_alive {
        if let Some(d) = &ctx.data {
            let today_total = d
                .get("today_fg")
                .and_then(|v| v.as_f64())
                .unwrap_or_else(|| jf64(d, "total"));
            let days = d
                .get("advice")
                .and_then(|a| a.get("days"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let line = format!(
                "{} · 今日 {} · 有效记录 {} 天",
                if paused {
                    "采集已暂停"
                } else {
                    "正在采集"
                },
                fmt_dur(today_total),
                days
            );
            ui.set_status_line(ss(line));
        }
    }
}

// ---------------------------------------------------------------------------
// dashboard
// ---------------------------------------------------------------------------

fn refresh_dashboard_inner(ctx: &mut Ctx) -> Result<(), String> {
    let rt = runtime_short()?;
    let paused = jbool(&rt, "paused");
    let today_secs = rt.get("today_secs").and_then(|v| v.as_u64()).unwrap_or(0);
    if let Some(s) = ctx.settings.as_mut() {
        if let Some(obj) = s.as_object_mut() {
            obj.insert("paused".into(), json!(paused));
        }
    }
    let mut data = query::dashboard(
        &ctx.range,
        ctx.sel.as_deref(),
        ctx.anchor.as_deref(),
        paused,
        today_secs,
    )?;
    if let Some(sel) = data.get("sel").and_then(|v| v.as_str()).map(String::from) {
        let valid = data
            .get("buckets")
            .and_then(|b| b.as_array())
            .map(|arr| {
                arr.iter().any(|b| {
                    jstr(b, "key") == sel
                        && !b.get("future").and_then(|f| f.as_bool()).unwrap_or(false)
                })
            })
            .unwrap_or(false);
        if !valid {
            ctx.sel = None;
            data = query::dashboard(&ctx.range, None, ctx.anchor.as_deref(), paused, today_secs)?;
        }
    }
    let is_current = jbool(&data, "is_current");
    if is_current {
        ctx.anchor = None;
    } else {
        let a = jstr(&data, "anchor");
        if !a.is_empty() {
            ctx.anchor = Some(a);
        }
    }
    let page_key = format!("{}|{:?}|{}", jstr(&data, "range"), ctx.anchor, is_current);
    if ctx.last_page_key.as_deref() != Some(&page_key) {
        ctx.last_page_key = Some(page_key);
        ctx.detail = None;
    }
    ctx.data = Some(data.clone());
    ctx.loading = false;
    let ui = ctx.ui.clone_strong();
    ui.set_loading(false);
    render_dashboard(&ui, ctx, &data, paused);
    render_system_from_cache(ctx);
    Ok(())
}

fn refresh_dashboard() -> Result<(), String> {
    with_ctx(refresh_dashboard_inner)
}

fn render_dashboard(ui: &AppWindow, ctx: &mut Ctx, d: &Value, _paused: bool) {
    let range = jstr(d, "range");
    ui.set_range(ss(&range));
    ui.set_range_label(ss(page_title(d)));
    ui.set_hero_value(ss(fmt_hero(jf64(d, "total"))));
    let active_text = {
        let t = jstr(d, "active_text");
        if t.is_empty() {
            "0 分钟".to_string()
        } else {
            t
        }
    };
    let bg_text = {
        let t = jstr(d, "total_bg_text");
        if t.is_empty() {
            "0 分钟".to_string()
        } else {
            t
        }
    };
    ui.set_hero_sub(ss(format!("在电脑前 {} · 后台 {}", active_text, bg_text)));
    ui.set_period_caption(ss(page_caption(d)));
    let return_label = match range.as_str() {
        "week" => "回到本周",
        "month" => "回到本月",
        _ => "回到今天",
    };
    ui.set_return_label(ss(return_label));
    ui.set_return_visible(!jbool(d, "is_current"));
    let sel = jstr(d, "sel");
    let sel_opt = if sel.is_empty() {
        None
    } else {
        Some(sel.clone())
    };
    ctx.sel = sel_opt.clone();
    let hint = match &sel_opt {
        Some(s) => format!("已选 {}", sel_short_label(s, &range)),
        None => "点击时间筛选".to_string(),
    };
    ui.set_timeline_hint(ss(hint));
    ui.set_can_prev(jbool(d, "can_prev"));
    ui.set_can_next(jbool(d, "can_next"));
    ui.set_hover_index(-1);

    let max_seconds = if range == "today" { 3600.0 } else { 86400.0 };
    let buckets: Vec<BucketItem> = d
        .get("buckets")
        .and_then(|b| b.as_array())
        .map(|arr| {
            arr.iter()
                .map(|b| {
                    let total = jf64(b, "total");
                    let key = jstr(b, "key");
                    BucketItem {
                        level: (total / max_seconds).clamp(0.0, 1.0) as f32,
                        future: jbool(b, "future"),
                        current: jbool(b, "current"),
                        selected: sel_opt.as_deref() == Some(key.as_str()),
                        tick: ss(tick_label(b, &range)),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ui.set_buckets(model(buckets));

    let m = d.get("metrics").cloned().unwrap_or_else(|| json!({}));
    let period_word = match range.as_str() {
        "today" => "当日",
        "week" => "当周",
        _ => "当月",
    };
    let window_text = if sel_opt.is_some() {
        "仅选中时段"
    } else {
        period_word
    };
    let notif = ji64(&m, "notif");
    let notif_text = if sel_opt.is_some() {
        format!("本时段通知 {notif} 条")
    } else {
        format!("{window_text}通知 {notif} 条")
    };
    let fg_text = {
        let t = jstr(&m, "fg_text");
        if t.is_empty() {
            "0 分钟".to_string()
        } else {
            t
        }
    };
    let m_bg_text = {
        let t = jstr(&m, "bg_text");
        if t.is_empty() {
            "0 分钟".to_string()
        } else {
            t
        }
    };
    let metrics = vec![
        MetricItem {
            k: ss("在电脑前"),
            v: ss(fmt_dur(jf64(&m, "active"))),
            s: ss("键鼠离开 5 分钟暂停计时"),
        },
        MetricItem {
            k: ss("前台时长"),
            v: ss(&fg_text),
            s: ss(window_text),
        },
        MetricItem {
            k: ss("后台时长"),
            v: ss(&m_bg_text),
            s: ss("进程在跑但不在前台"),
        },
        MetricItem {
            k: ss("打开次数"),
            v: ss(ji64(&m, "opens").to_string()),
            s: ss(notif_text),
        },
    ];
    ui.set_metrics(model(metrics));

    let apps_arr = d
        .get("apps")
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default();
    let apps_hint = if let Some(s) = &sel_opt {
        format!(
            "仅显示 {} 的数据 · 共 {} 个",
            sel_short_label(s, &range),
            apps_arr.len()
        )
    } else {
        format!("{} 个应用 · 前台时长按比例显示", apps_arr.len())
    };
    ui.set_apps_hint(ss(apps_hint));
    ui.set_apps_empty(apps_arr.is_empty());
    render_apps(ui, ctx, d);
    ensure_icons(ctx, d);

    let need_detail = ctx.expanded.clone();
    if let Some(app) = need_detail {
        match load_detail_value(ctx, &app) {
            Ok(det) => {
                ctx.detail = Some(det.clone());
                render_detail(ui, ctx, &det);
            }
            Err(_) => {
                ctx.detail = None;
                render_detail_empty(ui, ctx);
            }
        }
    }

    let total_notif = ji64(d, "total_notif");
    ui.set_notif_hint(ss(if total_notif > 0 {
        format!("{total_notif} 条")
    } else {
        "本时段无通知".to_string()
    }));
    let sources_arr = d
        .get("notif_sources")
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default();
    ui.set_notif_empty(sources_arr.is_empty());
    let sources: Vec<NotifSource> = sources_arr
        .iter()
        .map(|s| {
            let title = s
                .get("titles")
                .and_then(|t| t.as_array())
                .and_then(|a| a.first())
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string();
            NotifSource {
                name: ss(jstr(s, "name")),
                count_text: ss(format!("{} 条", ji64(s, "count"))),
                has_title: !title.is_empty(),
                title: ss(title),
            }
        })
        .collect();
    ui.set_notif_sources(model(sources));

    let adv = d.get("advice").cloned().unwrap_or_else(|| json!({}));
    let locked = jbool(&adv, "locked");
    ui.set_advice_locked(locked);
    ui.set_advice_hint(ss(if locked {
        "数据不足".to_string()
    } else {
        jstr(&adv, "message")
    }));
    ui.set_advice_locked_text(ss(jstr(&adv, "message")));
    let items: Vec<AdviceItem> = adv
        .get("items")
        .and_then(|i| i.as_array())
        .map(|arr| {
            arr.iter()
                .map(|i| {
                    let level = jstr(i, "level");
                    let dot = match level.as_str() {
                        "warn" => Color::from_rgb_u8(0xFF, 0x9F, 0x0A),
                        "good" => Color::from_rgb_u8(0x34, 0xC7, 0x59),
                        _ => Color::from_rgb_u8(0x32, 0xAD, 0xE6),
                    };
                    AdviceItem {
                        title: ss(jstr(i, "title")),
                        text: ss(jstr(i, "text")),
                        dot_color: dot,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ui.set_advice_items(model(items));
    update_status_and_notice(ui, ctx);
}

fn render_apps(ui: &AppWindow, ctx: &Ctx, d: &Value) {
    let expanded = ctx.expanded.clone();
    let rows: Vec<AppRow> = d
        .get("apps")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .map(|a| {
                    let app = jstr(a, "app");
                    let name = jstr(a, "name");
                    let bg_only = jbool(a, "background_only");
                    let fg_text = jstr(a, "fg_text");
                    let bg_text = jstr(a, "bg_text");
                    let main_time = if bg_only {
                        if bg_text.is_empty() {
                            "0 分钟".to_string()
                        } else {
                            bg_text.clone()
                        }
                    } else if fg_text.is_empty() {
                        "0 分钟".to_string()
                    } else {
                        fg_text.clone()
                    };
                    let mut parts: Vec<String> = Vec::new();
                    if !bg_only && jf64(a, "bg") > 0.5 {
                        parts.push(format!("后台 {bg_text}"));
                    }
                    parts.push(format!("打开 {}", ji64(a, "opens")));
                    if ji64(a, "notif") > 0 {
                        parts.push(format!("通知 {}", ji64(a, "notif")));
                    }
                    let icon = ctx.icon_images.get(&app).cloned();
                    AppRow {
                        app: ss(&app),
                        name: ss(&name),
                        category: ss(jstr(a, "category")),
                        color: parse_color(&jstr(a, "color")),
                        tone: app_tone(&app),
                        initials: ss(initials(&name)),
                        pct: jf64(a, "pct") as f32,
                        bg_only,
                        main_time: ss(main_time),
                        sub: ss(parts.join(" · ")),
                        has_icon: icon.is_some(),
                        icon: icon.unwrap_or_default(),
                        expanded: expanded.as_deref() == Some(app.as_str()),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ui.set_apps(model(rows));
}

fn render_detail_empty(ui: &AppWindow, ctx: &Ctx) {
    let range = ctx
        .data
        .as_ref()
        .map(|d| jstr(d, "range"))
        .unwrap_or_else(|| ctx.range.clone());
    let cap = match range.as_str() {
        "today" => "当日分时",
        "week" => "当周每日",
        _ => "当月每日",
    };
    ui.set_detail_cap(ss(cap));
    ui.set_detail_empty(true);
    ui.set_detail_points(model(Vec::<DetailPoint>::new()));
}

fn render_detail(ui: &AppWindow, ctx: &Ctx, det: &Value) {
    let range = ctx
        .data
        .as_ref()
        .map(|d| jstr(d, "range"))
        .unwrap_or_else(|| ctx.range.clone());
    let cap = match range.as_str() {
        "today" => "当日分时",
        "week" => "当周每日",
        _ => "当月每日",
    };
    ui.set_detail_cap(ss(cap));
    let points = det
        .get("points")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default();
    let max = points
        .iter()
        .map(|p| jf64(p, "value"))
        .fold(1.0_f64, f64::max);
    let any = points.iter().any(|p| jf64(p, "value") > 0.0);
    ui.set_detail_empty(!any);
    let rows: Vec<DetailPoint> = points
        .iter()
        .map(|p| {
            let v = jf64(p, "value");
            DetailPoint {
                level: (v / max).clamp(0.0, 1.0) as f32,
                has_value: v > 0.0,
                label: ss(jstr(p, "label")),
            }
        })
        .collect();
    ui.set_detail_points(model(rows));
}

fn load_detail_value(ctx: &Ctx, app: &str) -> Result<Value, String> {
    let range = ctx
        .data
        .as_ref()
        .map(|d| jstr(d, "range"))
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| ctx.range.clone());
    let anchor: Option<String> = if let Some(a) = &ctx.anchor {
        Some(a.clone())
    } else if let Some(d) = &ctx.data {
        if jbool(d, "is_current") {
            None
        } else {
            let a = jstr(d, "anchor");
            if a.is_empty() {
                None
            } else {
                Some(a)
            }
        }
    } else {
        None
    };
    query::app_detail(app, &range, anchor.as_deref())
}

fn decode_icon(url: &str) -> Option<Image> {
    let prefix = "data:image/png;base64,";
    let b64 = url.strip_prefix(prefix)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    Image::load_from_data(&bytes, Some("png")).ok()
}

fn ensure_icons(ctx: &mut Ctx, d: &Value) {
    if ctx.icons_inflight {
        return;
    }
    let mut missing: Vec<String> = Vec::new();
    {
        let mut consider = |app: &str, ctx: &Ctx| {
            if app.is_empty() || ctx.icon_images.contains_key(app) {
                return;
            }
            if ctx.icon_tries.get(app).copied().unwrap_or(0) >= 4 {
                return;
            }
            if !missing.iter().any(|m| m == app) {
                missing.push(app.to_string());
            }
        };
        if let Some(arr) = d.get("apps").and_then(|a| a.as_array()) {
            for a in arr {
                consider(&jstr(a, "app"), ctx);
            }
        }
        if let Some(limits) = &ctx.limits {
            if let Some(arr) = limits.get("limits").and_then(|a| a.as_array()) {
                for l in arr {
                    consider(&jstr(l, "app"), ctx);
                }
            }
        }
    }
    if missing.is_empty() {
        return;
    }
    ctx.icons_inflight = true;
    let icons = ctx.icons.clone();
    std::thread::spawn(move || {
        let mut out: Vec<(String, String)> = Vec::new();
        for app in missing {
            let data = query::icon(&icons, &app);
            out.push((app, data));
        }
        let _ = slint::invoke_from_event_loop(move || {
            on_icons_loaded(out);
        });
    });
}

fn on_icons_loaded(items: Vec<(String, String)>) {
    with_ctx(|ctx| {
        ctx.icons_inflight = false;
        for (app, data) in items {
            if let Some(img) = decode_icon(&data) {
                ctx.icon_images.insert(app, img);
            } else {
                *ctx.icon_tries.entry(app).or_insert(0) += 1;
            }
        }
        let ui = ctx.ui.clone_strong();
        if let Some(d) = ctx.data.clone() {
            render_apps(&ui, ctx, &d);
        }
        if ctx.limits.is_some() {
            render_limits(&ui, ctx);
        }
    });
}

// ---------------------------------------------------------------------------
// system panel
// ---------------------------------------------------------------------------

fn refresh_system_inner(ctx: &mut Ctx) {
    if let Ok(sys) = ipc::request_with_timeout(&Request::System, Duration::from_millis(500)) {
        ctx.sys = sys;
        render_system_from_cache(ctx);
    }
}

fn render_system_from_cache(ctx: &mut Ctx) {
    let s = ctx.sys.clone();
    let ui = ctx.ui.clone_strong();
    let available = jbool(&s, "available");
    let cpu = jf64(&s, "cpu5").round();
    let mem = jf64(&s, "mem5").round();
    let dark = ctx.dark;
    let primary = if dark {
        Color::from_rgb_u8(0x7B, 0x79, 0xFF)
    } else {
        Color::from_rgb_u8(0x58, 0x56, 0xD6)
    };
    let info = if dark {
        Color::from_rgb_u8(0x64, 0xD2, 0xFF)
    } else {
        Color::from_rgb_u8(0x32, 0xAD, 0xE6)
    };
    let danger = if dark {
        Color::from_rgb_u8(0xFF, 0x45, 0x3A)
    } else {
        Color::from_rgb_u8(0xFF, 0x3B, 0x30)
    };
    let selection = if dark {
        Color::from_rgb_u8(0xFF, 0xB3, 0x40)
    } else {
        Color::from_rgb_u8(0xFF, 0x9F, 0x0A)
    };
    let cpu_color = if cpu >= 90.0 {
        danger
    } else if cpu >= 80.0 {
        selection
    } else {
        primary
    };
    let mem_color = if mem >= 90.0 {
        danger
    } else if mem >= 80.0 {
        selection
    } else {
        info
    };
    ui.set_sys_available(available);
    ui.set_cpu_text(ss(if available {
        format!("{}%", cpu as i64)
    } else {
        "—".to_string()
    }));
    ui.set_mem_text(ss(if available {
        format!("{}%", mem as i64)
    } else {
        "—".to_string()
    }));
    ui.set_cpu_color(cpu_color);
    ui.set_mem_color(mem_color);
    ui.set_cpu_arc(ss(if available {
        ring_arc(cpu)
    } else {
        String::new()
    }));
    ui.set_mem_arc(ss(if available {
        ring_arc(mem)
    } else {
        String::new()
    }));
    let cores = ji64(&s, "cores").max(1);
    ui.set_cpu_sub(ss(format!("{cores} 核")));
    let mem_total = jf64(&s, "mem_total");
    let mem_used = jf64(&s, "mem_used");
    ui.set_mem_sub(ss(if mem_total > 0.0 {
        format!("{} / {} GB", gb(mem_used), gb(mem_total))
    } else {
        String::new()
    }));
    ui.set_sys_hint(ss(if available {
        "实时 · 2 秒刷新"
    } else {
        "采集未运行"
    }));
    ui.set_sys_left(ss(if available {
        format!(
            "本工具 {:.1}% CPU · {} MB",
            jf64(&s, "self_cpu"),
            (jf64(&s, "self_mem") / 1024.0 / 1024.0).round() as i64
        )
    } else {
        "等待采样".to_string()
    }));
    ui.set_sys_right(ss(if available { "最近 60 秒" } else { "" }));
    let cpus: Vec<f64> = s
        .get("cpu_series")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
        .unwrap_or_default();
    let mems: Vec<f64> = s
        .get("mem_series")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
        .unwrap_or_default();
    let has_series = !cpus.is_empty() || !mems.is_empty();
    ui.set_spark_visible(has_series);
    ui.set_spark_cpu(ss(spark_path(&cpus)));
    ui.set_spark_mem(ss(spark_path(&mems)));
}

// ---------------------------------------------------------------------------
// limits
// ---------------------------------------------------------------------------

fn refresh_limits_inner(ctx: &mut Ctx) -> Result<(), String> {
    let res = query::get_limits()?;
    ctx.limit_apps = res
        .get("apps")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .map(|a| (jstr(a, "app"), jstr(a, "name")))
                .collect()
        })
        .unwrap_or_default();
    ctx.limits = Some(res);
    let ui = ctx.ui.clone_strong();
    render_limits(&ui, ctx);
    if let Some(d) = ctx.data.clone() {
        ensure_icons(ctx, &d);
    }
    filter_limit_apps(ctx);
    Ok(())
}

fn refresh_limits() -> Result<(), String> {
    with_ctx(refresh_limits_inner)
}

fn render_limits(ui: &AppWindow, ctx: &Ctx) {
    let limits_enabled = ctx
        .settings
        .as_ref()
        .map(|s| jbool(s, "limits_enabled"))
        .unwrap_or(false);
    let arr = ctx
        .limits
        .as_ref()
        .and_then(|l| l.get("limits"))
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default();
    let rows: Vec<LimitRow> = arr
        .iter()
        .map(|l| {
            let app = jstr(l, "app");
            let name = {
                let n = jstr(l, "name");
                if n.is_empty() {
                    app.trim_end_matches(".exe").to_string()
                } else {
                    n
                }
            };
            let today_secs = l
                .get("today_fg_seconds")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let today_text = {
                let t = jstr(l, "today_fg_text");
                if t.is_empty() {
                    fmt_dur(today_secs)
                } else {
                    t
                }
            };
            let daily = ji64(l, "daily_minutes").max(1);
            let pct = ((today_secs / (daily as f64 * 60.0)) * 100.0)
                .round()
                .min(100.0) as f32;
            let icon = ctx.icon_images.get(&app).cloned();
            LimitRow {
                app: ss(&app),
                name: ss(&name),
                exe: ss(&app),
                meta_text: ss(format!("今日前台 {} / 限额 {} 分钟", today_text, daily)),
                pct,
                color: app_tone(&app),
                initials: ss(initials(&name)),
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                enabled: limits_enabled,
            }
        })
        .collect();
    ui.set_limits_empty(rows.is_empty());
    ui.set_limits(model(rows));
}

fn filter_limit_apps(ctx: &mut Ctx) {
    let q = ctx.ui.get_limit_app_text().trim().to_lowercase();
    let mut apps: Vec<(String, String)> = ctx.limit_apps.clone();
    if !q.is_empty() {
        apps.retain(|(app, name)| {
            app.to_lowercase().contains(&q) || name.to_lowercase().contains(&q)
        });
    }
    apps.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    let opts: Vec<AppOption> = apps
        .into_iter()
        .map(|(app, name)| AppOption {
            app: ss(&app),
            name: ss(if name.is_empty() { app.clone() } else { name }),
        })
        .collect();
    ctx.ui.set_limit_combo_empty(opts.is_empty());
    ctx.ui.set_limit_combo_options(model(opts));
}

// ---------------------------------------------------------------------------
// app management
// ---------------------------------------------------------------------------

fn refresh_manage_inner(ctx: &mut Ctx) -> Result<(), String> {
    let m = query::manage_data()?;
    ctx.manage = Some(m);
    let ui = ctx.ui.clone_strong();
    render_manage(&ui, ctx);
    Ok(())
}

fn refresh_manage() -> Result<(), String> {
    with_ctx(refresh_manage_inner)
}

fn render_manage(ui: &AppWindow, ctx: &Ctx) {
    let m = match &ctx.manage {
        Some(m) => m,
        None => return,
    };
    let mut name_map: HashMap<String, String> = HashMap::new();
    if let Some(apps) = m.get("apps").and_then(|a| a.as_array()) {
        for a in apps {
            name_map.insert(jstr(a, "app"), jstr(a, "name"));
        }
    }
    let rules_arr = m
        .get("rules")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();
    let rules: Vec<RuleRow> = rules_arr
        .iter()
        .map(|r| {
            let kind = jstr(r, "kind");
            let kind_label = KIND_LABEL
                .iter()
                .find(|(k, _)| *k == kind)
                .map(|(_, l)| *l)
                .unwrap_or(kind.as_str());
            let action = match kind.as_str() {
                "ignore" => "恢复",
                "merge" => "撤销合并",
                "allow_bg" => "移除",
                _ => "删除",
            };
            let raw_value = jstr(r, "value");
            let value = if kind == "merge" && !raw_value.is_empty() {
                let name = name_map
                    .get(&raw_value)
                    .cloned()
                    .unwrap_or_else(|| raw_value.clone());
                format!("→ {} ({})", name, raw_value)
            } else if !raw_value.is_empty() {
                format!("→ {}", raw_value)
            } else {
                String::new()
            };
            RuleRow {
                id: ji64(r, "id") as i32,
                kind_label: ss(kind_label),
                action: ss(action),
                pattern: ss(jstr(r, "pattern")),
                has_value: !value.is_empty(),
                value: ss(value),
                danger: !(kind == "ignore" || kind == "merge"),
            }
        })
        .collect();
    ui.set_rules_empty(rules.is_empty());
    ui.set_rules(model(rules));

    let cats_arr = m
        .get("categories")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default();
    let mut builtin: Vec<CategoryRow> = Vec::new();
    let mut custom: Vec<CategoryRow> = Vec::new();
    for c in &cats_arr {
        let row = CategoryRow {
            id: ji64(c, "id") as i32,
            name: ss(jstr(c, "name")),
            color: parse_color(&jstr(c, "color")),
        };
        if jbool(c, "builtin") {
            builtin.push(row);
        } else {
            custom.push(row);
        }
    }
    ui.set_builtin_cats(model(builtin));
    ui.set_custom_cats_empty(custom.is_empty());
    ui.set_custom_cats(model(custom));
}

fn update_rule_value_ui(ui: &AppWindow, ctx: &mut Ctx) {
    let kind = ui.get_rule_kind().to_string();
    let current = ui.get_rule_value_text().to_string();
    match kind.as_str() {
        "ignore" | "allow_bg" => {
            ui.set_rule_value_visible(false);
            ui.set_rule_value_is_input(false);
        }
        "category" => {
            let cats: Vec<String> = ctx
                .manage
                .as_ref()
                .and_then(|m| m.get("categories"))
                .and_then(|c| c.as_array())
                .map(|arr| arr.iter().map(|c| jstr(c, "name")).collect())
                .unwrap_or_default();
            let chosen = if cats.contains(&current) {
                current
            } else {
                cats.first().cloned().unwrap_or_default()
            };
            ui.set_rule_value_text(ss(&chosen));
            ui.set_rule_value_label(ss("分类"));
            ui.set_rule_value_visible(true);
            ui.set_rule_value_is_input(false);
            ui.set_rule_value_display(ss(&chosen));
        }
        "rename" => {
            ui.set_rule_value_label(ss("显示名"));
            ui.set_rule_value_visible(true);
            ui.set_rule_value_is_input(true);
            ui.set_rule_value_display(ss(""));
        }
        "merge" => {
            let apps: Vec<(String, String)> = ctx
                .manage
                .as_ref()
                .and_then(|m| m.get("apps"))
                .and_then(|a| a.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|a| (jstr(a, "app"), jstr(a, "name")))
                        .collect()
                })
                .unwrap_or_default();
            let found = apps.iter().find(|(a, _)| *a == current);
            let (text, display) = match found {
                Some((a, n)) => (a.clone(), format!("{} ({})", n, a)),
                None => (String::new(), "请选择目标应用…".to_string()),
            };
            ui.set_rule_value_text(ss(&text));
            ui.set_rule_value_label(ss("合并到"));
            ui.set_rule_value_visible(true);
            ui.set_rule_value_is_input(false);
            ui.set_rule_value_display(ss(display));
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// async completion
// ---------------------------------------------------------------------------

fn on_async_done(kind: AsyncKind, res: Result<Value, String>) {
    with_ctx(|ctx| match kind {
        AsyncKind::CheckUpdate => {
            match &res {
                Ok(v) => {
                    if let Some(u) = v.get("update") {
                        if let Some(s) = ctx.settings.as_mut() {
                            if let Some(obj) = s.as_object_mut() {
                                obj.insert("update".into(), u.clone());
                            }
                        }
                    }
                    if jbool(&res.clone().unwrap_or_else(|_| json!({})), "ok") {
                        let u = v.get("update").cloned().unwrap_or_else(|| json!({}));
                        if jbool(&u, "has_update") {
                            let latest = jstr(&u, "latest_version");
                            show_toast(ctx, format!("发现新版本 v{latest}"));
                        }
                    }
                }
                Err(e) => show_toast(ctx, format!("检查更新失败：{}", error_text(e))),
            }
            let _ = refresh_settings_inner(ctx, false);
        }
        AsyncKind::Migrate => {
            ctx.migrating = false;
            ctx.ui.set_migrating(false);
            match res {
                Ok(v) => {
                    if jbool(&v, "ok") {
                        let dir = jstr(&v, "data_dir");
                        if !dir.is_empty() {
                            paths::set_data_dir(Path::new(&dir));
                        }
                        show_toast(ctx, format!("数据目录已迁移到 {dir}"));
                        let _ = refresh_settings_inner(ctx, true);
                        let _ = refresh_limits_inner(ctx);
                        let _ = refresh_dashboard_inner(ctx);
                    } else {
                        let e = jstr(&v, "error");
                        let msg = if e.is_empty() {
                            "未知错误".to_string()
                        } else {
                            e
                        };
                        show_toast(ctx, format!("迁移失败：{msg}"));
                    }
                }
                Err(e) => {
                    show_toast(ctx, format!("迁移失败：{}", error_text(&e)));
                }
            }
        }
        AsyncKind::Restore => match res {
            Ok(_) => {
                show_toast(ctx, "已恢复备份");
                let _ = refresh_settings_inner(ctx, true);
                let _ = refresh_limits_inner(ctx);
                let _ = refresh_dashboard_inner(ctx);
            }
            Err(e) => show_toast(ctx, format!("恢复失败：{}", error_text(&e))),
        },
        AsyncKind::Backup => match res {
            Ok(v) => {
                let path = jstr(&v, "path");
                show_toast(ctx, format!("已备份到 {path}"));
            }
            Err(e) => show_toast(ctx, format!("备份失败：{}", error_text(&e))),
        },
        AsyncKind::Export => match res {
            Ok(v) => {
                let dir = jstr(&v, "dir");
                let summary = ji64(&v, "summary_rows");
                let sessions = ji64(&v, "session_rows");
                show_toast(
                    ctx,
                    format!("已导出 {summary} 条汇总、{sessions} 条会话到 {dir}"),
                );
            }
            Err(e) => show_toast(ctx, format!("导出失败：{}", error_text(&e))),
        },
        AsyncKind::Prune => match res {
            Ok(v) => {
                let text = counts_text(v.get("pruned").unwrap_or(&Value::Null));
                show_toast(ctx, format!("清理完成{text}"));
                let _ = refresh_dashboard_inner(ctx);
            }
            Err(e) => show_toast(ctx, format!("清理失败：{}", error_text(&e))),
        },
    });
}

// ---------------------------------------------------------------------------
// confirm dialog
// ---------------------------------------------------------------------------

fn set_dialog(
    ctx: &mut Ctx,
    title: &str,
    message: &str,
    ok: &str,
    cancel: &str,
    danger: bool,
    action: PendingConfirm,
) {
    ctx.pending_confirm = action;
    ctx.ui.set_dialog_title(ss(title));
    ctx.ui.set_dialog_message(ss(message));
    ctx.ui.set_dialog_ok(ss(ok));
    ctx.ui.set_dialog_cancel(ss(cancel));
    ctx.ui.set_dialog_danger(danger);
    ctx.ui.set_dialog_visible(true);
}

fn dialog_confirm() {
    with_ctx(|ctx| {
        ctx.ui.set_dialog_visible(false);
        let action = std::mem::replace(&mut ctx.pending_confirm, PendingConfirm::None);
        match action {
            PendingConfirm::None => {}
            PendingConfirm::Prune => {
                spawn_value(AsyncKind::Prune, || {
                    ipc::request_with_timeout(&Request::PruneNow, Duration::from_secs(60))
                });
            }
            PendingConfirm::DeleteCategory(id) => {
                match request_short(&Request::DeleteCategory { id }) {
                    Ok(_) => {
                        show_toast(ctx, "分类已删除");
                        if ctx.editing_cat_id == Some(id) {
                            ctx.editing_cat_id = None;
                            ctx.ui.set_cat_name_text(ss(""));
                            ctx.ui.set_cat_editing(false);
                        }
                        let _ = refresh_manage_inner(ctx);
                        let _ = refresh_dashboard_inner(ctx);
                    }
                    Err(e) => show_toast(ctx, format!("删除失败：{}", error_text(&e))),
                }
            }
            PendingConfirm::MigrateDir(target) => {
                ctx.migrating = true;
                ctx.ui.set_migrating(true);
                let t = target.to_string_lossy().to_string();
                spawn_value(AsyncKind::Migrate, move || {
                    ipc::request_with_timeout(
                        &Request::MigrateDataDir { target: t },
                        Duration::from_secs(190),
                    )
                });
            }
            PendingConfirm::RestoreData(path) => {
                let p = path.to_string_lossy().to_string();
                spawn_value(AsyncKind::Restore, move || {
                    let res = ipc::request_with_timeout(
                        &Request::RestoreData { path: p },
                        Duration::from_secs(30),
                    )?;
                    wait_for_daemon(Duration::from_secs(20));
                    Ok(res)
                });
            }
        }
    });
}

// ---------------------------------------------------------------------------
// callbacks
// ---------------------------------------------------------------------------

fn settings_toggle() {
    let opened = with_ctx(|ctx| {
        let next = !ctx.ui.get_settings_open();
        ctx.ui.set_settings_open(next);
        if next {
            ctx.update_dot_cleared = true;
            ctx.ui.set_update_dot_visible(false);
            ctx.ui.set_settings_section(ss("general"));
        }
        next
    });
    if opened {
        let _ = refresh_settings(false);
        let _ = refresh_manage();
        let _ = refresh_limits();
    } else {
        let _ = refresh_dashboard();
    }
}

fn back_to_panel() {
    with_ctx(|ctx| {
        ctx.ui.set_settings_open(false);
    });
    let _ = refresh_dashboard();
}

fn open_section(section: String) {
    with_ctx(|ctx| {
        ctx.ui.set_settings_section(ss(&section));
        if section == "about" {
            ctx.about_dot_cleared = true;
            ctx.ui.set_about_dot_visible(false);
        }
    });
    match section.as_str() {
        "limits" => {
            let _ = refresh_limits();
        }
        "apps" => {
            let _ = refresh_manage();
            with_ctx(|ctx| {
                let ui = ctx.ui.clone_strong();
                update_rule_value_ui(&ui, ctx);
            });
        }
        "data" | "about" | "general" | "capture" => {
            let _ = refresh_settings(false);
        }
        _ => {}
    }
}

fn set_range(range: String) {
    if range != "today" && range != "week" && range != "month" {
        return;
    }
    with_ctx(|ctx| {
        ctx.range = range;
        ctx.anchor = None;
        ctx.sel = None;
        ctx.detail = None;
    });
    let _ = refresh_dashboard();
}

fn prev_page() {
    let act = with_ctx(|ctx| {
        if let Some(d) = &ctx.data {
            if jbool(d, "can_prev") {
                let a = jstr(d, "prev_anchor");
                if !a.is_empty() {
                    ctx.anchor = Some(a);
                    ctx.sel = None;
                    return true;
                }
            }
        }
        false
    });
    if act {
        let _ = refresh_dashboard();
    }
}

fn next_page() {
    let act = with_ctx(|ctx| {
        if let Some(d) = &ctx.data {
            if jbool(d, "can_next") {
                let a = jstr(d, "next_anchor");
                ctx.anchor = if a.is_empty() { None } else { Some(a) };
                ctx.sel = None;
                return true;
            }
        }
        false
    });
    if act {
        let _ = refresh_dashboard();
    }
}

fn go_current() {
    with_ctx(|ctx| {
        ctx.anchor = None;
        ctx.sel = None;
    });
    let _ = refresh_dashboard();
}

fn bar_clicked(idx: i32) {
    let changed = with_ctx(|ctx| {
        let key = ctx
            .data
            .as_ref()
            .and_then(|d| d.get("buckets"))
            .and_then(|b| b.as_array())
            .and_then(|arr| arr.get(idx as usize))
            .filter(|b| !jbool(b, "future"))
            .map(|b| jstr(b, "key"));
        match key {
            Some(k) if !k.is_empty() => {
                if ctx.sel.as_deref() == Some(k.as_str()) {
                    ctx.sel = None;
                } else {
                    ctx.sel = Some(k);
                }
                true
            }
            _ => false,
        }
    });
    if changed {
        let _ = refresh_dashboard();
    }
}

fn bar_hovered(idx: i32) {
    with_ctx(|ctx| {
        let Some(d) = ctx.data.clone() else {
            return;
        };
        let range = jstr(&d, "range");
        let Some(b) = d
            .get("buckets")
            .and_then(|b| b.as_array())
            .and_then(|arr| arr.get(idx as usize))
            .cloned()
        else {
            return;
        };
        ctx.ui.set_tip_title(ss(bar_title(&b, &range)));
        ctx.ui.set_tip_fg(ss(fmt_dur(jf64(&b, "fg"))));
        ctx.ui
            .set_tip_opens(ss(format!("{} 次", ji64(&b, "opens"))));
        ctx.ui
            .set_tip_notif(ss(format!("{} 条", ji64(&b, "notif"))));
        ctx.ui.set_tip_future(jbool(&b, "future"));
        ctx.ui.set_hover_index(idx);
    });
}

fn bar_unhovered(idx: i32) {
    with_ctx(|ctx| {
        if ctx.ui.get_hover_index() == idx {
            ctx.ui.set_hover_index(-1);
        }
    });
}

fn app_clicked(app: String) {
    with_ctx(|ctx| {
        let ui = ctx.ui.clone_strong();
        if ctx.expanded.as_deref() == Some(app.as_str()) {
            ctx.expanded = None;
            ctx.detail = None;
            render_detail_empty(&ui, ctx);
        } else {
            ctx.expanded = Some(app.clone());
            ctx.detail = None;
            match load_detail_value(ctx, &app) {
                Ok(det) => {
                    ctx.detail = Some(det.clone());
                    render_detail(&ui, ctx, &det);
                }
                Err(_) => {
                    render_detail_empty(&ui, ctx);
                }
            }
        }
        if let Some(d) = ctx.data.clone() {
            render_apps(&ui, ctx, &d);
        }
    });
}

fn resume_clicked() {
    set_paused(false);
}

fn set_paused_requested(paused: bool) {
    set_paused(paused);
}

fn set_paused(paused: bool) {
    with_ctx(|ctx| match request_short(&Request::SetPaused { paused }) {
        Ok(_) => {
            let _ = refresh_settings_inner(ctx, false);
            let _ = refresh_dashboard_inner(ctx);
            show_toast(
                ctx,
                if paused {
                    "已暂停采集，休息时间不会计入"
                } else {
                    "已恢复采集"
                },
            );
        }
        Err(e) => show_toast(ctx, format!("操作失败：{}", error_text(&e))),
    });
}

fn autostart_toggled(enabled: bool) {
    with_ctx(
        |ctx| match request_short(&Request::SetAutostart { enabled }) {
            Ok(_) => {
                let _ = refresh_settings_inner(ctx, false);
                show_toast(
                    ctx,
                    if enabled {
                        "已开启开机自启（仅写入一个启动项）"
                    } else {
                        "已关闭开机自启"
                    },
                );
            }
            Err(e) => {
                show_toast(ctx, format!("操作失败：{}", error_text(&e)));
                let _ = refresh_settings_inner(ctx, false);
            }
        },
    );
}

fn title_capture_toggled(enabled: bool) {
    with_ctx(
        |ctx| match request_short(&Request::SetTitleCapture { enabled }) {
            Ok(_) => {
                let _ = refresh_settings_inner(ctx, false);
                show_toast(
                    ctx,
                    if enabled {
                        "已开启窗口标题采集（仅本地保存）"
                    } else {
                        "已关闭窗口标题采集"
                    },
                );
            }
            Err(e) => {
                show_toast(ctx, format!("操作失败：{}", error_text(&e)));
                let _ = refresh_settings_inner(ctx, false);
            }
        },
    );
}

fn notif_paused_toggled(paused: bool) {
    with_ctx(
        |ctx| match request_short(&Request::SetNotifPaused { paused }) {
            Ok(_) => {
                let _ = refresh_settings_inner(ctx, false);
                show_toast(
                    ctx,
                    if paused {
                        "已暂停通知采集"
                    } else {
                        "已恢复通知采集"
                    },
                );
            }
            Err(e) => {
                show_toast(ctx, format!("操作失败：{}", error_text(&e)));
                let _ = refresh_settings_inner(ctx, false);
            }
        },
    );
}

fn limits_toggled(enabled: bool) {
    with_ctx(
        |ctx| match request_short(&Request::SetLimitsEnabled { enabled }) {
            Ok(_) => {
                let _ = refresh_settings_inner(ctx, false);
                let _ = refresh_limits_inner(ctx);
                show_toast(
                    ctx,
                    if enabled {
                        "已开启每日应用限额"
                    } else {
                        "已关闭每日应用限额（配置保留）"
                    },
                );
            }
            Err(e) => {
                show_toast(ctx, format!("操作失败：{}", error_text(&e)));
                let _ = refresh_settings_inner(ctx, false);
            }
        },
    );
}

fn sedentary_toggled(enabled: bool) {
    with_ctx(|ctx| {
        let minutes = ctx
            .settings
            .as_ref()
            .map(|s| ji64(s, "sedentary_minutes"))
            .filter(|m| (15..=240).contains(m))
            .unwrap_or(60);
        match request_short(&Request::SetSedentary { enabled, minutes }) {
            Ok(_) => {
                let _ = refresh_settings_inner(ctx, false);
                show_toast(
                    ctx,
                    if enabled {
                        "已开启久坐提醒"
                    } else {
                        "已关闭久坐提醒"
                    },
                );
            }
            Err(e) => {
                show_toast(ctx, format!("操作失败：{}", error_text(&e)));
                let _ = refresh_settings_inner(ctx, false);
            }
        }
    });
}

fn update_check_toggled(enabled: bool) {
    with_ctx(
        |ctx| match request_short(&Request::SetUpdateCheck { enabled }) {
            Ok(_) => {
                let _ = refresh_settings_inner(ctx, false);
                show_toast(
                    ctx,
                    if enabled {
                        "已开启自动检查更新"
                    } else {
                        "已关闭自动检查更新"
                    },
                );
            }
            Err(e) => {
                show_toast(ctx, format!("操作失败：{}", error_text(&e)));
                let _ = refresh_settings_inner(ctx, false);
            }
        },
    );
}

fn save_sedentary() {
    with_ctx(|ctx| {
        let raw = ctx.ui.get_sedentary_minutes_text().trim().to_string();
        let Ok(minutes) = raw.parse::<i64>() else {
            ctx.ui
                .set_sedentary_error(ss("连续使用分钟数需为 15–240 的整数"));
            return;
        };
        if !(15..=240).contains(&minutes) {
            ctx.ui
                .set_sedentary_error(ss("连续使用分钟数需为 15–240 的整数"));
            return;
        }
        ctx.ui.set_sedentary_error(ss(""));
        let enabled = ctx.ui.get_sedentary_enabled();
        match request_short(&Request::SetSedentary { enabled, minutes }) {
            Ok(_) => {
                show_toast(ctx, "久坐提醒设置已保存");
                let _ = refresh_settings_inner(ctx, true);
            }
            Err(e) => {
                ctx.ui.set_sedentary_error(ss(error_text(&e)));
            }
        }
    });
}

fn save_retention() {
    with_ctx(|ctx| {
        let raw = ctx.ui.get_retention_text().trim().to_string();
        let Ok(days) = raw.parse::<f64>() else {
            show_toast(ctx, "保留天数需为 0（永久）或至少 30 天");
            return;
        };
        if !days.is_finite() || days < 0.0 || (days != 0.0 && days < 30.0) {
            show_toast(ctx, "保留天数需为 0（永久）或至少 30 天");
            return;
        }
        let days = days.round() as i64;
        match request_short(&Request::SetRetention { days }) {
            Ok(res) => {
                let text = counts_text(res.get("pruned").unwrap_or(&Value::Null));
                show_toast(ctx, format!("保留期已保存{text}"));
                let _ = refresh_settings_inner(ctx, false);
                let _ = refresh_dashboard_inner(ctx);
            }
            Err(e) => show_toast(ctx, format!("保存失败：{}", error_text(&e))),
        }
    });
}

fn open_theme_picker() {
    with_ctx(|ctx| {
        let opts = vec![
            PickerOption {
                value: ss("system"),
                label: ss("跟随系统"),
                sub: ss(""),
            },
            PickerOption {
                value: ss("light"),
                label: ss("浅色"),
                sub: ss(""),
            },
            PickerOption {
                value: ss("dark"),
                label: ss("深色"),
                sub: ss(""),
            },
        ];
        ctx.picker_context = "theme".to_string();
        ctx.ui.set_picker_title(ss("主题"));
        ctx.ui.set_picker_options(model(opts));
        ctx.ui.set_picker_visible(true);
    });
}

fn open_rule_kind_picker() {
    with_ctx(|ctx| {
        let opts = vec![
            PickerOption {
                value: ss("ignore"),
                label: ss("忽略应用（不显示、不统计）"),
                sub: ss(""),
            },
            PickerOption {
                value: ss("allow_bg"),
                label: ss("允许后台统计"),
                sub: ss(""),
            },
            PickerOption {
                value: ss("category"),
                label: ss("改分类"),
                sub: ss(""),
            },
            PickerOption {
                value: ss("rename"),
                label: ss("改名"),
                sub: ss(""),
            },
            PickerOption {
                value: ss("merge"),
                label: ss("合并到…"),
                sub: ss(""),
            },
        ];
        ctx.picker_context = "rule-kind".to_string();
        ctx.ui.set_picker_title(ss("规则类型"));
        ctx.ui.set_picker_options(model(opts));
        ctx.ui.set_picker_visible(true);
    });
}

fn open_rule_value_picker() {
    with_ctx(|ctx| {
        let kind = ctx.ui.get_rule_kind().to_string();
        let mut opts: Vec<PickerOption> = Vec::new();
        if let Some(m) = &ctx.manage {
            if kind == "category" {
                if let Some(arr) = m.get("categories").and_then(|c| c.as_array()) {
                    for c in arr {
                        opts.push(PickerOption {
                            value: ss(jstr(c, "name")),
                            label: ss(jstr(c, "name")),
                            sub: ss(if jbool(c, "builtin") { "内置" } else { "" }),
                        });
                    }
                }
            } else if kind == "merge" {
                if let Some(arr) = m.get("apps").and_then(|a| a.as_array()) {
                    for a in arr {
                        let app = jstr(a, "app");
                        let name = jstr(a, "name");
                        opts.push(PickerOption {
                            value: ss(&app),
                            label: ss(if name.is_empty() { app.clone() } else { name }),
                            sub: ss(&app),
                        });
                    }
                }
            }
        }
        ctx.picker_context = "rule-value".to_string();
        ctx.ui.set_picker_title(ss(if kind == "category" {
            "选择分类"
        } else {
            "选择目标应用"
        }));
        ctx.ui.set_picker_options(model(opts));
        ctx.ui.set_picker_visible(true);
    });
}

fn picker_close() {
    with_ctx(|ctx| ctx.ui.set_picker_visible(false));
}

fn picker_chosen(value: String) {
    let context = with_ctx(|ctx| {
        ctx.ui.set_picker_visible(false);
        ctx.picker_context.clone()
    });
    match context.as_str() {
        "theme" => set_theme(value),
        "rule-kind" => {
            with_ctx(|ctx| {
                let display = match value.as_str() {
                    "ignore" => "忽略应用（不显示、不统计）",
                    "allow_bg" => "允许后台统计",
                    "category" => "改分类",
                    "rename" => "改名",
                    "merge" => "合并到…",
                    _ => "忽略应用（不显示、不统计）",
                };
                ctx.ui.set_rule_kind(ss(&value));
                ctx.ui.set_rule_kind_display(ss(display));
                ctx.ui.set_rule_error(ss(""));
                ctx.ui.set_rule_value_text(ss(""));
                let ui = ctx.ui.clone_strong();
                update_rule_value_ui(&ui, ctx);
            });
        }
        "rule-value" => {
            with_ctx(|ctx| {
                let ui = ctx.ui.clone_strong();
                if ui.get_rule_kind() == "merge" {
                    ui.set_rule_value_text(ss(&value));
                    let name = ctx
                        .manage
                        .as_ref()
                        .and_then(|m| m.get("apps"))
                        .and_then(|a| a.as_array())
                        .and_then(|arr| arr.iter().find(|a| jstr(a, "app") == value).cloned())
                        .map(|a| jstr(&a, "name"))
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| value.clone());
                    ui.set_rule_value_display(ss(format!("{} ({})", name, value)));
                } else {
                    ui.set_rule_value_text(ss(&value));
                    ui.set_rule_value_display(ss(&value));
                }
            });
        }
        _ => {}
    }
}

fn set_theme(mode: String) {
    with_ctx(
        |ctx| match request_short(&Request::SetTheme { mode: mode.clone() }) {
            Ok(_) => {
                let dark = is_dark_for(&mode);
                apply_dark(ctx, dark, true);
                let display = match mode.as_str() {
                    "light" => "浅色",
                    "dark" => "深色",
                    _ => "跟随系统",
                };
                ctx.ui.set_theme_mode(ss(&mode));
                ctx.ui.set_theme_display(ss(display));
                if let Some(s) = ctx.settings.as_mut() {
                    if let Some(obj) = s.as_object_mut() {
                        obj.insert("theme".into(), json!(mode));
                    }
                }
                refresh_system_inner(ctx);
                let _ = refresh_dashboard_inner(ctx);
                show_toast(ctx, "主题已切换");
            }
            Err(e) => {
                show_toast(ctx, format!("切换主题失败：{}", error_text(&e)));
                let _ = refresh_settings_inner(ctx, false);
            }
        },
    );
}

fn limit_app_toggle() {
    with_ctx(|ctx| {
        let next = !ctx.ui.get_limit_combo_open();
        ctx.ui.set_limit_combo_open(next);
        if next {
            filter_limit_apps(ctx);
        }
    });
}

fn limit_app_clear() {
    with_ctx(|ctx| {
        ctx.ui.set_limit_app_text(ss(""));
        ctx.ui.set_limit_error(ss(""));
        ctx.ui.set_limit_combo_open(true);
        filter_limit_apps(ctx);
    });
}

fn limit_app_changed() {
    with_ctx(|ctx| {
        ctx.ui.set_limit_combo_open(true);
        filter_limit_apps(ctx);
    });
}

fn select_limit_app(app: String) {
    with_ctx(|ctx| {
        ctx.ui.set_limit_app_text(ss(&app));
        ctx.ui.set_limit_combo_open(false);
        ctx.ui.set_limit_error(ss(""));
    });
}

fn limit_edit(app: String) {
    with_ctx(|ctx| {
        let row = ctx
            .limits
            .as_ref()
            .and_then(|l| l.get("limits"))
            .and_then(|a| a.as_array())
            .and_then(|arr| arr.iter().find(|l| jstr(l, "app") == app).cloned());
        if let Some(row) = row {
            ctx.editing_limit_app = Some(app.clone());
            ctx.ui.set_limit_app_text(ss(&app));
            ctx.ui
                .set_limit_minutes_text(ss(ji64(&row, "daily_minutes").to_string()));
            ctx.ui.set_limit_editing(true);
            ctx.ui.set_limit_error(ss(""));
            ctx.ui.set_limit_combo_open(false);
        }
    });
}

fn cancel_limit_edit() {
    with_ctx(|ctx| {
        ctx.editing_limit_app = None;
        ctx.ui.set_limit_app_text(ss(""));
        ctx.ui.set_limit_minutes_text(ss(""));
        ctx.ui.set_limit_editing(false);
        ctx.ui.set_limit_error(ss(""));
        ctx.ui.set_limit_combo_open(false);
    });
}

fn limit_valid(app: &str) -> bool {
    let bytes = app.as_bytes();
    if !app.to_lowercase().ends_with(".exe") || bytes.len() < 5 {
        return false;
    }
    app.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
}

fn save_limit() {
    with_ctx(|ctx| {
        ctx.ui.set_limit_error(ss(""));
        let app = ctx.ui.get_limit_app_text().trim().to_lowercase();
        let raw = ctx.ui.get_limit_minutes_text().trim().to_string();
        if app.is_empty() || !limit_valid(&app) {
            ctx.ui
                .set_limit_error(ss("请输入应用 exe 名，例如 chrome.exe"));
            return;
        }
        let Ok(minutes) = raw.parse::<i64>() else {
            ctx.ui.set_limit_error(ss("每日分钟数需为 1–1440 的整数"));
            return;
        };
        if !(1..=1440).contains(&minutes) {
            ctx.ui.set_limit_error(ss("每日分钟数需为 1–1440 的整数"));
            return;
        }
        let editing = ctx.editing_limit_app.clone();
        let res = (|| -> Result<(), String> {
            if let Some(ed) = &editing {
                if ed != &app {
                    request_short(&Request::DeleteAppLimit { app: ed.clone() })?;
                }
            }
            request_short(&Request::SaveAppLimit {
                app: app.clone(),
                daily_minutes: minutes,
            })?;
            Ok(())
        })();
        match res {
            Ok(_) => {
                show_toast(
                    ctx,
                    if editing.is_some() {
                        "限额已更新"
                    } else {
                        "已添加每日应用限额"
                    },
                );
                ctx.editing_limit_app = None;
                ctx.ui.set_limit_app_text(ss(""));
                ctx.ui.set_limit_minutes_text(ss(""));
                ctx.ui.set_limit_editing(false);
                ctx.ui.set_limit_combo_open(false);
                let _ = refresh_limits_inner(ctx);
                let _ = refresh_dashboard_inner(ctx);
            }
            Err(e) => {
                ctx.ui.set_limit_error(ss(error_text(&e)));
            }
        }
    });
}

fn limit_delete(app: String) {
    with_ctx(
        |ctx| match request_short(&Request::DeleteAppLimit { app: app.clone() }) {
            Ok(_) => {
                if ctx.editing_limit_app.as_deref() == Some(app.as_str()) {
                    ctx.editing_limit_app = None;
                    ctx.ui.set_limit_app_text(ss(""));
                    ctx.ui.set_limit_minutes_text(ss(""));
                    ctx.ui.set_limit_editing(false);
                }
                show_toast(ctx, "限额已删除");
                let _ = refresh_limits_inner(ctx);
                let _ = refresh_dashboard_inner(ctx);
            }
            Err(e) => show_toast(ctx, format!("删除失败：{}", error_text(&e))),
        },
    );
}

fn apps_tab_set(tab: String) {
    with_ctx(|ctx| {
        let t = if tab == "categories" {
            "categories"
        } else {
            "rules"
        };
        ctx.ui.set_apps_tab(ss(t));
    });
    let _ = refresh_manage();
    with_ctx(|ctx| {
        let ui = ctx.ui.clone_strong();
        update_rule_value_ui(&ui, ctx);
    });
}

fn save_rule() {
    with_ctx(|ctx| {
        ctx.ui.set_rule_error(ss(""));
        let kind = ctx.ui.get_rule_kind().to_string();
        let pattern = ctx.ui.get_rule_pattern_text().trim().to_string();
        if pattern.is_empty() {
            ctx.ui
                .set_rule_error(ss("请输入应用 exe 名，例如 chrome.exe"));
            return;
        }
        let value = match kind.as_str() {
            "category" | "merge" => ctx.ui.get_rule_value_text().trim().to_string(),
            "rename" => ctx.ui.get_rule_value_text().trim().to_string(),
            _ => String::new(),
        };
        if matches!(kind.as_str(), "category" | "merge" | "rename") && value.is_empty() {
            ctx.ui.set_rule_error(ss("请填写或选择规则的值"));
            return;
        }
        let value_opt = if value.is_empty() {
            None
        } else {
            Some(value.clone())
        };
        match request_short(&Request::SaveRule {
            kind: kind.clone(),
            pattern: pattern.clone(),
            value: value_opt,
        }) {
            Ok(_) => {
                show_toast(ctx, "规则已保存，立即生效");
                ctx.ui.set_rule_pattern_text(ss(""));
                if kind == "rename" {
                    ctx.ui.set_rule_value_text(ss(""));
                }
                let _ = refresh_manage_inner(ctx);
                let _ = refresh_dashboard_inner(ctx);
                let ui = ctx.ui.clone_strong();
                update_rule_value_ui(&ui, ctx);
            }
            Err(e) => ctx.ui.set_rule_error(ss(error_text(&e))),
        }
    });
}

fn rule_delete(id: i32) {
    with_ctx(
        |ctx| match request_short(&Request::DeleteRule { id: id as i64 }) {
            Ok(_) => {
                show_toast(ctx, "规则已移除，立即生效");
                let _ = refresh_manage_inner(ctx);
                let _ = refresh_dashboard_inner(ctx);
            }
            Err(e) => show_toast(ctx, format!("删除失败：{}", error_text(&e))),
        },
    );
}

fn cat_save() {
    with_ctx(|ctx| {
        ctx.ui.set_cat_error(ss(""));
        let name = ctx.ui.get_cat_name_text().trim().to_string();
        if name.is_empty() {
            ctx.ui.set_cat_error(ss("请输入分类名称"));
            return;
        }
        let color = safe_color(&ctx.ui.get_cat_color_hex());
        let id = ctx.editing_cat_id;
        match request_short(&Request::SaveCategory {
            id,
            name: name.clone(),
            color: color.clone(),
        }) {
            Ok(_) => {
                show_toast(
                    ctx,
                    if id.is_some() {
                        "分类已更新"
                    } else {
                        "分类已添加"
                    },
                );
                ctx.editing_cat_id = None;
                ctx.ui.set_cat_name_text(ss(""));
                ctx.ui.set_cat_editing(false);
                let _ = refresh_manage_inner(ctx);
                let _ = refresh_dashboard_inner(ctx);
            }
            Err(e) => ctx.ui.set_cat_error(ss(error_text(&e))),
        }
    });
}

fn cat_edit(id: i32) {
    with_ctx(|ctx| {
        let cat = ctx
            .manage
            .as_ref()
            .and_then(|m| m.get("categories"))
            .and_then(|c| c.as_array())
            .and_then(|arr| arr.iter().find(|c| ji64(c, "id") == id as i64).cloned());
        if let Some(c) = cat {
            let hex = safe_color(&jstr(&c, "color"));
            ctx.editing_cat_id = Some(id as i64);
            ctx.ui.set_cat_name_text(ss(jstr(&c, "name")));
            ctx.ui.set_cat_color_hex(ss(&hex));
            ctx.ui.set_cat_color(parse_color(&hex));
            ctx.ui.set_cat_editing(true);
            ctx.ui.set_cat_error(ss(""));
        }
    });
}

fn cat_cancel() {
    with_ctx(|ctx| {
        ctx.editing_cat_id = None;
        ctx.ui.set_cat_name_text(ss(""));
        ctx.ui.set_cat_editing(false);
        ctx.ui.set_cat_error(ss(""));
    });
}

fn cat_delete(id: i32) {
    with_ctx(|ctx| {
        let name = ctx
            .manage
            .as_ref()
            .and_then(|m| m.get("categories"))
            .and_then(|c| c.as_array())
            .and_then(|arr| arr.iter().find(|c| ji64(c, "id") == id as i64))
            .map(|c| jstr(c, "name"))
            .unwrap_or_default();
        let msg = format!("删除分类「{name}」会同时删除引用它的分类规则，是否继续？");
        set_dialog(
            ctx,
            "删除分类",
            &msg,
            "确定",
            "取消",
            true,
            PendingConfirm::DeleteCategory(id as i64),
        );
    });
}

fn cat_color_picked(hex: String) {
    with_ctx(|ctx| {
        let h = safe_color(&hex);
        ctx.ui.set_cat_color_hex(ss(&h));
        ctx.ui.set_cat_color(parse_color(&h));
    });
}

fn prune_clicked() {
    with_ctx(|ctx| {
        set_dialog(
            ctx,
            "立即清理",
            "将按当前保留期立即删除旧数据，且不可恢复（导出与备份文件不受影响）。是否继续？",
            "确定",
            "取消",
            true,
            PendingConfirm::Prune,
        );
    });
}

fn export_clicked() {
    let Some(dir) = crate::dialog::pick_folder("选择导出目录") else {
        return;
    };
    spawn_value(AsyncKind::Export, move || {
        ipc::request_with_timeout(&Request::Flush, Duration::from_secs(15))?;
        let conn = screentime_core::db::open_readonly().map_err(|e| e.to_string())?;
        let res = screentime_core::export::export_to_dir(&conn, &dir)?;
        Ok(json!({
            "dir": res.dir.to_string_lossy(),
            "summary_rows": res.summary_rows,
            "session_rows": res.session_rows,
        }))
    });
}

fn backup_clicked() {
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let name = format!("screentime-backup-{stamp}.db");
    let Some(path) = crate::dialog::save_file("备份数据", &name) else {
        return;
    };
    let p = path.to_string_lossy().to_string();
    spawn_value(AsyncKind::Backup, move || {
        ipc::request_with_timeout(&Request::BackupData { path: p }, Duration::from_secs(120))
    });
}

fn restore_clicked() {
    let Some(path) = crate::dialog::pick_file("选择要恢复的备份文件") else {
        return;
    };
    if let Err(e) = screentime_core::db::validate_backup(&path) {
        with_ctx(|ctx| show_toast(ctx, format!("恢复失败：{e}")));
        return;
    }
    with_ctx(|ctx| {
        set_dialog(
            ctx,
            "恢复备份",
            "恢复备份会覆盖当前全部数据（将先自动备份当前数据），并重启应用。是否继续？",
            "恢复并重启",
            "取消",
            true,
            PendingConfirm::RestoreData(path),
        );
    });
}

fn change_data_dir() {
    let Some(dir) = crate::dialog::pick_folder("选择新的数据目录") else {
        return;
    };
    let msg = format!(
        "确定将数据目录迁移到：\n{}\n\n迁移期间将暂停写入，无需重启应用。是否继续？",
        dir.display()
    );
    with_ctx(|ctx| {
        set_dialog(
            ctx,
            "更改数据目录",
            &msg,
            "开始迁移",
            "取消",
            false,
            PendingConfirm::MigrateDir(dir),
        );
    });
}

fn reset_data_dir() {
    let target = paths::default_data_dir();
    let msg = format!(
        "确定将数据目录恢复为默认目录：\n{}\n\n迁移期间将暂停写入，无需重启应用。是否继续？",
        target.display()
    );
    with_ctx(|ctx| {
        set_dialog(
            ctx,
            "恢复默认目录",
            &msg,
            "开始迁移",
            "取消",
            false,
            PendingConfirm::MigrateDir(target),
        );
    });
}

fn open_data_dir() {
    let dir = paths::data_dir();
    if std::process::Command::new("explorer")
        .arg(dir)
        .spawn()
        .is_err()
    {
        with_ctx(|ctx| show_toast(ctx, "无法打开目录"));
    }
}

fn check_update() {
    with_ctx(|ctx| {
        if ctx.ui.get_update_checking() {
            return;
        }
        ctx.ui.set_update_checking(true);
        ctx.ui.set_update_status(ss("正在检查更新…"));
        ctx.ui.set_update_status_tone(0);
    });
    spawn_value(AsyncKind::CheckUpdate, || {
        ipc::request_with_timeout(&Request::CheckUpdate, Duration::from_secs(30))
    });
}

fn open_release() {
    let url = with_ctx(|ctx| {
        ctx.settings
            .as_ref()
            .map(|s| {
                let u = s.get("update").cloned().unwrap_or_else(|| json!({}));
                let r = jstr(&u, "release_url");
                if r.is_empty() {
                    update::RELEASE_URL_FALLBACK.to_string()
                } else {
                    r
                }
            })
            .unwrap_or_else(|| update::RELEASE_URL_FALLBACK.to_string())
    });
    screentime_core::notify::open_url(&url);
    with_ctx(|ctx| show_toast(ctx, "正在用系统默认浏览器打开 Release 页面"));
}

fn open_project() {
    screentime_core::notify::open_url(update::PROJECT_URL);
    with_ctx(|ctx| show_toast(ctx, "正在用系统默认浏览器打开 GitHub 项目主页"));
}

// ---------------------------------------------------------------------------
// timers, initial load, snapshot
// ---------------------------------------------------------------------------

fn sys_tick() {
    with_ctx(|ctx| {
        if !ctx.ui.window().is_visible() {
            return;
        }
        let dark = ctx.dark;
        let _ = host::apply_window_theme(dark);
        if let Ok(sys) = ipc::request_with_timeout(&Request::System, Duration::from_millis(400)) {
            ctx.sys = sys;
            render_system_from_cache(ctx);
        }
    });
}

fn dash_tick() {
    with_ctx(|ctx| {
        if !ctx.ui.window().is_visible() {
            return;
        }
        let _ = refresh_dashboard_inner(ctx);
    });
}

fn settings_tick() {
    with_ctx(|ctx| {
        if !ctx.ui.window().is_visible() {
            return;
        }
        let _ = refresh_settings_inner(ctx, false);
        if ctx.ui.get_settings_open() {
            let section = ctx.ui.get_settings_section().to_string();
            if section == "limits" {
                let _ = refresh_limits_inner(ctx);
            } else if section == "apps" {
                let _ = refresh_manage_inner(ctx);
            }
        }
    });
}

pub fn initial_load(result: Result<(), String>) {
    with_ctx(|ctx| {
        if let Err(e) = result {
            ctx.loading = false;
            ctx.ui.set_loading(false);
            ctx.ui
                .set_status_line(ss(format!("后台服务不可用：{}", error_text(&e))));
        }
        let _ = refresh_settings_inner(ctx, true);
        let _ = refresh_dashboard_inner(ctx);
        refresh_system_inner(ctx);
        if ctx.ui.get_settings_open() {
            let section = ctx.ui.get_settings_section().to_string();
            if section == "limits" {
                let _ = refresh_limits_inner(ctx);
            } else if section == "apps" {
                let _ = refresh_manage_inner(ctx);
            }
        }
        start_timers(ctx);
        maybe_snapshot(ctx);
    });
}

fn start_timers(ctx: &mut Ctx) {
    let t1 = slint::Timer::default();
    t1.start(slint::TimerMode::Repeated, Duration::from_secs(2), sys_tick);
    ctx.sys_timer = Some(t1);
    let t2 = slint::Timer::default();
    t2.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(5),
        dash_tick,
    );
    ctx.dash_timer = Some(t2);
    let t3 = slint::Timer::default();
    t3.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(30),
        settings_tick,
    );
    ctx.settings_timer = Some(t3);
}

fn maybe_snapshot(ctx: &mut Ctx) {
    let Some(path) = ctx.snapshot_path.clone() else {
        return;
    };
    let view = ctx.snapshot_view.clone();
    if let Some(v) = view.clone() {
        if let Some(sec) = v.strip_prefix("settings:") {
            ctx.ui.set_settings_open(true);
            ctx.ui.set_settings_section(ss(sec));
            if sec == "limits" {
                let _ = refresh_limits_inner(ctx);
            } else if sec == "apps" {
                let _ = refresh_manage_inner(ctx);
            }
        } else if v == "settings" {
            ctx.ui.set_settings_open(true);
        }
    }
    slint::Timer::single_shot(Duration::from_millis(1600), move || {
        with_ctx(|ctx| {
            let _ = host::apply_window_theme(ctx.dark);
            match ctx.ui.window().take_snapshot() {
                Ok(buf) => {
                    let (w, h) = (buf.width(), buf.height());
                    if let Some(img) = image::RgbaImage::from_raw(w, h, buf.as_bytes().to_vec()) {
                        if let Err(e) = img.save(&path) {
                            paths::log(&format!("snapshot save failed: {e}"));
                        } else {
                            paths::log(&format!("snapshot saved: {}", path.display()));
                        }
                    }
                }
                Err(e) => paths::log(&format!("snapshot failed: {e}")),
            }
            std::process::exit(0);
        });
    });
}

pub fn kickoff() {
    // Snapshot view selection is applied before loading so data is ready.
    with_ctx(|ctx| {
        if let Some(v) = ctx.snapshot_view.clone() {
            if let Some(sec) = v.strip_prefix("settings:") {
                ctx.ui.set_settings_open(true);
                ctx.ui.set_settings_section(ss(sec));
            } else if v == "settings" {
                ctx.ui.set_settings_open(true);
            }
        }
    });
    std::thread::spawn(|| {
        let res = ensure_daemon(Duration::from_secs(8));
        let _ = slint::invoke_from_event_loop(move || {
            initial_load(res);
        });
    });
}

// ---------------------------------------------------------------------------
// init
// ---------------------------------------------------------------------------

pub fn init(ui: &AppWindow, snapshot_path: Option<PathBuf>, snapshot_view: Option<String>) {
    let ctx = Ctx {
        ui: ui.clone_strong(),
        icons: Arc::new(IconCache::new()),
        icon_images: HashMap::new(),
        icon_tries: HashMap::new(),
        icons_inflight: false,
        range: "today".to_string(),
        anchor: None,
        sel: None,
        last_page_key: None,
        data: None,
        settings: None,
        sys: json!({ "available": false }),
        expanded: None,
        detail: None,
        manage: None,
        limits: None,
        limit_apps: Vec::new(),
        editing_cat_id: None,
        editing_limit_app: None,
        picker_context: String::new(),
        pending_confirm: PendingConfirm::None,
        migrating: false,
        update_dot_cleared: false,
        about_dot_cleared: false,
        loading: true,
        dark: false,
        toast_gen: Arc::new(AtomicU64::new(0)),
        snapshot_path,
        snapshot_view,
        sys_timer: None,
        dash_timer: None,
        settings_timer: None,
    };
    CTX.with(|cell| {
        *cell.borrow_mut() = Some(ctx);
    });

    ui.on_settings_toggle(settings_toggle);
    ui.on_back_to_panel(back_to_panel);
    ui.on_open_section(|s| open_section(s.to_string()));
    ui.on_set_range(|r| set_range(r.to_string()));
    ui.on_prev_page(prev_page);
    ui.on_next_page(next_page);
    ui.on_go_current(go_current);
    ui.on_bar_clicked(bar_clicked);
    ui.on_bar_hovered(bar_hovered);
    ui.on_bar_unhovered(bar_unhovered);
    ui.on_app_clicked(|a| app_clicked(a.to_string()));
    ui.on_resume_clicked(resume_clicked);
    ui.on_set_paused_requested(set_paused_requested);
    ui.on_autostart_toggled(autostart_toggled);
    ui.on_title_capture_toggled(title_capture_toggled);
    ui.on_notif_paused_toggled(notif_paused_toggled);
    ui.on_limits_toggled(limits_toggled);
    ui.on_sedentary_toggled(sedentary_toggled);
    ui.on_update_check_toggled(update_check_toggled);
    ui.on_save_sedentary(save_sedentary);
    ui.on_save_retention(save_retention);
    ui.on_open_theme_picker(open_theme_picker);
    ui.on_open_rule_kind_picker(open_rule_kind_picker);
    ui.on_open_rule_value_picker(open_rule_value_picker);
    ui.on_picker_chosen(|v| picker_chosen(v.to_string()));
    ui.on_picker_close(picker_close);
    ui.on_save_limit(save_limit);
    ui.on_cancel_limit_edit(cancel_limit_edit);
    ui.on_limit_edit(|a| limit_edit(a.to_string()));
    ui.on_limit_delete(|a| limit_delete(a.to_string()));
    ui.on_limit_app_toggle(limit_app_toggle);
    ui.on_limit_app_clear(limit_app_clear);
    ui.on_limit_app_changed(limit_app_changed);
    ui.on_select_limit_app(|a| select_limit_app(a.to_string()));
    ui.on_export_clicked(export_clicked);
    ui.on_backup_clicked(backup_clicked);
    ui.on_restore_clicked(restore_clicked);
    ui.on_change_data_dir(change_data_dir);
    ui.on_reset_data_dir(reset_data_dir);
    ui.on_open_data_dir(open_data_dir);
    ui.on_prune_clicked(prune_clicked);
    ui.on_apps_tab_set(|t| apps_tab_set(t.to_string()));
    ui.on_save_rule(save_rule);
    ui.on_rule_delete(rule_delete);
    ui.on_cat_save(cat_save);
    ui.on_cat_edit(cat_edit);
    ui.on_cat_delete(cat_delete);
    ui.on_cat_cancel(cat_cancel);
    ui.on_cat_color_picked(|h| cat_color_picked(h.to_string()));
    ui.on_check_update(check_update);
    ui.on_open_release(open_release);
    ui.on_open_project(open_project);
    ui.on_dialog_confirm(dialog_confirm);
    ui.on_dialog_cancel_clicked(|| {
        with_ctx(|ctx| {
            ctx.pending_confirm = PendingConfirm::None;
            ctx.ui.set_dialog_visible(false);
        });
    });
}
