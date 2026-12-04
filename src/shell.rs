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

/// Whether another copy asked to come to the front since the last call.
pub fn take(flag: &AtomicBool) -> bool {
    flag.swap(false, Ordering::Relaxed)
}
