use std::ffi::c_void;
use std::path::PathBuf;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "ScreenTime";

fn wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

fn set_string(subkey: &str, name: &str, value: &str) -> Result<(), String> {
    let key = wide(subkey);
    let name_w = wide(name);
    let mut hkey: HKEY = 0;
    let mut disposition = 0u32;
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut hkey,
            &mut disposition,
        )
    };
    if rc != 0 {
        return Err(format!("RegCreateKeyExW failed: {rc}"));
    }
    let bytes: Vec<u8> = value
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let rc = unsafe {
        RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_SZ,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if rc != 0 {
        return Err(format!("RegSetValueExW failed: {rc}"));
    }
    Ok(())
}

fn delete_value(subkey: &str, name: &str) {
    let key = wide(subkey);
    let name_w = wide(name);
    let mut hkey: HKEY = 0;
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
    if rc == 0 {
        unsafe {
            RegDeleteValueW(hkey, name_w.as_ptr());
            RegCloseKey(hkey);
        }
    }
}

fn read_string(subkey: &str, name: &str) -> Option<String> {
    let key = wide(subkey);
    let name_w = wide(name);
    let mut ty = 0u32;
    let mut size = 0u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name_w.as_ptr(),
            RRF_RT_REG_SZ,
            &mut ty,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if rc != 0 || size < 2 {
        return None;
    }
    let mut buf = vec![0u8; size as usize + 2];
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name_w.as_ptr(),
            RRF_RT_REG_SZ,
            &mut ty,
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let words: Vec<u16> = buf[..size as usize]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    Some(String::from_utf16_lossy(&words))
}

fn exe_path() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

pub fn is_enabled() -> bool {
    read_string(RUN_KEY, VALUE_NAME)
        .map(|v| {
            let l = v.to_lowercase();
            l.contains("screentime") && l.contains(".exe")
        })
        .unwrap_or(false)
}

/// Detect a Tauri NSIS install (has LICENSE + uninstaller) rather than a
/// portable zip (which only ships ScreenTime.exe and LICENSE).
/// Also requires a per-user Program Files / LocalAppData style location or
/// an existing uninstaller in the exe directory.
pub fn is_installed_build() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    if !dir.join("LICENSE").is_file() {
        return false;
    }
    if dir.join("uninstall.exe").is_file() {
        return true;
    }
    // Tauri NSIS uninstallers are named uninstall.exe, but accept unins*.exe too.
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let name = e.file_name().to_string_lossy().to_lowercase();
                name.ends_with(".exe")
                    && (name.starts_with("unins") || name.starts_with("uninstall"))
            })
        })
        .unwrap_or(false)
}

pub fn should_enable_first_launch(
    db_existed: bool,
    had_pointer: bool,
    autostart_setting: Option<&str>,
    history_empty: bool,
    installed_build: bool,
) -> bool {
    !db_existed && !had_pointer && autostart_setting.is_none() && history_empty && installed_build
}

pub fn enable() -> Result<(), String> {
    let exe = exe_path().ok_or_else(|| "cannot resolve executable path".to_string())?;
    let cmd = format!("\"{}\" --autostart", exe.display());
    set_string(RUN_KEY, VALUE_NAME, &cmd)?;
    // Clear a Task Manager "disabled" flag if the user disabled it before.
    delete_value(APPROVED_KEY, VALUE_NAME);
    Ok(())
}

pub fn disable() {
    delete_value(RUN_KEY, VALUE_NAME);
    delete_value(APPROVED_KEY, VALUE_NAME);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fresh_installed_build_auto_enables_autostart() {
        assert!(should_enable_first_launch(false, false, None, true, true));
        // Upgrades with an existing DB never auto-enable.
        assert!(!should_enable_first_launch(true, false, None, true, true));
        // Explicitly saved autostart=0 (or =1) blocks auto-enable forever.
        assert!(!should_enable_first_launch(
            false,
            false,
            Some("0"),
            true,
            true
        ));
        assert!(!should_enable_first_launch(
            false,
            false,
            Some("1"),
            true,
            true
        ));
        // Portable builds are not installed builds.
        assert!(!should_enable_first_launch(false, false, None, true, false));
        // Existing history or migrated data pointer blocks auto-enable.
        assert!(!should_enable_first_launch(false, false, None, false, true));
        assert!(!should_enable_first_launch(false, true, None, true, true));
    }
}
