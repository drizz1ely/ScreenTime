#![windows_subsystem = "windows"]

mod advice;
mod api;
mod autostart;
mod cleanup;
mod collector;
mod dash;
mod datadir;
mod db;
mod export;
mod icons;
mod limits;
mod notify;
mod notifier;
mod paths;
mod reg;
mod rules;
mod update;
mod win;
mod writer;

use rules::Rules;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager};

pub struct Shared {
    pub writer: writer::Writer,
    pub rules: RwLock<rules::Rules>,
    pub paused: AtomicBool,
    pub title_capture: AtomicBool,
    pub notif_paused: AtomicBool,
    pub today_secs: AtomicU64,
    pub sys: Mutex<api::SysSnapshot>,
    pub icons: Arc<icons::IconCache>,
    pub started_at: i64,
    pub version: &'static str,
    pub collector_beat: AtomicI64,
    pub ui_ready: AtomicBool,
    pub show_requested: AtomicBool,
    pub window_shown: AtomicBool,
    pub update: Mutex<update::UpdateState>,
    pub limits_dirty: AtomicBool,
    pub sedentary_enabled: AtomicBool,
    pub sedentary_minutes: AtomicI64,
    pub sedentary_reset: AtomicBool,
    pub app_handle: OnceLock<tauri::AppHandle>,
}

struct TrayItems {
    info_time: MenuItem<tauri::Wry>,
    info_sys: MenuItem<tauri::Wry>,
    pause: MenuItem<tauri::Wry>,
    autostart: MenuItem<tauri::Wry>,
    _update: Option<MenuItem<tauri::Wry>>,
}

struct TrayState {
    tray: TrayIcon<tauri::Wry>,
    items: Mutex<TrayItems>,
}

fn show_panel_now(w: &tauri::WebviewWindow, initial: bool) {
    let webview: &tauri::Webview = w.as_ref();
    let _ = w.show();
    let _ = webview.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
    if let Ok(hwnd) = w.hwnd() {
        if initial {
            win::force_foreground_initial(hwnd.0 as isize);
        } else {
            win::force_foreground(hwnd.0 as isize);
        }
    }
    let _ = webview.set_focus();
}

fn show_panel(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    if let Some(state) = app.try_state::<Arc<Shared>>() {
        state.show_requested.store(true, Ordering::SeqCst);
        if !state.ui_ready.load(Ordering::SeqCst) {
            return;
        }
        if !state.show_requested.swap(false, Ordering::SeqCst) {
            return;
        }
        let initial = !state.window_shown.swap(true, Ordering::SeqCst);
        show_panel_now(&w, initial);
        return;
    }
    show_panel_now(&w, false);
}

pub(crate) fn mark_ui_ready(shared: &Arc<Shared>, app: &AppHandle) {
    if shared.ui_ready.load(Ordering::SeqCst) {
        return;
    }
    let shared = shared.clone();
    let app = app.clone();
    std::thread::spawn(move || {
        // Give WebView2 a moment to commit the first painted frame while the
        // window is still hidden; showing right after the IPC reply can expose
        // a blank first frame on cold start.
        std::thread::sleep(Duration::from_millis(150));
        let was_ready = shared.ui_ready.swap(true, Ordering::SeqCst);
        if !was_ready {
            paths::log("ui ready");
        }
        if shared.show_requested.swap(false, Ordering::SeqCst) {
            let initial = !shared.window_shown.swap(true, Ordering::SeqCst);
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(w) = app2.get_webview_window("main") {
                    show_panel_now(&w, initial);
                }
            });
        }
    });
}

