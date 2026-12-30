use crate::paths;
use crate::reg;
use crate::{Shared, win};
use std::sync::Arc;
use tauri_plugin_notification::NotificationExt;

const AUMID_SUBKEY: &str = r"Software\Classes\AppUserModelId\com.liyi.screentime";

pub fn register_aumid() {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            paths::log(&format!("notify: resolve exe failed: {e}"));
            return;
        }
    };
    if let Err(e) = reg::set_string(AUMID_SUBKEY, "DisplayName", "屏幕使用时间") {
        paths::log(&format!("notify: register AUMID DisplayName failed: {e}"));
    }
    if let Err(e) = reg::set_string(AUMID_SUBKEY, "IconUri", &exe.to_string_lossy()) {
        paths::log(&format!("notify: register AUMID IconUri failed: {e}"));
    }
}

pub fn unregister_aumid() {
    reg::delete_key(AUMID_SUBKEY);
}

pub fn send(shared: &Arc<Shared>, title: &str, body: &str) {
    let Some(app) = shared.app_handle.get() else {
        paths::log(&format!("notify skipped (app not ready): {title}"));
        return;
    };
    if let Err(e) = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .show()
    {
        paths::log(&format!("notify failed ({title}): {e}"));
    }
}

pub fn open_url(url: &str) {
    if let Err(e) = win::open_url(url) {
        paths::log(&format!("open url failed ({url}): {e}"));
    }
}
