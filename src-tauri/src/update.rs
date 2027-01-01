use crate::{paths, Shared};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

pub const RELEASE_URL_FALLBACK: &str = "https://github.com/drizz1ely/ScreenTime/releases/latest";
pub const PROJECT_URL: &str = "https://github.com/drizz1ely/ScreenTime";
const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/drizz1ely/ScreenTime/releases/latest";

#[derive(Clone, Debug, serde::Serialize)]
pub struct UpdateState {
    pub enabled: bool,
    pub checking: bool,
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub last_checked: i64,
    pub last_error: Option<String>,
}

impl UpdateState {
    pub fn new(current_version: &str, enabled: bool) -> Self {
        UpdateState {
            enabled,
            checking: false,
            has_update: false,
            current_version: current_version.to_string(),
            latest_version: String::new(),
            release_url: String::new(),
            last_checked: 0,
            last_error: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdateOutcome {
    pub has_update: bool,
    pub latest_version: String,
    pub release_url: String,
}

pub fn parse_version(input: &str) -> Result<(u64, u64, u64), String> {
    let s = input.trim();
    let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
    // Ignore prerelease/build metadata suffixes.
    let core = s.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(format!("无法解析版本号：{input}"));
    }
    let parse = |p: &str| -> Result<u64, String> {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("无法解析版本号：{input}"));
        }
        p.parse::<u64>()
            .map_err(|_| format!("无法解析版本号：{input}"))
    };
    Ok((parse(parts[0])?, parse(parts[1])?, parse(parts[2])?))
}

pub fn evaluate_release(body: &str, current_version: &str) -> Result<UpdateOutcome, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("解析更新响应失败：{e}"))?;
    if v.get("draft").and_then(|x| x.as_bool()).unwrap_or(false)
        || v.get("prerelease")
            .and_then(|x| x.as_bool())
            .unwrap_or(false)
    {
        return Err("该 Release 不是正式版本".to_string());
    }
    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "Release 缺少版本号".to_string())?;
    let latest = parse_version(tag)?;
    let current = parse_version(current_version)?;
    let has_update = latest > current;
    let latest_version = format!("{}.{}.{}", latest.0, latest.1, latest.2);
    let release_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(RELEASE_URL_FALLBACK)
        .to_string();
    Ok(UpdateOutcome {
        has_update,
        latest_version,
        release_url,
    })
}

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_err(step: &str) -> String {
    let code = unsafe { GetLastError() };
    format!("{step} 失败（错误码 {code}）")
}

