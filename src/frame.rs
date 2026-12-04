//! The pictures on their way from the capture thread to the screen.
//!
//! Only the newest picture matters: if the screen has not shown the last one
//! when the next arrives, the old one is dropped. Waiting for it would only
//! add delay, and that is what this program is about avoiding.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::record::Tap;

/// How the bytes of a [`Frame`] are laid out (always tightly, row after row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Luma plane (`width × height` bytes), then the interleaved chroma plane
    /// (`width × height / 2` bytes).
    Nv12,
    /// `Y0 U Y1 V` for every two pixels: `width × 2` bytes a row.
    Yuy2,
    /// `B G R X`: `width × 4` bytes a row.
    Bgrx,
}

impl Layout {
    /// Bytes a picture of this size takes.
    pub fn size(self, width: u32, height: u32) -> usize {
        let (width, height) = (width as usize, height as usize);
        match self {
            Layout::Nv12 => width * height + width * height.div_ceil(2),
            Layout::Yuy2 => width * 2 * height,
            Layout::Bgrx => width * 4 * height,
        }
    }
}

/// How YUV values turn into colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colorimetry {
    /// BT.709 (HD) rather than BT.601 (SD).
    pub bt709: bool,
    /// Values use 0–255 rather than 16–235.
    pub full_range: bool,
}

impl Colorimetry {
    /// What a picture of this height usually is when the device does not say.
    pub fn guess(height: u32) -> Colorimetry {
        Colorimetry { bt709: height >= 720, full_range: false }
    }
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub layout: Layout,
    pub colorimetry: Colorimetry,
    pub data: Vec<u8>,
}

/// Where the capture thread leaves pictures and the screen takes them.
#[derive(Default)]
pub struct FrameSlot {
    latest: Mutex<Option<Frame>>,
    /// Buffers already shown, to fill again instead of allocating.
    spare: Mutex<Vec<Vec<u8>>>,
    meter: Mutex<Meter>,
    /// Pictures per second arriving, × 100.
    fps_hundredths: AtomicU32,
    /// Size of the last picture: `width << 32 | height`.
    size: AtomicU64,
    /// Colorimetry of the last picture.
    colorimetry: Mutex<Option<Colorimetry>>,
    /// While recording, where a copy of each picture goes.
    tap: Mutex<Option<Tap>>,
}

#[derive(Default)]
struct Meter {
    window_start: Option<Instant>,
    count: u32,
    last_arrival: Option<Instant>,
}

impl FrameSlot {
    /// A buffer of `len` bytes to fill with the next picture.
    pub fn buffer(&self, len: usize) -> Vec<u8> {
        let mut buffer = self.spare.lock().unwrap().pop().unwrap_or_default();
        buffer.resize(len, 0);
        buffer
    }

    /// Gives back the buffer of a picture already shown.
    pub fn recycle(&self, buffer: Vec<u8>) {
        let mut spare = self.spare.lock().unwrap();
        if spare.len() < 3 {
            spare.push(buffer);
        }
    }

    /// Leaves a new picture, replacing one not shown yet.
    pub fn publish(&self, frame: Frame) {
        self.size.store((frame.width as u64) << 32 | frame.height as u64, Ordering::Relaxed);
        *self.colorimetry.lock().unwrap() = Some(frame.colorimetry);
        if let Some(tap) = &*self.tap.lock().unwrap() {
            tap.video(&frame);
        }
        let replaced = self.latest.lock().unwrap().replace(frame);
        if let Some(old) = replaced {
            self.recycle(old.data);
        }
        self.count(Instant::now());
    }

    fn count(&self, now: Instant) {
        let mut meter = self.meter.lock().unwrap();
        meter.last_arrival = Some(now);
        // Pictures are counted after the one that opens the window.
        let Some(start) = meter.window_start else {
            meter.window_start = Some(now);
            return;
        };
        meter.count += 1;
        let elapsed = now.duration_since(start);
        if elapsed >= Duration::from_millis(500) {
            let fps = meter.count as f64 / elapsed.as_secs_f64();
            self.fps_hundredths.store((fps * 100.0).round() as u32, Ordering::Relaxed);
            meter.window_start = Some(now);
            meter.count = 0;
        }
    }

    /// The newest picture, if one arrived since the last call.
    pub fn take(&self) -> Option<Frame> {
        self.latest.lock().unwrap().take()
    }

