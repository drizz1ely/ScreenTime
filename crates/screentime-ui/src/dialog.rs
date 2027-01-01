use std::path::PathBuf;
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    IFileOpenDialog, IFileSaveDialog, FILEOPENDIALOGOPTIONS, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

const CLSID_FILE_OPEN_DIALOG: GUID = GUID::from_values(
    0xDC1C5A9C,
    0xE88A,
    0x4DDE,
    [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
);
const CLSID_FILE_SAVE_DIALOG: GUID = GUID::from_values(
    0xC0B4E2F3,
    0xBA21,
    0x4773,
    [0x8D, 0xBA, 0x33, 0x5E, 0xC9, 0x46, 0xEB, 0x8B],
);

fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

fn owner() -> Option<HWND> {
    let h = crate::host::main_window_hwnd();
    if h == 0 {
        None
    } else {
        Some(HWND(h as *mut core::ffi::c_void))
    }
}

unsafe fn result_path(dialog: &IFileOpenDialog) -> windows::core::Result<PathBuf> {
    let item = dialog.GetResult()?;
    let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
    let s = name.to_string().unwrap_or_default();
    CoTaskMemFree(Some(name.0 as *const core::ffi::c_void));
    Ok(PathBuf::from(s))
}

pub fn pick_folder(title: &str) -> Option<PathBuf> {
    init_com();
    let run = || -> windows::core::Result<PathBuf> {
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&CLSID_FILE_OPEN_DIALOG, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            let opts = dialog.GetOptions()?;
            dialog.SetOptions(FILEOPENDIALOGOPTIONS(
                opts.0 | FOS_FORCEFILESYSTEM.0 | FOS_PICKFOLDERS.0,
            ))?;
            dialog.Show(owner())?;
            result_path(&dialog)
        }
    };
    run().ok()
}

fn with_filter(ext: &str) -> (HSTRING, HSTRING) {
    (
        HSTRING::from("ScreenTime 备份"),
        HSTRING::from(format!("*.{ext}")),
    )
}

fn set_filter(
    dialog: &IFileOpenDialog,
    name: &HSTRING,
    spec: &HSTRING,
) -> windows::core::Result<()> {
    let filter = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(name.as_ptr()),
        pszSpec: PCWSTR(spec.as_ptr()),
    }];
    unsafe { dialog.SetFileTypes(&filter) }
}

pub fn pick_file(title: &str) -> Option<PathBuf> {
    init_com();
    let run = || -> windows::core::Result<PathBuf> {
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&CLSID_FILE_OPEN_DIALOG, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            let (name, spec) = with_filter("db");
            set_filter(&dialog, &name, &spec)?;
            let opts = dialog.GetOptions()?;
            dialog.SetOptions(FILEOPENDIALOGOPTIONS(
                opts.0 | FOS_FORCEFILESYSTEM.0 | FOS_FILEMUSTEXIST.0,
            ))?;
            dialog.Show(owner())?;
            result_path(&dialog)
        }
    };
    run().ok()
}

pub fn save_file(title: &str, default_name: &str) -> Option<PathBuf> {
    init_com();
    let run = || -> windows::core::Result<PathBuf> {
        unsafe {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&CLSID_FILE_SAVE_DIALOG, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            let (name, spec) = with_filter("db");
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(spec.as_ptr()),
            }])?;
            dialog.SetFileName(&HSTRING::from(default_name))?;
            let opts: FILEOPENDIALOGOPTIONS = dialog.GetOptions()?;
            dialog.SetOptions(FILEOPENDIALOGOPTIONS(
                opts.0 | FOS_FORCEFILESYSTEM.0 | FOS_OVERWRITEPROMPT.0,
            ))?;
            dialog.Show(owner())?;
            let item = dialog.GetResult()?;
            let n = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = n.to_string().unwrap_or_default();
            CoTaskMemFree(Some(n.0 as *const core::ffi::c_void));
            Ok(PathBuf::from(s))
        }
    };
    run().ok()
}
