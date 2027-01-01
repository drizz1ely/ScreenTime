use crate::db::{self, SessionRow};
use crate::limits::{LimitTracker, SedentaryTimer};
use crate::paths;
use crate::state::Shared;
use crate::win::{self, CaptureEvent};
use crate::writer::Batch;
use chrono::Local;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;

pub fn spawn(shared: Arc<Shared>) {
    std::thread::spawn(move || run(shared));
}

const EXCLUDED: &[&str] = &[
    "explorer.exe",
    "dwm.exe",
    "sihost.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "searchapp.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "lockapp.exe",
    "logonui.exe",
    "csrss.exe",
    "winlogon.exe",
    "services.exe",
    "svchost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "securityhealthsystray.exe",
    "screentime.exe",
    "screentimedaemon.exe",
    "msedgewebview2.exe",
    "openconsole.exe",
];

fn is_excluded(app: &str) -> bool {
    EXCLUDED.iter().any(|e| e.eq_ignore_ascii_case(app))
}

struct Acc {
    day: String,
    usage: HashMap<(String, String), (f64, f64, i64)>,
    active: HashMap<String, f64>,
    paths: HashMap<String, String>,
    today_apps: HashSet<String>,
}

impl Acc {
    fn new(day: String) -> Self {
        Acc {
            day,
            usage: HashMap::new(),
            active: HashMap::new(),
            paths: HashMap::new(),
            today_apps: HashSet::new(),
        }
    }
}

struct CurrentSession {
    app: String,
    title: Option<String>,
    started_at: i64,
    fg_secs: f64,
}

fn add(acc: &mut Acc, ts: &str, app: &str, fg: f64, bg: f64, opens: i64) {
    let e = acc
        .usage
        .entry((ts.to_string(), app.to_string()))
        .or_insert((0.0, 0.0, 0));
    e.0 += fg;
    e.1 += bg;
    e.2 += opens;
}

fn close_current(current: &mut Option<CurrentSession>, pending: &mut Vec<SessionRow>, now_ms: i64) {
    if let Some(s) = current.take() {
        pending.push(SessionRow {
            app: s.app,
            title: s.title,
            started_at: s.started_at,
            ended_at: Some(now_ms),
            fg_secs: s.fg_secs,
            source: "win".to_string(),
        });
    }
}

fn flush(
    shared: &Arc<Shared>,
    acc: &mut Acc,
    pending_sessions: &mut Vec<SessionRow>,
    current: &Option<CurrentSession>,
    heartbeat_ts: i64,
) {
    let mut sessions = std::mem::take(pending_sessions);
    if let Some(s) = current {
        sessions.push(SessionRow {
            app: s.app.clone(),
            title: s.title.clone(),
            started_at: s.started_at,
            ended_at: None,
            fg_secs: s.fg_secs,
            source: "win".to_string(),
        });
    }
    if acc.usage.is_empty()
        && acc.active.is_empty()
        && acc.paths.is_empty()
        && sessions.is_empty()
        && heartbeat_ts == 0
    {
        return;
    }
    let batch = Batch {
        usage: std::mem::take(&mut acc.usage)
            .into_iter()
            .map(|((ts, app), (fg, bg, opens))| (ts, app, fg, bg, opens))
            .collect(),
        active: std::mem::take(&mut acc.active).into_iter().collect(),
        paths: std::mem::take(&mut acc.paths).into_iter().collect(),
        sessions,
        heartbeat: if heartbeat_ts > 0 {
            Some(heartbeat_ts)
        } else {
            None
        },
    };
    shared.writer.send_batch(batch);
}

fn resolve_app(
    pid: u32,
    hwnd: HWND,
    cache: &mut HashMap<u32, (String, Option<String>, Instant)>,
) -> Option<String> {
    if let Some((name, _, at)) = cache.get(&pid) {
        if at.elapsed() < Duration::from_secs(15) {
            return Some(name.clone());
        }
    }
    let name = win::process_exe_name(pid)?;
    if name == "applicationframehost.exe" {
        if let Some(child) = win::uwp_child_pid(hwnd) {
            if let Some(child_name) = win::process_exe_name(child) {
                if child_name != name {
                    let path = win::process_exe_path(child);
                    cache.insert(pid, (child_name.clone(), path, Instant::now()));
                    return Some(child_name);
                }
            }
        }
    }
    let path = win::process_exe_path(pid);
    cache.insert(pid, (name.clone(), path, Instant::now()));
    Some(name)
}

