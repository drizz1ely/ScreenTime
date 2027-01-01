use crate::paths;
use crate::reg;
use crate::state::Shared;
use crate::win;
use std::sync::Arc;

pub const AUMID: &str = "com.liyi.screentime";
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
    match shared.notify_sender() {
        Some(sender) => sender(title, body),
        None => paths::log(&format!("notify skipped (notifier not ready): {title}")),
    }
}

pub fn open_url(url: &str) {
    if let Err(e) = win::open_url(url) {
        paths::log(&format!("open url failed ({url}): {e}"));
    }
}
