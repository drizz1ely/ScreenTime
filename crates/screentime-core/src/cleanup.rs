use crate::paths;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn desktop_dir() -> PathBuf {
    // Resolve the real desktop folder so the log check also works when the
    // Desktop is redirected to OneDrive.
    use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, CSIDL_DESKTOPDIRECTORY};
    unsafe {
        let mut buf = [0u16; 260];
        let hr = SHGetFolderPathW(0, CSIDL_DESKTOPDIRECTORY as i32, 0, 0, buf.as_mut_ptr());
        if hr >= 0 {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if len > 0 {
                return PathBuf::from(String::from_utf16_lossy(&buf[..len]));
            }
        }
    }
    let mut p = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    p.push("Desktop");
    p
}

fn main_shortcut() -> PathBuf {
    desktop_dir().join("屏幕使用时间.lnk")
}

fn legacy_panel_shortcut() -> PathBuf {
    desktop_dir().join("屏幕使用时间面板.lnk")
}

fn bundler_shortcut() -> PathBuf {
    desktop_dir().join("ScreenTime.lnk")
}

fn exe_path() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

fn run_powershell(script: &str) -> bool {
    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let encoded = STANDARD.encode(utf16);
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-WindowStyle")
        .arg("Hidden")
        .arg("-EncodedCommand")
        .arg(encoded.as_str());
    cmd.creation_flags(CREATE_NO_WINDOW);
    match cmd.output() {
        Ok(o) => {
            if !o.status.success() {
                paths::log(&format!(
                    "powershell failed: {}",
                    String::from_utf8_lossy(&o.stderr)
                ));
            }
            o.status.success()
        }
        Err(e) => {
            paths::log(&format!("powershell spawn failed: {e}"));
            false
        }
    }
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

pub fn install_shortcuts() -> bool {
    // The shortcut must launch the UI binary, even though this CLI is handled
    // by the daemon binary.
    let exe_path = exe_path().map(|p| {
        p.parent()
            .map(|d| d.join("ScreenTime.exe"))
            .filter(|ui| ui.is_file())
            .unwrap_or(p)
    });
    let exe = match exe_path {
        Some(p) => p.to_string_lossy().to_string(),
        None => return false,
    };
    let exe_q = ps_quote(&exe);
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'\n\
         $exe='{exe}'\n\
         $desk=[Environment]::GetFolderPath('Desktop')\n\
         $ws=New-Object -ComObject WScript.Shell\n\
         $a=$ws.CreateShortcut((Join-Path $desk '屏幕使用时间.lnk'))\n\
         $a.TargetPath=$exe; $a.WorkingDirectory=(Split-Path $exe); $a.IconLocation=($exe+',0'); $a.Description='屏幕使用时间'; $a.Save()\n\
         Remove-Item -LiteralPath (Join-Path $desk '屏幕使用时间面板.lnk') -Force\n\
         Remove-Item -LiteralPath (Join-Path $desk 'ScreenTime.lnk') -Force\n\
         ie4uinit.exe -show\n",
        exe = exe_q
    );
    let ok = run_powershell(&script);
    let p = main_shortcut();
    paths::log(&format!(
        "shortcut {}: {}",
        p.display(),
        if p.exists() { "ok" } else { "missing" }
    ));
    if legacy_panel_shortcut().exists() {
        paths::log("legacy panel shortcut still present");
    }
    if bundler_shortcut().exists() {
        paths::log("bundler shortcut still present");
    }
    ok
}

fn remove_shortcuts() {
    let script = "$ErrorActionPreference='SilentlyContinue'\n\
        $desk=[Environment]::GetFolderPath('Desktop')\n\
        foreach($n in @('ScreenTime.lnk','屏幕使用时间.lnk','屏幕使用时间面板.lnk')){\n\
          Remove-Item -LiteralPath (Join-Path $desk $n) -Force\n\
        }\n\
        ie4uinit.exe -show\n";
    run_powershell(script);
}

fn remove_autostart_values() {
    let script = "$ErrorActionPreference='SilentlyContinue'\n\
        $keys=@('HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run','HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run','HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run')\n\
        foreach($k in $keys){\n\
          $p=Get-ItemProperty -Path $k\n\
          foreach($n in @($p.PSObject.Properties.Name)){\n\
            if($n -notmatch '^PS' -and ($n -match 'ScreenTime' -or \"$($p.$n)\" -match 'ScreenTime')){ Remove-ItemProperty -Path $k -Name $n -Force }\n\
          }\n\
        }\n\
        ie4uinit.exe -show\n";
    run_powershell(script);
}

