use screentime_core::paths;
use std::mem::zeroed;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowW,
    GetClassNameW, GetMessageW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, PostMessageW, RegisterClassW, SetForegroundWindow, ShowWindow,
    TranslateMessage, MSG, SW_RESTORE, SW_SHOW, WM_APP, WM_CLOSE, WNDCLASSW,
};

const ERROR_ALREADY_EXISTS: u32 = 183;
const WM_APP_ACTIVATE: u32 = WM_APP + 10;
const CLASS_NAME: &str = "ScreenTimeUIHost";
const WINDOW_TITLE: &str = "屏幕使用时间";

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct SingleInstance {
    handle: isize,
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

pub fn acquire_single_instance() -> Option<SingleInstance> {
    let name = wide(&paths::ui_mutex_name());
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle == 0 {
        return None;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(handle);
        }
        return None;
    }
    Some(SingleInstance { handle })
}

fn helper_title() -> String {
    format!("ScreenTime.UIHost{}", paths::instance_suffix())
}

pub fn activate_existing_instance() -> bool {
    let class = wide(CLASS_NAME);
    let title = wide(&helper_title());
    let hwnd = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
    if hwnd == 0 {
        return false;
    }
    unsafe { PostMessageW(hwnd, WM_APP_ACTIVATE, 0, 0) != 0 }
}

struct FindCtx {
    pid: u32,
    found: isize,
    require_visible: bool,
}

unsafe extern "system" fn enum_main_window(hwnd: HWND, lparam: LPARAM) -> i32 {
    let ctx = &mut *(lparam as *mut FindCtx);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != ctx.pid {
        return 1;
    }
    let mut cls = [0u16; 128];
    let n = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
    if n > 0 {
        let name = String::from_utf16_lossy(&cls[..n as usize]);
        if name == CLASS_NAME {
            return 1;
        }
    }
    if ctx.require_visible && IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let mut title = [0u16; 256];
    let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
    if n <= 0 {
        return 1;
    }
    let t = String::from_utf16_lossy(&title[..n as usize]);
    if t == WINDOW_TITLE {
        ctx.found = hwnd;
        return 0;
    }
    1
}

fn find_main_window(require_visible: bool) -> isize {
    let mut ctx = FindCtx {
        pid: std::process::id(),
        found: 0,
        require_visible,
    };
    unsafe {
        EnumWindows(Some(enum_main_window), &mut ctx as *mut _ as LPARAM);
    }
    ctx.found
}

pub fn main_window_hwnd() -> isize {
    let cached = MAIN_HWND.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    let h = find_main_window(true);
    if h != 0 {
        MAIN_HWND.store(h, Ordering::Relaxed);
    }
    h
}

pub fn refresh_main_hwnd() -> isize {
    let h = find_main_window(true);
    if h != 0 {
        MAIN_HWND.store(h, Ordering::Relaxed);
    }
    h
}

pub fn apply_window_theme(dark: bool) -> bool {
    let h = main_window_hwnd();
    if h == 0 {
        return false;
    }
    let value: u32 = if dark { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            h,
            20,
            &value as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            h,
            19,
            &value as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
    true
}

fn activate_main() {
    let h = refresh_main_hwnd();
    if h == 0 {
        return;
    }
    unsafe {
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        } else {
            ShowWindow(h, SW_SHOW);
        }
        SetForegroundWindow(h);
    }
}

unsafe extern "system" fn helper_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_ACTIVATE => {
            activate_main();
            0
        }
        WM_CLOSE => {
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Creates the hidden top-level helper window on its own message-loop thread.
/// Daemon "退出" sends WM_CLOSE to this window to close the UI gracefully.
pub fn start_helper() -> isize {
    let (tx, rx) = mpsc::channel::<isize>();
    std::thread::spawn(move || unsafe {
        let hinstance =
            windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS_NAME);
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(helper_wnd_proc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let title = wide(&helper_title());
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            hinstance,
            std::ptr::null(),
        );
        let _ = tx.send(hwnd);
        if hwnd == 0 {
            return;
        }
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = DestroyWindow(hwnd);
    });
    rx.recv_timeout(Duration::from_secs(3)).unwrap_or(0)
}