pub fn fetch_latest(current_version: &str) -> Result<String, String> {
    let agent = wide(&format!("ScreenTime/{current_version}"));
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if session.is_null() {
        return Err(last_err("WinHttpOpen"));
    }
    unsafe {
        WinHttpSetTimeouts(session, 10_000, 10_000, 10_000, 15_000);
    }
    let _session = Handle(session);
    let host = wide(API_HOST);
    let connect = unsafe {
        WinHttpConnect(
            session,
            host.as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    };
    if connect.is_null() {
        return Err(last_err("WinHttpConnect"));
    }
    let _connect = Handle(connect);
    let verb = wide("GET");
    let path = wide(API_PATH);
    let req = unsafe {
        WinHttpOpenRequest(
            connect,
            verb.as_ptr(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if req.is_null() {
        return Err(last_err("WinHttpOpenRequest"));
    }
    let _req = Handle(req);
    let headers = wide(&format!(
        "User-Agent: ScreenTime/{current_version}\r\nAccept: application/vnd.github+json\r\n"
    ));
    let ok = unsafe {
        WinHttpSendRequest(
            req,
            headers.as_ptr(),
            (headers.len() - 1) as u32,
            std::ptr::null(),
            0,
            0,
            0,
        )
    };
    if ok == 0 {
        return Err(last_err("WinHttpSendRequest"));
    }
    let ok = unsafe { WinHttpReceiveResponse(req, std::ptr::null_mut()) };
    if ok == 0 {
        return Err(last_err("WinHttpReceiveResponse"));
    }
    let mut status: u32 = 0;
    let mut len = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut core::ffi::c_void,
            &mut len,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_err("WinHttpQueryHeaders"));
    }
    if status != 200 {
        return Err(format!("GitHub API 返回 HTTP {status}"));
    }
    let mut body = Vec::new();
    loop {
        let mut buf = [0u8; 8192];
        let mut read: u32 = 0;
        let ok = unsafe {
            WinHttpReadData(
                req,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                buf.len() as u32,
                &mut read,
            )
        };
        if ok == 0 {
            return Err(last_err("WinHttpReadData"));
        }
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buf[..read as usize]);
        if body.len() > 2_000_000 {
            return Err("更新响应过大".to_string());
        }
    }
    String::from_utf8(body).map_err(|e| format!("更新响应不是 UTF-8：{e}"))
}

pub fn apply_check_result(
    st: &mut UpdateState,
    result: Result<UpdateOutcome, String>,
    manual: bool,
    now: i64,
) {
    st.checking = false;
    match result {
        Ok(outcome) => {
            if st.enabled || manual {
                st.has_update = outcome.has_update;
                st.latest_version = outcome.latest_version;
                st.release_url = outcome.release_url;
                st.last_checked = now;
                st.last_error = None;
            }
        }
        Err(e) => {
            paths::log(&format!(
                "update check failed ({}): {e}",
                if manual { "manual" } else { "auto" }
            ));
            if manual {
                st.last_error = Some(e);
            }
        }
    }
}

pub fn check_now(shared: &Arc<Shared>, app: &tauri::AppHandle, manual: bool) -> UpdateState {
    {
        let mut st = match shared.update.lock() {
            Ok(g) => g,
            Err(_) => return UpdateState::new(shared.version, false),
        };
        if st.checking {
            return st.clone();
        }
        if !manual && !st.enabled {
            return st.clone();
        }
        st.checking = true;
    }
    crate::refresh_tray_menu(app);
    let current_version = shared.version;
    let result = fetch_latest(current_version).and_then(|body| evaluate_release(&body, current_version));
    let now = chrono::Local::now().timestamp();
    let out = {
        let mut st = match shared.update.lock() {
            Ok(g) => g,
            Err(_) => return UpdateState::new(current_version, false),
        };
        apply_check_result(&mut st, result, manual, now);
        st.clone()
    };
    crate::refresh_tray_menu(app);
    out
}

pub fn set_enabled(
    shared: &Arc<Shared>,
    app: &tauri::AppHandle,
    enabled: bool,
) -> Result<UpdateState, String> {
    shared
        .writer
        .set_setting("update_check", if enabled { "1" } else { "0" })?;
    let snapshot = {
        let mut st = shared
            .update
            .lock()
            .map_err(|_| "更新状态不可用".to_string())?;
        st.enabled = enabled;
        if !enabled {
            st.has_update = false;
            st.latest_version.clear();
            st.release_url.clear();
            st.last_error = None;
        }
        st.clone()
    };
    crate::refresh_tray_menu(app);
    if enabled {
        let s = shared.clone();
        let a = app.clone();
        std::thread::spawn(move || {
            check_now(&s, &a, false);
        });
    }
    Ok(snapshot)
}

pub fn open_release(shared: &Arc<Shared>, url: Option<&str>) {
    let from_state = shared
        .update
        .lock()
        .ok()
        .map(|s| s.release_url.clone())
        .unwrap_or_default();
    let target = url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            if from_state.trim().is_empty() {
                None
            } else {
                Some(from_state)
            }
        })
        .unwrap_or_else(|| RELEASE_URL_FALLBACK.to_string());
    crate::notify::open_url(&target);
}

pub fn current_json(shared: &Arc<Shared>) -> serde_json::Value {
    let state = shared
        .update
        .lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| UpdateState::new(shared.version, false));
    serde_json::to_value(state).unwrap_or(serde_json::Value::Null)
}

