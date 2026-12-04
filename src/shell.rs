//! A single running copy of SharkViewer: two copies would fight over the
//! capture device. A second copy asks the first to come to the front and ends.
//!
//! Away from Windows this does nothing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui;

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE};
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

    const MUTEX: &str = "Local\\KyoSumiVT.SharkViewer.Instancia";
    const SHOW_EVENT: &str = "Local\\KyoSumiVT.SharkViewer.Mostrar";

    /// Kept for as long as SharkViewer runs: it is what a second copy finds.
    pub struct Instance {
        _mutex: Option<HANDLE>,
        show_event: Option<HANDLE>,
    }

    /// `None` when SharkViewer is already running; that copy has been asked to
    /// come to the front.
    pub fn single_instance() -> Option<Instance> {
        // SAFETY: plain Win32 calls with valid names.
        unsafe {
            let mutex = CreateMutexW(None, false, &HSTRING::from(MUTEX)).ok();
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(SHOW_EVENT)) {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    let _ = SetEvent(event);
                }
                return None;
            }
            let show_event = CreateEventW(None, false, false, &HSTRING::from(SHOW_EVENT)).ok();
            Some(Instance { _mutex: mutex, show_event })
        }
    }

    impl Instance {
        /// Listens for other copies asking this one to come to the front.
        pub fn listen(&self, show: Arc<AtomicBool>, ctx: egui::Context) {
            let Some(event) = self.show_event else { return };
            let event = event.0 as usize;
            std::thread::spawn(move || loop {
                // SAFETY: the event handle lives as long as the process.
                if unsafe { WaitForSingleObject(HANDLE(event as *mut _), INFINITE) } != WAIT_OBJECT_0 {
                    break;
                }
                show.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            });
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct Instance;

    pub fn single_instance() -> Option<Instance> {
        Some(Instance)
    }

    impl Instance {
        pub fn listen(&self, _show: Arc<AtomicBool>, _ctx: egui::Context) {}
    }
}

pub use imp::{single_instance, Instance};

/// Opens `folder` in the file explorer.
pub fn open_folder(folder: &std::path::Path) {
    let _ = std::fs::create_dir_all(folder);
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(folder).spawn();
}

/// Asks for a folder with Windows' own dialog, starting at `start`.
#[cfg(windows)]
pub fn pick_folder(title: &str, start: &std::path::Path) -> Option<std::path::PathBuf> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    // SAFETY: plain COM calls on the window's thread (COM is set up there by
    // the window system); the path string is freed here.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        let _ = std::fs::create_dir_all(start);
        if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start.as_os_str()), None) {
            let _ = dialog.SetFolder(&folder);
        }
        dialog.Show(None).ok()?;
        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(std::path::PathBuf::from)
    }
}

#[cfg(not(windows))]
pub fn pick_folder(_title: &str, _start: &std::path::Path) -> Option<std::path::PathBuf> {
    None
}

/// Whether another copy asked to come to the front since the last call.
pub fn take(flag: &AtomicBool) -> bool {
    flag.swap(false, Ordering::Relaxed)
}
