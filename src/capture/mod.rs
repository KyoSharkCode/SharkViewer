//! Reading pictures from a capture device or camera, on a thread of its own.
//!
//! The thread opens the device, picks the mode, and leaves every picture in
//! the [`FrameSlot`]. If the device goes away (unplugged, taken by another
//! program) it keeps trying to open it again, so plugging it back in is enough.

mod demo;
#[cfg(windows)]
mod mf;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::frame::FrameSlot;
use crate::i18n::tr;
use crate::video::{self, VideoMode};

/// A device as the system lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// What identifies it to the system (on Windows, its symbolic link). It
    /// can change if the device is plugged into another port: the name is
    /// tried then.
    pub id: String,
    pub name: String,
}

/// An open device, ready to give pictures.
trait Source {
    /// Every mode the device offers.
    fn modes(&self) -> Vec<VideoMode>;
    /// Starts sending pictures in `mode`.
    fn configure(&mut self, mode: &VideoMode) -> Result<(), String>;
    /// Waits for the next picture and leaves it in `slot`. `Ok(false)` when
    /// the device answered without a picture.
    fn read(&mut self, slot: &FrameSlot) -> Result<bool, String>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Opening,
    Running,
    /// Could not open or lost the device; trying again. The text says why.
    Retrying(String),
}

#[derive(Clone, Debug)]
pub struct Status {
    pub state: State,
    /// The modes the device offers, as worth showing ([`video::simplify`]).
    pub modes: Vec<VideoMode>,
    /// The mode in use.
    pub current: Option<VideoMode>,
}

/// The capture thread at work. Dropping it stops the thread.
pub struct Capture {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
    pub device: DeviceInfo,
}

impl Capture {
    /// Starts reading `device` in `wanted` (or the best mode it has).
    /// `wake` is called with every picture.
    pub fn start(device: DeviceInfo, wanted: Option<VideoMode>, slot: Arc<FrameSlot>, wake: Arc<dyn Fn() + Send + Sync>) -> Capture {
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status { state: State::Opening, modes: Vec::new(), current: None }));
        slot.reset();
        let thread_stop = stop.clone();
        let thread_status = status.clone();
        let thread_device = device.clone();
        std::thread::Builder::new()
            .name("captura".into())
            .spawn(move || run(thread_device, wanted, slot, wake, thread_stop, thread_status))
            .expect("no se pudo crear el hilo de captura");
        Capture { stop, status, device }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    device: DeviceInfo,
    wanted: Option<VideoMode>,
    slot: Arc<FrameSlot>,
    wake: Arc<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
) {
    let set_state = |state: State| {
        status.lock().unwrap().state = state;
        wake();
    };
    let _platform = platform_init();
    // The first retries come quickly: the previous capture of the same device
    // may still be letting go of it.
    let mut attempts = 0u32;
    while !stop.load(Ordering::Relaxed) {
        match open(&device) {
            Ok(mut source) => {
                let all = source.modes();
                let chosen = video::choose(&all, wanted.as_ref());
                {
                    let mut status = status.lock().unwrap();
                    status.modes = video::simplify(&all);
                    status.current = chosen;
                }
                let configured = match chosen {
                    Some(mode) => source.configure(&mode),
                    None => Err(tr("El dispositivo no ofrece ningún formato compatible.", "The device offers no compatible format.").into()),
                };
                match configured {
                    Ok(()) => {
                        set_state(State::Running);
                        attempts = 0;
                        while !stop.load(Ordering::Relaxed) {
                            match source.read(&slot) {
                                Ok(true) => wake(),
                                Ok(false) => {}
                                Err(error) => {
                                    set_state(State::Retrying(error));
                                    break;
                                }
                            }
                        }
                    }
                    Err(error) => set_state(State::Retrying(error)),
                }
            }
            Err(error) => set_state(State::Retrying(error)),
        }
        attempts += 1;
        let pause = if attempts < 5 { Duration::from_millis(400) } else { Duration::from_secs(2) };
        let mut waited = Duration::ZERO;
        while waited < pause && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            waited += Duration::from_millis(100);
        }
    }
}