fn app_data_dirs() -> [PathBuf; 2] {
    let mut local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    local.push("com.liyi.screentime");
    let mut roaming = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    roaming.push("com.liyi.screentime");
    [local, roaming]
}

fn spawn_finalizer(custom_data_dir: &Path) {
    let ps = std::env::var_os("TEMP")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let script = ps.join(format!("screentime_uninstall_{}.cmd", std::process::id()));
    let body = "@echo off\r\n\
                set \"TARGET=%~1\"\r\n\
                set /a N=0\r\n\
                :loop\r\n\
                set /a N+=1\r\n\
                if exist \"%TARGET%\" rmdir /s /q \"%TARGET%\" 2>nul\r\n\
                if exist \"%LOCALAPPDATA%\\ScreenTimeData\" rmdir /s /q \"%LOCALAPPDATA%\\ScreenTimeData\" 2>nul\r\n\
                if exist \"%LOCALAPPDATA%\\com.liyi.screentime\" rmdir /s /q \"%LOCALAPPDATA%\\com.liyi.screentime\" 2>nul\r\n\
                if exist \"%APPDATA%\\com.liyi.screentime\" rmdir /s /q \"%APPDATA%\\com.liyi.screentime\" 2>nul\r\n\
                if %N% GEQ 20 goto done\r\n\
                if exist \"%TARGET%\" goto wait\r\n\
                if exist \"%LOCALAPPDATA%\\ScreenTimeData\" goto wait\r\n\
                if exist \"%LOCALAPPDATA%\\com.liyi.screentime\" goto wait\r\n\
                if exist \"%APPDATA%\\com.liyi.screentime\" goto wait\r\n\
                goto done\r\n\
                :wait\r\n\
                ping 127.0.0.1 -n 2 >nul\r\n\
                goto loop\r\n\
                :done\r\n\
                del /f /q \"%~f0\"\r\n";
    if std::fs::write(&script, body).is_ok() {
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.args([
            "/c",
            script.to_string_lossy().as_ref(),
            custom_data_dir.to_string_lossy().as_ref(),
        ]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();
    }
}

fn remove_dir_if_exists(dir: &Path) -> bool {
    !dir.exists() || std::fs::remove_dir_all(dir).is_ok()
}

fn purge_data_if_requested(keep_data: bool, data_dir: &Path, app_dirs: &[PathBuf]) -> bool {
    if keep_data {
        return true;
    }
    let mut clean = remove_dir_if_exists(data_dir);
    for dir in app_dirs {
        clean &= remove_dir_if_exists(dir);
    }
    if !clean {
        spawn_finalizer(data_dir);
    }
    clean
}

pub fn uninstall_cli(keep_data: bool) -> bool {
    remove_shortcuts();
    remove_autostart_values();
    crate::notify::unregister_aumid();
    if !keep_data {
        paths::clear_pointer();
    }
    purge_data_if_requested(keep_data, &paths::data_dir(), &app_data_dirs())
}

pub fn uninstall_running_prepare(keep_data: bool) {
    paths::log("uninstall requested by installer");
    remove_shortcuts();
    remove_autostart_values();
    crate::notify::unregister_aumid();
    if !keep_data {
        paths::clear_pointer();
        spawn_finalizer(&paths::data_dir());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup_dirs(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "screentime_cleanup_{}_{}",
            name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let data = base.join("ScreenTimeData");
        let cache = base.join("com.liyi.screentime");
        fs::create_dir_all(data.join("backups")).unwrap();
        fs::write(data.join("screentime.db"), b"db").unwrap();
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("cache.bin"), b"cache").unwrap();
        (base, data, cache)
    }

    #[test]
    fn keep_data_preserves_history_and_cache_dirs() {
        let (base, data, cache) = setup_dirs("keep");
        assert!(purge_data_if_requested(
            true,
            &data,
            std::slice::from_ref(&cache)
        ));
        assert!(data.join("screentime.db").exists());
        assert!(cache.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn delete_data_removes_history_and_cache_dirs() {
        let (base, data, cache) = setup_dirs("delete");
        assert!(purge_data_if_requested(
            false,
            &data,
            std::slice::from_ref(&cache)
        ));
        assert!(!data.exists());
        assert!(!cache.exists());
        let _ = fs::remove_dir_all(&base);
    }
}