fn schedule_initial_fallback(shared: Arc<Shared>, app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2000));
        if !shared.ui_ready.load(Ordering::SeqCst) {
            mark_ui_ready(&shared, &app);
        }
    });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    paths::init();
    if args.iter().any(|a| a == "--export") {
        std::process::exit(export::run_cli(&args));
    }
    if args.iter().any(|a| a == "--install-shortcuts") {
        let ok = cleanup::install_shortcuts();
        std::process::exit(if ok { 0 } else { 1 });
    }
    if args.iter().any(|a| a == "--uninstall-cleanup") {
        let keep_data = args.iter().any(|a| a == "--keep-data");
        cleanup::uninstall_cli(keep_data);
        return;
    }

    if let Err(reason) = paths::ensure_root() {
        let root = paths::data_dir();
        let msg = format!(
            "无法使用数据目录：\n{}\n\n原因：{}\n\n请检查该路径或删除注册表值 HKCU\\Software\\ScreenTime\\DataDir 后重试。应用将退出。",
            root.display(),
            reason
        );
        paths::log(&format!("data dir unavailable: {}", root.display()));
        win::message_box_error("屏幕使用时间 - 数据目录不可用", &msg);
        std::process::exit(1);
    }
    let db_existed = paths::db_path().exists();
    let had_pointer = paths::pointer_path().is_some();
    let conn = match db::open() {
        Ok(c) => c,
        Err(e) => {
            paths::log(&format!("db open failed: {e}"));
            let dbp = paths::db_path();
            let msg = format!(
                "无法打开数据库：\n{}\n\n原因：{}\n\n应用将退出。",
                dbp.display(),
                e
            );
            win::message_box_error("屏幕使用时间 - 数据库不可用", &msg);
            std::process::exit(1);
        }
    };
    datadir::retry_pending_cleanup(&conn);

    // Fresh install of the installed build enables autostart once. Upgrades,
    // explicitly disabled users, portable copies and migrated data never do.
    let autostart_setting = db::get_setting(&conn, "autostart");
    if autostart::should_enable_first_launch(
        db_existed,
        had_pointer,
        autostart_setting.as_deref(),
        db::history_is_empty(&conn),
        autostart::is_installed_build(),
    ) {
        match autostart::enable() {
            Ok(()) => {
                let _ = db::set_setting(&conn, "autostart", "1");
                paths::log("fresh install: autostart enabled by default");
            }
            Err(e) => paths::log(&format!("fresh install: autostart enable failed: {e}")),
        }
    }

    let paused = db::get_setting(&conn, "paused")
        .map(|v| v == "1")
        .unwrap_or(false);
    let title_capture = db::get_setting(&conn, "title_capture")
        .map(|v| v == "1")
        .unwrap_or(false);
    let notif_paused = db::get_setting(&conn, "notif_paused")
        .map(|v| v == "1")
        .unwrap_or(false);
    let update_enabled = db::get_setting(&conn, "update_check")
        .map(|v| v != "0")
        .unwrap_or(true);
    let sedentary_enabled = db::get_setting(&conn, "sedentary_enabled")
        .map(|v| v != "0")
        .unwrap_or(true);
    let sedentary_minutes = db::get_setting(&conn, "sedentary_minutes")
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|m| (15..=240).contains(m))
        .unwrap_or(60);
    let initial_rules = rules::Rules::load(&conn);
    let writer = writer::spawn(conn);
    let is_autostart = args.iter().any(|a| a == "--autostart");

    let shared = Arc::new(Shared {
        writer,
        rules: RwLock::new(initial_rules),
        paused: AtomicBool::new(paused),
        title_capture: AtomicBool::new(title_capture),
        notif_paused: AtomicBool::new(notif_paused),
        today_secs: AtomicU64::new(0),
        sys: Mutex::new(api::SysSnapshot::new()),
        icons: Arc::new(icons::IconCache::new()),
        started_at: chrono::Local::now().timestamp(),
        version: env!("CARGO_PKG_VERSION"),
        // Consider the collector alive from startup; its first tick may arrive
        // slightly after the UI's initial get_settings call.
        collector_beat: AtomicI64::new(chrono::Local::now().timestamp()),
        ui_ready: AtomicBool::new(false),
        show_requested: AtomicBool::new(!is_autostart),
        window_shown: AtomicBool::new(false),
        update: Mutex::new(update::UpdateState::new(
            env!("CARGO_PKG_VERSION"),
            update_enabled,
        )),
        limits_dirty: AtomicBool::new(false),
        sedentary_enabled: AtomicBool::new(sedentary_enabled),
        sedentary_minutes: AtomicI64::new(sedentary_minutes),
        sedentary_reset: AtomicBool::new(false),
        app_handle: OnceLock::new(),
    });

    let load_shared = shared.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if argv.iter().any(|a| a == "--export") {
                let args = argv.clone();
                std::thread::spawn(move || {
                    let _ = export::run_cli(&args);
                });
                return;
            }
            if argv.iter().any(|a| a == "--uninstall-cleanup") {
                let keep_data = argv.iter().any(|a| a == "--keep-data");
                cleanup::uninstall_running(app, keep_data);
                return;
            }
            if argv.iter().any(|a| a == "--autostart") {
                return;
            }
            show_panel(app);
        }))
        .on_page_load(move |webview, payload| {
            if webview.label() == "main" && matches!(payload.event(), PageLoadEvent::Finished) {
                paths::log("ui page loaded");
                schedule_initial_fallback(load_shared.clone(), webview.app_handle().clone());
            }
        })
        .manage(shared.clone())
        .invoke_handler(tauri::generate_handler![
            api::ui_ready,
            api::dashboard,
            api::system,
            api::icon,
            api::get_settings,
            api::set_theme,
            api::set_paused,
            api::set_autostart,
            api::open_data_dir,
            api::quit_app,
            api::app_detail,
            api::set_title_capture,
            api::set_notif_paused,
            api::set_retention,
            api::prune_now,
            api::manage_data,
            api::save_rule,
            api::delete_rule,
            api::save_category,
            api::delete_category,
            api::confirm_action,
            api::export_data,
            api::backup_data,
            api::restore_data,
            api::get_limits,
            api::set_limits_enabled,
            api::save_app_limit,
            api::delete_app_limit,
            api::set_sedentary,
            api::choose_data_dir,
            api::restore_default_data_dir,
            api::set_update_check,
            api::check_update,
            api::open_release_page,
            api::open_project_page
        ])
        .setup(move |app| {
            let _ = shared.app_handle.set(app.handle().clone());
            notify::register_aumid();
            if is_autostart {
                if let Some(w) = app.get_webview_window("main") {
                    let webview: &tauri::Webview = w.as_ref();
                    let _ = webview.hide();
                }
            }
            if let Ok(conn) = db::open_readonly() {
                if let Some(mode) = db::get_setting(&conn, "theme") {
                    if let Some(w) = app.get_webview_window("main") {
                        let t = match mode.as_str() {
                            "light" => Some(tauri::Theme::Light),
                            "dark" => Some(tauri::Theme::Dark),
                            _ => None,
                        };
                        let _ = w.set_theme(t);
                    }
                }
            }
            init_tray(app)?;
            collector::spawn(shared.clone());
            notifier::spawn(shared.clone());
            update::spawn_scheduler(shared.clone(), app.handle().clone());
            spawn_tray_updater(app.handle().clone());
            paths::log(&format!("app started, version {}", env!("CARGO_PKG_VERSION")));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                if let Some(w) = window.app_handle().get_webview_window("main") {
                    let webview: &tauri::Webview = w.as_ref();
                    let _ = webview.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("failed to run ScreenTime");
}

fn build_tray_menu(app: &AppHandle) -> tauri::Result<(Menu<tauri::Wry>, TrayItems)> {
    let (paused, update_ver) = match app.try_state::<Arc<Shared>>() {
        Some(st) => {
            let paused = st.paused.load(Ordering::Relaxed);
            let update_ver = st.update.lock().ok().and_then(|u| {
                if u.enabled && u.has_update && !u.latest_version.is_empty() {
                    Some(u.latest_version.clone())
                } else {
                    None
                }
            });
            (paused, update_ver)
        }
        None => (false, None),
    };
    let autostart_on = autostart::is_enabled();
    let info_time = MenuItem::with_id(app, "info_time", "今日 0 秒", false, None::<&str>)?;
    let info_sys = MenuItem::with_id(app, "info_sys", "CPU — · 内存 —", false, None::<&str>)?;
    let update_item = match update_ver {
        Some(ver) => Some(MenuItem::with_id(
            app,
            "update",
            format!("发现新版本 v{ver}"),
            true,
            None::<&str>,
        )?),
        None => None,
    };
    let open = MenuItem::with_id(app, "open", "打开面板", true, None::<&str>)?;
    let pause = MenuItem::with_id(
        app,
        "pause",
        if paused { "恢复采集" } else { "暂停采集" },
        true,
        None::<&str>,
    )?;
    let autostart = MenuItem::with_id(
        app,
        "autostart",
        if autostart_on {
            "开机自启：开"
        } else {
            "开机自启：关"
        },
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let mut entries: Vec<&dyn IsMenuItem<tauri::Wry>> =
        vec![&info_time, &info_sys, &sep1];
    if let Some(u) = &update_item {
        entries.push(u);
    }
    entries.extend([
        &open as &dyn IsMenuItem<tauri::Wry>,
        &pause,
        &autostart,
        &sep2,
        &quit,
    ]);
    let menu = Menu::with_items(app, &entries)?;
    Ok((
        menu,
        TrayItems {
            info_time,
            info_sys,
            pause,
            autostart,
            _update: update_item,
        },
    ))
}

pub(crate) fn refresh_tray_menu(app: &AppHandle) {
    let Some(ts) = app.try_state::<TrayState>() else {
        return;
    };
    let Ok((menu, items)) = build_tray_menu(app) else {
        return;
    };
    let _ = ts.tray.set_menu(Some(menu));
    if let Ok(mut guard) = ts.items.lock() {
        *guard = items;
    };
}

fn init_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let handle = app.handle().clone();
    let (menu, items) = build_tray_menu(&handle)?;

    let icon_bytes = include_bytes!("../icons/32x32.png");
    let decoded = image::load_from_memory(icon_bytes).expect("embed 32x32 icon").to_rgba8();
    let tray_icon = tauri::image::Image::new_owned(
        decoded.as_raw().clone(),
        decoded.width(),
        decoded.height(),
    );
    let builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .icon(tray_icon)
        .tooltip("屏幕使用时间");
    let tray = builder
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_panel(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| {
            let id = event.id().0.clone();
            match id.as_str() {
                "open" => show_panel(app),
                "pause" => {
                    let state = app.state::<Arc<Shared>>();
                    let paused = !state.paused.load(Ordering::Relaxed);
                    state.paused.store(paused, Ordering::Relaxed);
                    if paused {
                        state.sedentary_reset.store(true, Ordering::Relaxed);
                    }
                    let _ = state
                        .writer
                        .set_setting("paused", if paused { "1" } else { "0" });
                    let pause_item = app.try_state::<TrayState>().and_then(|ts| {
                        ts.items.lock().ok().map(|items| items.pause.clone())
                    });
                    if let Some(item) = pause_item {
                        let _ = item.set_text(if paused { "恢复采集" } else { "暂停采集" });
                    }
                }
                "autostart" => {
                    let cur = autostart::is_enabled();
                    let next = !cur;
                    if next {
                        let _ = autostart::enable();
                    } else {
                        autostart::disable();
                    }
                    let state = app.state::<Arc<Shared>>();
                    let _ = state
                        .writer
                        .set_setting("autostart", if next { "1" } else { "0" });
                    let autostart_item = app.try_state::<TrayState>().and_then(|ts| {
                        ts.items.lock().ok().map(|items| items.autostart.clone())
                    });
                    if let Some(item) = autostart_item {
                        let _ = item.set_text(if next {
                            "开机自启：开"
                        } else {
                            "开机自启：关"
                        });
                    }
                }
                "update" => {
                    let state = app.state::<Arc<Shared>>();
                    update::open_release(state.inner(), None);
                }
                "quit" => {
                    let state = app.state::<Arc<Shared>>();
                    let _ = state.writer.flush();
                    app.exit(0);
                }
                _ => {}
            }
        })
        .build(app)?;

    app.manage(TrayState {
        tray,
        items: Mutex::new(items),
    });

    Ok(())
}

fn spawn_tray_updater(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(5));
        let shared = app.state::<Arc<Shared>>();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let secs = db::open_readonly()
            .ok()
            .map(|conn| {
                let rules = Rules::load(&conn);
                let mut total = 0.0f64;
                if let Ok(mut stmt) =
                    conn.prepare("SELECT app, SUM(fg) FROM usage_minute WHERE day=?1 GROUP BY app")
                {
                    if let Ok(rows) = stmt.query_map(rusqlite::params![today], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
                    }) {
                        for (app, fg) in rows.flatten() {
                            if rules.map_app(&app).is_some() {
                                total += fg;
                            }
                        }
                    }
                }
                total
            })
            .unwrap_or_else(|| shared.today_secs.load(Ordering::Relaxed) as f64);
        let (cpu, mem, fresh) = match shared.sys.lock() {
            Ok(s) => (s.cpu_value(), s.mem_value(), s.is_fresh()),
            Err(_) => (0.0, 0.0, false),
        };
        let time_text = format!("今日 {}", dash::fmt_duration(secs));
        let sys_text = if fresh {
            format!("CPU {:.0}% · 内存 {:.0}%", cpu, mem)
        } else {
            "CPU — · 内存 —".to_string()
        };
        if let Some(ts) = app.try_state::<TrayState>() {
            let handles = ts
                .items
                .lock()
                .ok()
                .map(|items| (items.info_time.clone(), items.info_sys.clone()));
            if let Some((info_time, info_sys)) = handles {
                let _ = info_time.set_text(&time_text);
                let _ = info_sys.set_text(&sys_text);
            }
            let _ = ts
                .tray
                .set_tooltip(Some(format!("屏幕使用时间 · {} · {}", time_text, sys_text)));
        }
    });
}