    /// Size of the last picture that arrived.
    pub fn picture_size(&self) -> Option<(u32, u32)> {
        let size = self.size.load(Ordering::Relaxed);
        (size != 0).then_some(((size >> 32) as u32, size as u32))
    }

    /// Colorimetry of the last picture that arrived.
    pub fn colorimetry(&self) -> Option<Colorimetry> {
        *self.colorimetry.lock().unwrap()
    }

    /// Sends a copy of every picture to `tap` (a recording), or stops.
    pub fn set_tap(&self, tap: Option<Tap>) {
        *self.tap.lock().unwrap() = tap;
    }

    /// Pictures per second arriving lately; zero when they stopped.
    pub fn fps(&self) -> f64 {
        if self.since_last().is_none_or(|since| since > Duration::from_secs(1)) {
            return 0.0;
        }
        self.fps_hundredths.load(Ordering::Relaxed) as f64 / 100.0
    }

    /// Time since the last picture arrived; `None` if none ever did.
    pub fn since_last(&self) -> Option<Duration> {
        self.meter.lock().unwrap().last_arrival.map(|at| at.elapsed())
    }

    /// Forgets everything: a new device or mode is starting.
    pub fn reset(&self) {
        if let Some(old) = self.latest.lock().unwrap().take() {
            self.recycle(old.data);
        }
        *self.meter.lock().unwrap() = Meter::default();
        self.fps_hundredths.store(0, Ordering::Relaxed);
        self.size.store(0, Ordering::Relaxed);
        *self.colorimetry.lock().unwrap() = None;
    }
}

/// Copies `rows` rows of `row_bytes` bytes, `pitch` bytes apart in `source`
/// (negative for pictures stored bottom-up), tightly into `target`.
///
/// # Safety
/// `source` must point at the first row to copy, and every row
/// `source + i × pitch` for `i < rows` must be readable for `row_bytes` bytes.
pub unsafe fn copy_rows(target: &mut [u8], source: *const u8, pitch: isize, row_bytes: usize, rows: usize) {
    assert!(target.len() >= row_bytes * rows, "destino demasiado pequeño");
    for row in 0..rows {
        // SAFETY: the caller guarantees each row is readable.
        let line = unsafe { std::slice::from_raw_parts(source.offset(pitch * row as isize), row_bytes) };
        target[row * row_bytes..(row + 1) * row_bytes].copy_from_slice(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32) -> Frame {
        let layout = Layout::Nv12;
        Frame { width, height, layout, colorimetry: Colorimetry::guess(height), data: vec![0; layout.size(width, height)] }
    }

    #[test]
    fn sizes_of_each_layout() {
        assert_eq!(Layout::Nv12.size(1920, 1080), 1920 * 1080 * 3 / 2);
        assert_eq!(Layout::Yuy2.size(1920, 1080), 1920 * 1080 * 2);
        assert_eq!(Layout::Bgrx.size(4, 2), 32);
    }

    #[test]
    fn only_the_newest_picture_is_kept() {
        let slot = FrameSlot::default();
        assert!(slot.take().is_none());
        slot.publish(frame(4, 2));
        slot.publish(frame(8, 4));
        let newest = slot.take().expect("una imagen");
        assert_eq!((newest.width, newest.height), (8, 4));
        assert!(slot.take().is_none());
        assert_eq!(slot.picture_size(), Some((8, 4)));
        // The replaced picture's buffer is reused.
        assert_eq!(slot.buffer(3).len(), 3);
    }

    #[test]
    fn rows_are_copied_tightly_also_bottom_up() {
        let source = [1u8, 2, 0, 0, 3, 4, 0, 0];
        let mut target = [0u8; 4];
        unsafe { copy_rows(&mut target, source.as_ptr(), 4, 2, 2) };
        assert_eq!(target, [1, 2, 3, 4]);
        unsafe { copy_rows(&mut target, source.as_ptr().add(4), -4, 2, 2) };
        assert_eq!(target, [3, 4, 1, 2]);
    }

    #[test]
    fn the_meter_counts_pictures_per_second() {
        let slot = FrameSlot::default();
        let start = Instant::now();
        for i in 0..=30 {
            slot.count(start + Duration::from_millis(i * 1000 / 60));
        }
        let fps = slot.fps_hundredths.load(Ordering::Relaxed) as f64 / 100.0;
        assert!((fps - 60.0).abs() < 1.0, "{fps}");
    }
}
