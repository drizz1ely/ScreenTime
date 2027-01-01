//! Line-delimited JSON protocol over a named pipe between the UI and daemon.

use crate::paths;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Runtime,
    System,
    SetTheme {
        mode: String,
    },
    SetPaused {
        paused: bool,
    },
    SetAutostart {
        enabled: bool,
    },
    SetTitleCapture {
        enabled: bool,
    },
    SetNotifPaused {
        paused: bool,
    },
    SetRetention {
        days: i64,
    },
    PruneNow,
    SaveRule {
        kind: String,
        pattern: String,
        value: Option<String>,
    },
    DeleteRule {
        id: i64,
    },
    SaveCategory {
        id: Option<i64>,
        name: String,
        color: String,
    },
    DeleteCategory {
        id: i64,
    },
    SetLimitsEnabled {
        enabled: bool,
    },
    SaveAppLimit {
        app: String,
        daily_minutes: i64,
    },
    DeleteAppLimit {
        app: String,
    },
    SetSedentary {
        enabled: bool,
        minutes: i64,
    },
    MigrateDataDir {
        target: String,
    },
    SetUpdateCheck {
        enabled: bool,
    },
    CheckUpdate,
    Flush,
    BackupData {
        path: String,
    },
    RestoreData {
        path: String,
    },
    Shutdown,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn ok(result: Value) -> Self {
        Response {
            ok: true,
            result: Some(result),
            error: None,
        }
    }
    pub fn err(error: impl Into<String>) -> Self {
        Response {
            ok: false,
            result: None,
            error: Some(error.into()),
        }
    }
}

const MAX_LINE: usize = 4 * 1024 * 1024;

/// Opens a client connection to the daemon pipe, retrying while the daemon is
/// busy or still starting.
pub fn connect(timeout: Duration) -> Result<File, String> {
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
    const ERROR_PIPE_BUSY: u32 = 231;
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_PIPE_NOT_FOUND: u32 = 233;
    let name = paths::pipe_name();
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let deadline = Instant::now() + timeout;
    loop {
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            let file = unsafe { File::from_raw_handle(handle as RawHandle) };
            return Ok(file);
        }
        let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        if code == ERROR_FILE_NOT_FOUND || code == ERROR_PIPE_NOT_FOUND {
            return Err("后台服务未运行".to_string());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(format!("无法连接后台服务（错误码 {code}）"));
        }
        if code == ERROR_PIPE_BUSY {
            let ms = remaining.as_millis().min(2000) as u32;
            unsafe { WaitNamedPipeW(wide.as_ptr(), ms) };
        } else {
            std::thread::sleep(remaining.min(Duration::from_millis(30)));
        }
    }
}

pub fn write_request(file: &mut File, req: &Request) -> Result<(), String> {
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    file.write_all(line.as_bytes())
        .map_err(|e| format!("写入后台服务失败：{e}"))?;
    file.flush().map_err(|e| format!("写入后台服务失败：{e}"))
}

pub fn read_response(file: &mut File) -> Result<Response, String> {
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = reader
            .read(&mut byte)
            .map_err(|e| format!("读取后台服务失败：{e}"))?;
        if n == 0 {
            return Err("后台服务已断开".to_string());
        }
        if byte[0] == b'\n' {
            break;
        }
        buf.push(byte[0]);
        if buf.len() > MAX_LINE {
            return Err("后台服务响应过大".to_string());
        }
    }
    serde_json::from_slice(&buf).map_err(|e| format!("解析后台服务响应失败：{e}"))
}

/// Sends one request on a fresh connection and returns the result payload.
pub fn request(req: &Request) -> Result<Value, String> {
    request_with_timeout(req, Duration::from_secs(10))
}

pub fn request_with_timeout(req: &Request, timeout: Duration) -> Result<Value, String> {
    let mut file = connect(timeout)?;
    write_request(&mut file, req)?;
    let resp = read_response(&mut file)?;
    if resp.ok {
        Ok(resp.result.unwrap_or(Value::Null))
    } else {
        Err(resp.error.unwrap_or_else(|| "未知错误".to_string()))
    }
}

/// Reads one request line from a server-side pipe handle. Returns Ok(None) on
/// client disconnect.
pub fn read_request_line(file: &mut File) -> Result<Option<Request>, String> {
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("read request failed: {e}"))?;
        if n == 0 {
            return Ok(None);
        }
        if line.len() > MAX_LINE {
            return Err("request too large".to_string());
        }
        if line.trim().is_empty() {
            continue;
        }
        let req: Request =
            serde_json::from_str(line.trim()).map_err(|e| format!("bad request: {e}"))?;
        return Ok(Some(req));
    }
}

pub fn write_response(file: &mut File, resp: &Response) -> Result<(), String> {
    let mut line = serde_json::to_string(resp).map_err(|e| e.to_string())?;
    line.push('\n');
    file.write_all(line.as_bytes())
        .map_err(|e| format!("write response failed: {e}"))?;
    file.flush()
        .map_err(|e| format!("flush response failed: {e}"))
}