pub fn spawn_scheduler(shared: Arc<Shared>, app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let start = Instant::now();
        let mut last_attempt: Option<Instant> = None;
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let enabled = shared
                .update
                .lock()
                .map(|s| s.enabled)
                .unwrap_or(false);
            if !enabled {
                continue;
            }
            let due = match last_attempt {
                None => start.elapsed() >= Duration::from_secs(10),
                Some(t) => t.elapsed() >= Duration::from_secs(24 * 3600),
            };
            if due {
                last_attempt = Some(Instant::now());
                check_now(&shared, &app, false);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_prefix_prerelease_and_invalid() {
        assert_eq!(parse_version("v1.2.0"), Ok((1, 2, 0)));
        assert_eq!(parse_version("1.2.10"), Ok((1, 2, 10)));
        assert_eq!(parse_version("v1.3.0-beta.1"), Ok((1, 3, 0)));
        assert!(parse_version("1.2").is_err());
        assert!(parse_version("v1.2.x").is_err());
        assert!(parse_version("latest").is_err());
        assert!(parse_version("1.2.10") > parse_version("1.2.0"));
    }

    #[test]
    fn auto_failure_preserves_state_and_manual_failure_sets_error() {
        let mut st = UpdateState::new("1.2.0", true);
        st.has_update = true;
        st.latest_version = "1.3.0".to_string();
        st.release_url = "https://example.test/r".to_string();
        st.last_checked = 100;
        apply_check_result(&mut st, Err("offline".to_string()), false, 200);
        assert!(st.has_update);
        assert_eq!(st.latest_version, "1.3.0");
        assert_eq!(st.last_checked, 100);
        assert!(st.last_error.is_none());
        assert!(!st.checking);

        st.checking = true;
        apply_check_result(&mut st, Err("timeout".to_string()), true, 300);
        assert_eq!(st.last_error.as_deref(), Some("timeout"));
        assert!(st.has_update);
        assert_eq!(st.last_checked, 100);

        st.checking = true;
        let outcome = UpdateOutcome {
            has_update: false,
            latest_version: "1.2.0".to_string(),
            release_url: RELEASE_URL_FALLBACK.to_string(),
        };
        apply_check_result(&mut st, Ok(outcome), true, 400);
        assert!(!st.has_update);
        assert_eq!(st.last_checked, 400);
        assert!(st.last_error.is_none());
    }

    #[test]
    fn evaluates_only_formal_newer_release() {
        let body = r#"{"tag_name":"v1.2.1","draft":false,"prerelease":false,"html_url":"https://example.test/r"}"#;
        let out = evaluate_release(body, "1.2.0").unwrap();
        assert!(out.has_update);
        assert_eq!(out.latest_version, "1.2.1");
        assert_eq!(out.release_url, "https://example.test/r");

        let same = r#"{"tag_name":"v1.2.0","draft":false,"prerelease":false}"#;
        let out = evaluate_release(same, "1.2.0").unwrap();
        assert!(!out.has_update);
        assert_eq!(out.release_url, RELEASE_URL_FALLBACK);

        let draft = r#"{"tag_name":"v1.3.0","draft":true,"prerelease":false}"#;
        assert!(evaluate_release(draft, "1.2.0").is_err());
        let pre = r#"{"tag_name":"v1.3.0-rc.1","draft":false,"prerelease":true}"#;
        assert!(evaluate_release(pre, "1.2.0").is_err());
        let bad = r#"{"tag_name":"vnext","draft":false,"prerelease":false}"#;
        assert!(evaluate_release(bad, "1.2.0").is_err());
    }

    #[test]
    fn project_url_points_to_repo_root() {
        assert_eq!(PROJECT_URL, "https://github.com/drizz1ely/ScreenTime");
        assert!(RELEASE_URL_FALLBACK.starts_with(PROJECT_URL));
    }
}
