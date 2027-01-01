use crate::tray;
use screentime_core::state::SharedState;
use screentime_core::{ipc, paths};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EnumWindows, GetClassNameW, GetMessageW, GetWindowThreadProcessId, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TranslateMessage,
    MSG, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

pub const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_REFRESH: u32 = WM_APP + 2;
const WM_APP_QUIT: u32 = WM_APP + 3;

const ERROR_ALREADY_EXISTS: u32 = 183;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;

static STATE: OnceLock<SharedState> = OnceLock::new();
static HWND_CELL: AtomicIsize = AtomicIsize::new(0);
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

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
    let name = wide(&paths::daemon_mutex_name());
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle == 0 {
        return None;
    }
    let err = unsafe { GetLastError() };
    if err == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(handle);
        }
        return None;
    }
    Some(SingleInstance { handle })
}

pub fn wait_for_pid_exit(pid: u32) {
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if handle != 0 {
        unsafe {
            WaitForSingleObject(handle, INFINITE);
            CloseHandle(handle);
        }
    }
}

pub fn state() -> Option<&'static SharedState> {
    STATE.get()
}

pub fn launch_ui() {
    let exe = match std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("ScreenTime.exe")))
    {
        Some(p) => p,
        None => return,
    };
    unsafe {
        // ASFW_ANY: let the freshly launched UI take the foreground.
        AllowSetForegroundWindow(0xFFFF_FFFF);
    }
    match std::process::Command::new(&exe).spawn() {
        Ok(_) => paths::log("launched UI"),
        Err(e) => paths::log(&format!("launch UI failed ({}): {e}", exe.display())),
    }
}

fn normalize_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.replace('/', "\\").to_lowercase()
}

fn ui_exe_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("ScreenTime.exe")))
}

struct CloseUiCtx {
    target: String,
    class: Vec<u16>,
}

unsafe extern "system" fn enum_close_ui(
    hwnd: HWND,
    lparam: LPARAM,
) -> windows_sys::Win32::Foundation::BOOL {
    let ctx = &mut *(lparam as *mut CloseUiCtx);
    let mut buf = [0u16; 128];
    let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if n <= 0 {
        return 1;
    }
    let cls = String::from_utf16_lossy(&buf[..n as usize]);
    if cls != "ScreenTimeUIHost" {
        return 1;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == 0 {
        return 1;
    }
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if process == 0 {
        return 1;
    }
    let mut path_buf = [0u16; 1024];
    let mut len = path_buf.len() as u32;
    let ok = QueryFullProcessImageNameW(process, 0, path_buf.as_mut_ptr(), &mut len);
    CloseHandle(process);
    if ok == 0 {
        return 1;
    }
    let path = String::from_utf16_lossy(&path_buf[..len as usize]);
    if normalize_path(Path::new(&path)) == ctx.target {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    let _ = &ctx.class;
    1
}

use windows_sys::Win32::System::Threading::QueryFullProcessImageNameW;

/// Sends WM_CLOSE to a running UI window belonging to the sibling ScreenTime.exe.
pub fn close_ui_windows() {
    let Some(exe) = ui_exe_path() else {
        return;
    };
    let mut ctx = CloseUiCtx {
        target: normalize_path(&exe),
        class: wide("ScreenTimeUIHost"),
    };
    unsafe {
        EnumWindows(Some(enum_close_ui), &mut ctx as *mut _ as LPARAM);
    }
}

pub fn quit_from_tray() {
    let hwnd = HWND_CELL.load(Ordering::SeqCst);
    if hwnd != 0 {
        unsafe {
            PostMessageW(hwnd, WM_APP_QUIT, 1, 0);
        }
    }
}

pub fn quit_keep_ui() {
    let hwnd = HWND_CELL.load(Ordering::SeqCst);
    if hwnd != 0 {
        unsafe {
            PostMessageW(hwnd, WM_APP_QUIT, 0, 0);
        }
    }
}

pub fn spawn_restarted_daemon() {
    if let Ok(exe) = std::env::current_exe() {
        let pid = std::process::id().to_string();
        if let Err(e) = std::process::Command::new(exe)
            .args(["--restart-after", &pid])
            .spawn()
        {
            paths::log(&format!("spawn restarted daemon failed: {e}"));
        }
    }
}

pub fn set_foreground(hwnd: HWND) {
    unsafe {
        SetForegroundWindow(hwnd);
    }
}

pub fn post_null(hwnd: HWND) -> bool {
    unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) != 0 }
}

fn shutdown_and_destroy(hwnd: HWND, close_ui: bool) {
    if SHUTTING_DOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    if close_ui {
        close_ui_windows();
    }
    if let Some(shared) = state() {
        let _ = shared.writer.flush();
        let _ = shared.writer.shutdown();
    }
    tray::remove(hwnd);
    tray::destroy_icon();
    unsafe {
        DestroyWindow(hwnd);
    }
}

fn taskbar_created_message() -> u32 {
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    *MSG_ID.get_or_init(|| {
        let name = wide("TaskbarCreated");
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_TRAY => {
            let ev = (lparam as usize & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                launch_ui();
            } else if ev == WM_RBUTTONUP {
                if let Some(shared) = state() {
                    tray::show_menu(hwnd, shared);
                }
            }
            0
        }
        WM_APP_REFRESH => {
            if let Some(shared) = state() {
                tray::refresh_tooltip(hwnd, shared);
            }
            0
        }
        WM_APP_QUIT | WM_CLOSE => {
            shutdown_and_destroy(hwnd, wparam != 0);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => {
            if msg == taskbar_created_message() {
                tray::add(hwnd);
                if let Some(shared) = state() {
                    tray::refresh_tooltip(hwnd, shared);
                }
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

fn create_host_window() -> HWND {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class_name = wide("ScreenTimeDaemonHost");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class_name.as_ptr();
        RegisterClassW(&wc);
        let title = wide("ScreenTime Daemon");
        CreateWindowExW(
            0,
            class_name.as_ptr(),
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
        )
    }
}

fn spawn_tooltip_ticker(hwnd: HWND) {
    std::thread::spawn(move || loop {
        unsafe {
            PostMessageW(hwnd, WM_APP_REFRESH, 0, 0);
        }
        std::thread::sleep(Duration::from_secs(5));
    });
}

pub fn run(shared: SharedState) -> i32 {
    let _ = STATE.set(shared.clone());
    let hwnd = create_host_window();
    if hwnd == 0 {
        paths::log("create host window failed");
        return 1;
    }
    HWND_CELL.store(hwnd, Ordering::SeqCst);
    if paths::dev_data_dir().is_none() {
        screentime_core::notify::register_aumid();
    }
    shared.set_notify_sender(crate::toast::show);
    tray::add(hwnd);
    let hwnd_val = hwnd;
    shared.set_tray_refresh(move || unsafe {
        PostMessageW(hwnd_val, WM_APP_REFRESH, 0, 0);
    });
    screentime_core::collector::spawn(shared.clone());
    screentime_core::notifier::spawn(shared.clone());
    screentime_core::update::spawn_scheduler(shared.clone());
    crate::pipe::spawn_server(shared.clone());
    spawn_tooltip_ticker(hwnd);
    paths::log(&format!("daemon started, version {}", shared.version));

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        loop {
            let r = GetMessageW(&mut msg, 0, 0, 0);
            if r <= 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        msg.wParam as i32
    }
}

/// Waits until the daemon pipe is gone (used before destructive uninstall).
pub fn wait_for_daemon_down(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while ipc::connect(Duration::from_millis(60)).is_ok() {
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
