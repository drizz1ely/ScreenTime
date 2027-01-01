use crate::host;
use screentime_core::state::SharedState;
use screentime_core::{api, ipc, paths};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

const ERROR_PIPE_CONNECTED: u32 = 535;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

enum After {
    None,
    Quit,
    Restart,
}

fn wrap(r: Result<Value, String>) -> (ipc::Response, After) {
    match r {
        Ok(v) => (ipc::Response::ok(v), After::None),
        Err(e) => (ipc::Response::err(e), After::None),
    }
}

fn dispatch(shared: &SharedState, req: ipc::Request) -> (ipc::Response, After) {
    match req {
        ipc::Request::Ping => (ipc::Response::ok(json!({ "ok": true })), After::None),
        ipc::Request::Runtime => (ipc::Response::ok(api::runtime(shared)), After::None),
        ipc::Request::System => (ipc::Response::ok(api::system(shared)), After::None),
        ipc::Request::SetTheme { mode } => wrap(api::set_theme(shared, mode)),
        ipc::Request::SetPaused { paused } => (
            ipc::Response::ok(api::set_paused(shared, paused)),
            After::None,
        ),
        ipc::Request::SetAutostart { enabled } => wrap(api::set_autostart(shared, enabled)),
        ipc::Request::SetTitleCapture { enabled } => wrap(api::set_title_capture(shared, enabled)),
        ipc::Request::SetNotifPaused { paused } => wrap(api::set_notif_paused(shared, paused)),
        ipc::Request::SetRetention { days } => wrap(api::set_retention(shared, days)),
        ipc::Request::PruneNow => wrap(api::prune_now(shared)),
        ipc::Request::SaveRule {
            kind,
            pattern,
            value,
        } => wrap(api::save_rule(shared, kind, pattern, value)),
        ipc::Request::DeleteRule { id } => wrap(api::delete_rule(shared, id)),
        ipc::Request::SaveCategory { id, name, color } => {
            wrap(api::save_category(shared, id, name, color))
        }
        ipc::Request::DeleteCategory { id } => wrap(api::delete_category(shared, id)),
        ipc::Request::SetLimitsEnabled { enabled } => {
            wrap(api::set_limits_enabled(shared, enabled))
        }
        ipc::Request::SaveAppLimit { app, daily_minutes } => {
            wrap(api::save_app_limit(shared, app, daily_minutes))
        }
        ipc::Request::DeleteAppLimit { app } => wrap(api::delete_app_limit(shared, app)),
        ipc::Request::SetSedentary { enabled, minutes } => {
            wrap(api::set_sedentary(shared, enabled, minutes))
        }
        ipc::Request::MigrateDataDir { target } => (
            ipc::Response::ok(api::migrate_data_dir(shared, Path::new(&target))),
            After::None,
        ),
        ipc::Request::SetUpdateCheck { enabled } => wrap(api::set_update_check(shared, enabled)),
        ipc::Request::CheckUpdate => wrap(api::check_update(shared)),
        ipc::Request::Flush => wrap(api::flush(shared).map(|_| json!({ "ok": true }))),
        ipc::Request::BackupData { path } => wrap(api::backup_data(shared, Path::new(&path))),
        ipc::Request::RestoreData { path } => match api::restore_data(shared, Path::new(&path)) {
            Ok(v) => (ipc::Response::ok(v), After::Restart),
            Err(e) => (ipc::Response::err(e), After::None),
        },
        ipc::Request::Shutdown => (ipc::Response::ok(json!({ "ok": true })), After::Quit),
    }
}

fn handle_connection(file: File, shared: SharedState) {
    let mut reader = BufReader::new(file);
    loop {
        let mut line = String::new();
        let n = match reader.read_line(&mut line) {
            Ok(n) => n,
            Err(e) => {
                paths::log(&format!("pipe read error: {e}"));
                break;
            }
        };
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: ipc::Request = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let resp = ipc::Response::err(format!("bad request: {e}"));
                let _ = ipc::write_response(reader.get_mut(), &resp);
                continue;
            }
        };
        let (resp, after) = dispatch(&shared, req);
        if let Err(e) = ipc::write_response(reader.get_mut(), &resp) {
            paths::log(&format!("pipe write error: {e}"));
            break;
        }
        match after {
            After::None => {}
            After::Quit => {
                host::quit_from_tray();
                break;
            }
            After::Restart => {
                host::spawn_restarted_daemon();
                host::quit_keep_ui();
                break;
            }
        }
    }
}

fn create_instance() -> isize {
    let name = wide(&paths::pipe_name());
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            65536,
            65536,
            0,
            std::ptr::null(),
        )
    };
    if handle != INVALID_HANDLE_VALUE {
        return handle;
    }
    // ERROR_PIPE_BUSY (231): all instances busy; caller retries.
    0
}

pub fn spawn_server(shared: SharedState) {
    thread::spawn(move || loop {
        let handle = create_instance();
        if handle == 0 {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) };
        if connected == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_PIPE_CONNECTED {
                unsafe {
                    CloseHandle(handle);
                }
                continue;
            }
        }
        let file = unsafe { File::from_raw_handle(handle as *mut core::ffi::c_void) };
        let s = shared.clone();
        thread::spawn(move || handle_connection(file, s));
    });
}
