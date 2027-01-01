use crate::host;
use chrono::Local;
use screentime_core::state::{Shared, SharedState};
use screentime_core::{autostart, dash, db, paths, rules::Rules, update};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    TrackPopupMenu, ICONINFO, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON,
};

const TRAY_ID: u32 = 1;

static ICON: AtomicIsize = AtomicIsize::new(0);
static ADDED: AtomicIsize = AtomicIsize::new(0);

const ID_INFO_TIME: u32 = 1001;
const ID_INFO_SYS: u32 = 1002;
const ID_UPDATE: u32 = 1003;
const ID_OPEN: u32 = 1004;
const ID_PAUSE: u32 = 1005;
const ID_AUTOSTART: u32 = 1006;
const ID_QUIT: u32 = 1007;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn make_icon() -> isize {
    let bytes = include_bytes!("../../../assets/icons/32x32.png");
    let Ok(decoded) = image::load_from_memory(bytes) else {
        return 0;
    };
    let rgba = decoded.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for p in rgba.pixels() {
        bgra.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    unsafe {
        let color: HBITMAP = CreateBitmap(
            w as i32,
            h as i32,
            1,
            32,
            bgra.as_ptr() as *const core::ffi::c_void,
        );
        let mask: HBITMAP = CreateBitmap(w as i32, h as i32, 1, 1, std::ptr::null());
        let mut info: ICONINFO = std::mem::zeroed();
        info.fIcon = 1;
        info.hbmColor = color;
        info.hbmMask = mask;
        let hicon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mask);
        hicon
    }
}

fn ensure_icon() -> isize {
    let mut icon = ICON.load(Ordering::Relaxed);
    if icon == 0 {
        let created = make_icon();
        ICON.store(created, Ordering::Relaxed);
        icon = created;
    }
    icon
}

fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid
}

fn set_tip(nid: &mut NOTIFYICONDATAW, tip: &str) {
    let chars: Vec<u16> = tip.encode_utf16().take(127).collect();
    for (i, c) in chars.iter().enumerate() {
        nid.szTip[i] = *c;
    }
    nid.szTip[chars.len()] = 0;
}

pub fn add(hwnd: HWND) {
    let mut nid = base_nid(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = host::WM_APP_TRAY;
    nid.hIcon = ensure_icon();
    set_tip(&mut nid, "屏幕使用时间");
    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    if ok == 0 {
        paths::log("tray add failed, will retry");
        ADDED.store(0, Ordering::Relaxed);
    } else {
        ADDED.store(1, Ordering::Relaxed);
    }
}

pub fn remove(hwnd: HWND) {
    if ADDED.swap(0, Ordering::Relaxed) == 0 {
        return;
    }
    let nid = base_nid(hwnd);
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn destroy_icon() {
    let icon = ICON.swap(0, Ordering::Relaxed);
    if icon != 0 {
        unsafe {
            DestroyIcon(icon);
        }
    }
}

pub fn current_info(shared: &Arc<Shared>) -> (String, String) {
    let today = Local::now().format("%Y-%m-%d").to_string();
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
    (time_text, sys_text)
}

pub fn refresh_tooltip(hwnd: HWND, shared: &Arc<Shared>) {
    let (time_text, sys_text) = current_info(shared);
    let tip = format!("屏幕使用时间 · {} · {}", time_text, sys_text);
    let mut nid = base_nid(hwnd);
    nid.uFlags = NIF_TIP;
    set_tip(&mut nid, &tip);
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn show_menu(hwnd: HWND, shared: &SharedState) {
    let (time_text, sys_text) = current_info(shared);
    let update_item = shared.update.lock().ok().and_then(|u| {
        if u.enabled && u.has_update && !u.latest_version.is_empty() {
            Some(format!("发现新版本 v{}", u.latest_version))
        } else {
            None
        }
    });
    let paused = shared.paused.load(Ordering::Relaxed);
    let autostart_on = autostart::is_enabled();
    unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return;
        }
        let add_item = |flags: u32, id: u32, text: &str| {
            let w = wide(text);
            AppendMenuW(menu, flags, id as usize, w.as_ptr());
        };
        add_item(MF_STRING | MF_GRAYED, ID_INFO_TIME, &time_text);
        add_item(MF_STRING | MF_GRAYED, ID_INFO_SYS, &sys_text);
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        if let Some(text) = &update_item {
            add_item(MF_STRING, ID_UPDATE, text);
        }
        add_item(MF_STRING, ID_OPEN, "打开面板");
        add_item(
            MF_STRING,
            ID_PAUSE,
            if paused {
                "恢复采集"
            } else {
                "暂停采集"
            },
        );
        add_item(
            MF_STRING,
            ID_AUTOSTART,
            if autostart_on {
                "开机自启：开"
            } else {
                "开机自启：关"
            },
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        add_item(MF_STRING, ID_QUIT, "退出");
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        host::set_foreground(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        ) as u32;
        let _ = host::post_null(hwnd);
        DestroyMenu(menu);
        match cmd {
            ID_OPEN => host::launch_ui(),
            ID_PAUSE => {
                let paused = !shared.paused.load(Ordering::Relaxed);
                shared.paused.store(paused, Ordering::Relaxed);
                if paused {
                    shared.sedentary_reset.store(true, Ordering::Relaxed);
                }
                let _ = shared
                    .writer
                    .set_setting("paused", if paused { "1" } else { "0" });
            }
            ID_AUTOSTART => {
                let cur = autostart::is_enabled();
                let next = !cur;
                if next {
                    let _ = autostart::enable();
                } else {
                    autostart::disable();
                }
                let _ = shared
                    .writer
                    .set_setting("autostart", if next { "1" } else { "0" });
            }
            ID_UPDATE => update::open_release(shared, None),
            ID_QUIT => host::quit_from_tray(),
            _ => {}
        }
    }
}