/// Whether the test pattern is offered (for trying SharkViewer without a
/// device): with `SHARKVIEWER_DEMO=1`, and always away from Windows.
fn demo_enabled() -> bool {
    !cfg!(windows) || std::env::var_os("SHARKVIEWER_DEMO").is_some_and(|value| value == "1")
}

/// The video devices connected now.
pub fn list_devices() -> Vec<DeviceInfo> {
    #[cfg(windows)]
    let mut devices = mf::list_devices();
    #[cfg(not(windows))]
    let mut devices = Vec::new();
    if demo_enabled() {
        devices.push(demo::info());
    }
    devices
}

fn open(device: &DeviceInfo) -> Result<Box<dyn Source>, String> {
    if device.id == demo::ID {
        return Ok(Box::new(demo::Demo::new()));
    }
    #[cfg(windows)]
    {
        mf::open(device).map(|source| Box::new(source) as Box<dyn Source>)
    }
    #[cfg(not(windows))]
    {
        Err(tr("La captura de dispositivos solo funciona en Windows.", "Device capture only works on Windows.").into())
    }
}

#[cfg(windows)]
fn platform_init() -> impl Drop {
    mf::ThreadInit::new()
}

#[cfg(not(windows))]
fn platform_init() -> impl Sized {}

/// Of `devices`, the one to use when the user has not chosen: the one whose
/// name looks like a capture device, or the first.
pub fn preferred(devices: &[DeviceInfo]) -> Option<&DeviceInfo> {
    let looks_like_capture = |device: &&DeviceInfo| {
        let name = device.name.to_lowercase();
        ["capture", "captura", "elgato", "cam link", "hdmi", "avermedia", "live gamer"].iter().any(|word| name.contains(word))
    };
    devices.iter().find(looks_like_capture).or_else(|| devices.iter().find(|device| device.id != demo::ID)).or(devices.first())
}

/// Of `devices`, the one saved as `id` and `name`: the same id, or failing
/// that (plugged into another port) the same name.
pub fn find_saved<'a>(devices: &'a [DeviceInfo], id: &str, name: &str) -> Option<&'a DeviceInfo> {
    devices.iter().find(|device| device.id == id).or_else(|| devices.iter().find(|device| device.name == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> DeviceInfo {
        DeviceInfo { id: id.into(), name: name.into() }
    }

    #[test]
    fn a_capture_device_comes_before_a_webcam() {
        let devices = [device("a", "Integrated Webcam"), device("b", "Game Capture 4K S")];
        assert_eq!(preferred(&devices).map(|d| d.id.as_str()), Some("b"));
        let devices = [device(demo::ID, "Patrón"), device("a", "Integrated Webcam")];
        assert_eq!(preferred(&devices).map(|d| d.id.as_str()), Some("a"));
        assert_eq!(preferred(&[]), None);
    }

    #[test]
    fn a_saved_device_is_found_by_name_on_another_port() {
        let devices = [device("usb1", "Integrated Webcam"), device("usb2", "Game Capture 4K S")];
        assert_eq!(find_saved(&devices, "usb2", "x").map(|d| d.id.as_str()), Some("usb2"));
        assert_eq!(find_saved(&devices, "usb9", "Game Capture 4K S").map(|d| d.id.as_str()), Some("usb2"));
        assert_eq!(find_saved(&devices, "usb9", "Otra"), None);
    }

    #[test]
    fn the_test_pattern_runs_on_its_thread() {
        let slot = Arc::new(FrameSlot::default());
        let capture = Capture::start(demo::info(), None, slot.clone(), Arc::new(|| {}));
        let mut got = None;
        for _ in 0..100 {
            if let Some(frame) = slot.take() {
                got = Some(frame);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let frame = got.expect("una imagen del patrón");
        assert_eq!((frame.width, frame.height), (1920, 1080));
        assert_eq!(capture.status().state, State::Running);
    }
}
