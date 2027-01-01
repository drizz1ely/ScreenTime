use crate::reg;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

const POINTER_SUBKEY: &str = r"Software\ScreenTime";
const POINTER_NAME: &str = "DataDir";

fn root_cell() -> &'static RwLock<PathBuf> {
    static CELL: OnceLock<RwLock<PathBuf>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(default_data_dir()))
}

pub fn default_data_dir() -> PathBuf {
    let mut p = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    p.push("ScreenTimeData");
    p
}

pub fn pointer_path() -> Option<PathBuf> {
    reg::read_string(POINTER_SUBKEY, POINTER_NAME)
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
}

/// Development isolation: SCREENTIME_DATA_DIR overrides the registry pointer
/// and adds a suffix to mutex/pipe/instance names so a dev build can run next
/// to an installed copy.
pub fn dev_data_dir() -> Option<PathBuf> {
    env::var_os("SCREENTIME_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in bytes {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Suffix appended to Windows kernel object and pipe names. Empty in normal
/// builds; a stable hash of the dev data root when SCREENTIME_DATA_DIR is set.
pub fn instance_suffix() -> &'static str {
    static SUFFIX: OnceLock<String> = OnceLock::new();
    SUFFIX.get_or_init(|| match dev_data_dir() {
        Some(dir) => {
            let key = normalize_path_key(&dir);
            format!(".{:08x}", fnv1a(key.as_bytes()))
        }
        None => String::new(),
    })
}

pub fn daemon_mutex_name() -> String {
    format!("Local\\ScreenTime.Daemon{}", instance_suffix())
}

pub fn ui_mutex_name() -> String {
    format!("Local\\ScreenTime.UI{}", instance_suffix())
}

pub fn pipe_name() -> String {
    format!("\\\\.\\pipe\\ScreenTimeDaemon{}", instance_suffix())
}

/// Read the registry pointer (if any) into the process-wide data root.
/// Called once early in main before any data directory access.
pub fn init() {
    let root = dev_data_dir()
        .or_else(pointer_path)
        .unwrap_or_else(default_data_dir);
    if let Ok(mut guard) = root_cell().write() {
        *guard = root;
    }
}

pub fn data_dir() -> PathBuf {
    root_cell()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| default_data_dir())
}

pub fn set_data_dir(path: &Path) {
    if let Ok(mut guard) = root_cell().write() {
        *guard = path.to_path_buf();
    }
}

pub fn normalize_path_key(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

pub fn same_dir(a: &Path, b: &Path) -> bool {
    normalize_path_key(a) == normalize_path_key(b)
}

pub fn is_default_data_dir() -> bool {
    same_dir(&data_dir(), &default_data_dir())
}

pub fn write_pointer(target: &Path, is_default: bool) -> Result<(), String> {
    if dev_data_dir().is_some() {
        // Dev-isolated runs must not modify the real HKCU pointer.
        return Ok(());
    }
    if is_default {
        clear_pointer();
        Ok(())
    } else {
        reg::set_string(POINTER_SUBKEY, POINTER_NAME, &target.to_string_lossy())
    }
}

pub fn clear_pointer() {
    reg::delete_value(POINTER_SUBKEY, POINTER_NAME);
    reg::delete_key(POINTER_SUBKEY);
}

pub fn db_path() -> PathBuf {
    data_dir().join("screentime.db")
}

pub fn icons_dir() -> PathBuf {
    data_dir().join("icons")
}

pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

pub fn tmp_dir() -> PathBuf {
    data_dir().join("tmp")
}

pub fn backups_dir() -> PathBuf {
    data_dir().join("backups")
}

pub fn ensure_root() -> Result<(), String> {
    let root = data_dir();
    fs::create_dir_all(&root).map_err(|e| format!("无法创建数据目录：{e}"))?;
    let meta = fs::metadata(&root).map_err(|e| format!("无法访问数据目录：{e}"))?;
    if !meta.is_dir() {
        return Err("数据目录路径不是文件夹".to_string());
    }
    let probe = root.join(format!(".screentime-write-test-{}", std::process::id()));
    fs::write(&probe, b"ok").map_err(|e| format!("数据目录不可写：{e}"))?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

pub fn ensure() {
    let _ = fs::create_dir_all(icons_dir());
    let _ = fs::create_dir_all(logs_dir());
    let _ = fs::create_dir_all(tmp_dir());
    let _ = fs::create_dir_all(backups_dir());
}

pub fn log(msg: &str) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock();
    let _ = fs::create_dir_all(logs_dir());
    let path = logs_dir().join("app.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 1_500_000 {
            let _ = fs::remove_file(&path);
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let line = format!("[{ts}] {msg}\n");
        let _ = f.write_all(line.as_bytes());
    }
}