fn load_today_apps(shared: &Arc<Shared>, day: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(conn) = db::open_readonly() {
        if let Ok(mut stmt) = conn.prepare("SELECT DISTINCT app FROM usage_minute WHERE day=?1") {
            if let Ok(rows) = stmt.query_map(rusqlite::params![day], |r| r.get::<_, String>(0)) {
                for row in rows.flatten() {
                    set.insert(row);
                }
            }
        }
    }
    let _ = shared;
    set
}

fn run(shared: Arc<Shared>) {
    paths::log("collector started");
    let start_day = Local::now().format("%Y-%m-%d").to_string();
    let mut acc = Acc::new(start_day.clone());
    for app in load_today_apps(&shared, &start_day) {
        acc.today_apps.insert(app);
    }
    let (tx, rx) = std::sync::mpsc::channel::<CaptureEvent>();
    win::spawn_capture_hooks(tx);
    shared
        .collector_beat
        .store(Local::now().timestamp(), Ordering::Relaxed);

    let initial_rules = shared
        .rules
        .read()
        .ok()
        .map(|r| r.clone())
        .unwrap_or_default();
    let mut limit_tracker = db::open_readonly()
        .ok()
        .map(|c| LimitTracker::load(&c, &initial_rules, &start_day))
        .unwrap_or_else(|| LimitTracker::from_parts(false, HashMap::new(), HashMap::new()));
    let mut sedentary = SedentaryTimer::new(
        shared.sedentary_enabled.load(Ordering::Relaxed),
        shared.sedentary_minutes.load(Ordering::Relaxed),
    );

    let mut cache: HashMap<u32, (String, Option<String>, Instant)> = HashMap::new();
    let mut bg_names: HashSet<String> = HashSet::new();
    let mut bg_paths: HashMap<String, String> = HashMap::new();
    let mut last_fg: Option<String> = None;
    let mut current: Option<CurrentSession> = None;
    let mut pending_sessions: Vec<SessionRow> = Vec::new();
    let mut locked = false;
    let mut last_flush = Instant::now();
    let mut last_tick = Instant::now();
    let mut last_bg_scan = Instant::now() - Duration::from_secs(10);
    let mut last_sys_sample = Instant::now() - Duration::from_secs(10);
    let mut last_cache_clean = Instant::now();
    let mut last_wall_ms = Local::now().timestamp_millis();
    let mut today_frac = 0.0f64;
    let own = win::own_pid();

    loop {
        let wait = Duration::from_millis(1000).saturating_sub(last_tick.elapsed());
        let ev = rx.recv_timeout(wait);
        match ev {
            Ok(CaptureEvent::Lock) | Ok(CaptureEvent::Suspend) => {
                close_current(&mut current, &mut pending_sessions, last_wall_ms);
                flush(
                    &shared,
                    &mut acc,
                    &mut pending_sessions,
                    &current,
                    Local::now().timestamp(),
                );
                locked = true;
                sedentary.reset();
                last_fg = None;
                last_tick = Instant::now();
                last_wall_ms = Local::now().timestamp_millis();
                continue;
            }
            Ok(CaptureEvent::Unlock) | Ok(CaptureEvent::Resume) => {
                locked = false;
                sedentary.reset();
                last_fg = None;
                last_tick = Instant::now();
                last_wall_ms = Local::now().timestamp_millis();
                continue;
            }
            Ok(CaptureEvent::Foreground) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(wait);
            }
        }

        let mono_elapsed = last_tick.elapsed();
        let wall_ms = Local::now().timestamp_millis();
        let wall_delta = wall_ms - last_wall_ms;
        let mono_ms = mono_elapsed.as_millis() as i64;
        if (wall_delta - mono_ms).abs() > 5000 {
            paths::log(&format!(
                "clock jump detected: old_ms={} new_ms={} delta_ms={}",
                last_wall_ms, wall_ms, wall_delta
            ));
            close_current(&mut current, &mut pending_sessions, last_wall_ms);
            flush(
                &shared,
                &mut acc,
                &mut pending_sessions,
                &current,
                wall_ms / 1000,
            );
            let new_day = Local::now().format("%Y-%m-%d").to_string();
            let old_day = acc.day.clone();
            acc = Acc::new(new_day.clone());
            if new_day != old_day {
                today_frac = 0.0;
                shared.today_secs.store(0, Ordering::Relaxed);
                if let Ok(conn) = db::open_readonly() {
                    let rules = shared
                        .rules
                        .read()
                        .ok()
                        .map(|r| r.clone())
                        .unwrap_or_default();
                    limit_tracker = LimitTracker::load(&conn, &rules, &new_day);
                }
            }
            for app in load_today_apps(&shared, &new_day) {
                acc.today_apps.insert(app);
            }
            cache.clear();
            last_fg = None;
            last_tick = Instant::now();
            last_wall_ms = wall_ms;
            continue;
        }
        last_wall_ms = wall_ms;

        let dt = if mono_elapsed.as_secs_f64() > 10.0 {
            1.0
        } else {
            mono_elapsed.as_secs_f64().clamp(0.0, 3.0)
        };
        last_tick = Instant::now();

        let now = Local::now();
        let ts = now.format("%Y-%m-%d %H:%M").to_string();
        let day = now.format("%Y-%m-%d").to_string();
        shared
            .collector_beat
            .store(now.timestamp(), Ordering::Relaxed);

        if day != acc.day {
            close_current(&mut current, &mut pending_sessions, wall_ms);
            flush(
                &shared,
                &mut acc,
                &mut pending_sessions,
                &current,
                now.timestamp(),
            );
            acc = Acc::new(day.clone());
            cache.clear();
            last_fg = None;
            today_frac = 0.0;
            shared.today_secs.store(0, Ordering::Relaxed);
            for app in load_today_apps(&shared, &day) {
                acc.today_apps.insert(app);
            }
            if let Ok(conn) = db::open_readonly() {
                let rules = shared
                    .rules
                    .read()
                    .ok()
                    .map(|r| r.clone())
                    .unwrap_or_default();
                limit_tracker = LimitTracker::load(&conn, &rules, &day);
            }
        }

        if shared.limits_dirty.swap(false, Ordering::Relaxed) {
            flush(
                &shared,
                &mut acc,
                &mut pending_sessions,
                &current,
                Local::now().timestamp(),
            );
            let _ = shared.writer.flush();
            if let Ok(conn) = db::open_readonly() {
                let rules = shared
                    .rules
                    .read()
                    .ok()
                    .map(|r| r.clone())
                    .unwrap_or_default();
                limit_tracker = LimitTracker::load(&conn, &rules, &day);
            }
        }

        let sed_enabled = shared.sedentary_enabled.load(Ordering::Relaxed);
        let sed_minutes = shared.sedentary_minutes.load(Ordering::Relaxed);
        if shared.sedentary_reset.swap(false, Ordering::Relaxed) {
            sedentary.reset();
        }
        sedentary.configure(sed_enabled, sed_minutes);

        let paused = shared.paused.load(Ordering::Relaxed);
        let active = !paused && !locked && win::idle_ms() < 300_000;

        if sedentary.tick(active, dt) {
            let mins = sedentary.minutes;
            crate::notify::send(
                &shared,
                "久坐提醒",
                &format!("您已连续使用电脑约 {mins} 分钟，建议起身活动一下。"),
            );
        }

        let mut fg_app: Option<String> = None;
        let mut fg_hwnd: Option<HWND> = None;
        if active {
            if let Some(hwnd) = win::foreground_window() {
                let pid = win::window_pid(hwnd);
                if pid != 0 && pid != own {
                    if let Some(app) = resolve_app(pid, hwnd, &mut cache) {
                        if !is_excluded(&app) {
                            if let Some((_, Some(p), _)) = cache.get(&pid) {
                                acc.paths.insert(app.clone(), p.clone());
                            }
                            fg_app = Some(app);
                            fg_hwnd = Some(hwnd);
                        }
                    }
                }
            }
        }

        if active {
            *acc.active.entry(ts.clone()).or_insert(0.0) += dt;
        }

        if let Some(app) = &fg_app {
            let opens = if last_fg.as_deref() != Some(app.as_str()) {
                1
            } else {
                0
            };
            let title = if shared.title_capture.load(Ordering::Relaxed) {
                fg_hwnd.and_then(win::window_title)
            } else {
                None
            };
            let session_changed = match &current {
                Some(s) => s.app != *app || s.title != title,
                None => true,
            };
            if session_changed {
                close_current(&mut current, &mut pending_sessions, wall_ms);
                current = Some(CurrentSession {
                    app: app.clone(),
                    title: title.clone(),
                    started_at: wall_ms,
                    fg_secs: 0.0,
                });
            }
            if let Some(s) = current.as_mut() {
                s.fg_secs += dt;
            }
            add(&mut acc, &ts, app, dt, 0.0, opens);
            acc.today_apps.insert(app.clone());
            today_frac += dt;
            if today_frac >= 1.0 {
                let whole = today_frac.floor();
                shared.today_secs.fetch_add(whole as u64, Ordering::Relaxed);
                today_frac -= whole;
            }
            let events = if let Ok(rules) = shared.rules.read() {
                rules
                    .map_app(app)
                    .map(|mapped| limit_tracker.on_foreground(&mapped, dt))
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            for ev in events {
                let name = shared
                    .rules
                    .read()
                    .ok()
                    .map(|r| r.display_name(&ev.app))
                    .unwrap_or_else(|| ev.app.clone());
                crate::notify::send(
                    &shared,
                    "应用使用限额提醒",
                    &format!(
                        "{} 今日前台已使用 {}，超过设定的 {} 分钟限额。",
                        name,
                        crate::dash::fmt_duration(ev.today_seconds),
                        ev.daily_minutes
                    ),
                );
            }
            last_fg = Some(app.clone());
        } else {
            close_current(&mut current, &mut pending_sessions, wall_ms);
            last_fg = None;
        }

        if active && last_bg_scan.elapsed() >= Duration::from_secs(3) {
            last_bg_scan = Instant::now();
            bg_names = win::running_exe_names();
            let rules = shared.rules.read().ok().map(|r| r.clone());
            let needed: HashSet<String> = bg_names
                .iter()
                .filter(|n| {
                    acc.today_apps.contains(n.as_str())
                        || rules
                            .as_ref()
                            .map(|r| r.is_bg_allowed(n.as_str()))
                            .unwrap_or(false)
                })
                .cloned()
                .collect();
            if needed.is_empty() {
                bg_paths.clear();
            } else {
                bg_paths = win::running_exe_paths_for(&needed);
            }
        }
        if active {
            let rules = shared.rules.read().ok().map(|r| r.clone());
            let fg = fg_app.as_deref().unwrap_or("");
            for name in &bg_names {
                if name == fg || is_excluded(name) {
                    continue;
                }
                let allowed_bg = rules
                    .as_ref()
                    .map(|r| r.is_bg_allowed(name.as_str()))
                    .unwrap_or(false);
                if acc.today_apps.contains(name) || allowed_bg {
                    add(&mut acc, &ts, name, 0.0, dt, 0);
                    acc.today_apps.insert(name.clone());
                    if let Some(p) = bg_paths.get(name) {
                        acc.paths.insert(name.clone(), p.clone());
                    }
                }
            }
        }

        if last_sys_sample.elapsed() >= Duration::from_secs(1) {
            last_sys_sample = Instant::now();
            if let Some(cpu) = win::cpu_percent() {
                let (sc, sm) = win::self_usage();
                if let Some((used, total)) = win::memory() {
                    if let Ok(mut s) = shared.sys.lock() {
                        s.push(cpu, used, total, sc, sm);
                    }
                }
            }
        }

        let pending_items = acc.usage.len()
            + acc.active.len()
            + acc.paths.len()
            + pending_sessions.len()
            + if current.is_some() { 1 } else { 0 };
        if last_flush.elapsed() >= Duration::from_secs(2) || pending_items > 200 {
            last_flush = Instant::now();
            flush(
                &shared,
                &mut acc,
                &mut pending_sessions,
                &current,
                Local::now().timestamp(),
            );
        }

        if last_cache_clean.elapsed() >= Duration::from_secs(60) {
            last_cache_clean = Instant::now();
            if cache.len() > 400 {
                cache.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dt_clamps_long_gaps_and_short_intervals() {
        let calc = |secs: f64| {
            if secs > 10.0 {
                1.0
            } else {
                secs.clamp(0.0, 3.0)
            }
        };
        assert_eq!(calc(3600.0), 1.0);
        assert_eq!(calc(0.2), 0.2);
        assert_eq!(calc(8.0), 3.0);
    }
}
