#![windows_subsystem = "windows"]

mod host;
mod pipe;
mod toast;
mod tray;

use screentime_core::state::Shared;
use screentime_core::{autostart, cleanup, datadir, db, ipc, paths, rules, writer};
use std::sync::Arc;
use std::time::Duration;

fn fail_with(title: &str, message: &str, log: &str) -> ! {
    paths::log(log);
    screentime_core::win::message_box_error(title, message);
    std::process::exit(1);
}

fn main() {
    paths::init();
    let args: Vec<String> = std::env::args().collect();

    if let Some(pos) = args.iter().position(|a| a == "--restart-after") {
        if let Some(pid) = args.get(pos + 1).and_then(|s| s.parse::<u32>().ok()) {
            host::wait_for_pid_exit(pid);
        }
    }

    if args.iter().any(|a| a == "--install-shortcuts") {
        let ok = cleanup::install_shortcuts();
        std::process::exit(if ok { 0 } else { 1 });
    }

    if args.iter().any(|a| a == "--uninstall-cleanup") {
        let keep_data = args.iter().any(|a| a == "--keep-data");
        // Stop a running daemon first so it releases the data directory, then
        // close the UI window and perform the cleanup synchronously.
        let _ = ipc::request_with_timeout(&ipc::Request::Shutdown, Duration::from_millis(500));
        host::wait_for_daemon_down(Duration::from_secs(3));
        host::close_ui_windows();
        cleanup::uninstall_cli(keep_data);
        std::process::exit(0);
    }

    let Some(_instance) = host::acquire_single_instance() else {
        // A daemon is already running (spawned by the UI or by autostart).
        return;
    };

    if let Err(reason) = paths::ensure_root() {
        let root = paths::data_dir();
        let msg = format!(
            "无法使用数据目录：\n{}\n\n原因：{}\n\n请检查该路径或删除注册表值 HKCU\\Software\\ScreenTime\\DataDir 后重试。应用将退出。",
            root.display(),
            reason
        );
        fail_with(
            "屏幕使用时间 - 数据目录不可用",
            &msg,
            &format!("data dir unavailable: {}", root.display()),
        );
    }

    let db_existed = paths::db_path().exists();
    let had_pointer = paths::pointer_path().is_some();
    let conn = match db::open() {
        Ok(c) => c,
        Err(e) => {
            let dbp = paths::db_path();
            let msg = format!(
                "无法打开数据库：\n{}\n\n原因：{}\n\n应用将退出。",
                dbp.display(),
                e
            );
            fail_with(
                "屏幕使用时间 - 数据库不可用",
                &msg,
                &format!("db open failed: {e}"),
            );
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
    let shared = Arc::new(Shared::new(
        writer,
        initial_rules,
        paused,
        title_capture,
        notif_paused,
        update_enabled,
        sedentary_enabled,
        sedentary_minutes,
        env!("CARGO_PKG_VERSION"),
    ));
    let code = host::run(shared);
    std::process::exit(code);
}
