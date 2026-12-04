//! A moving test pattern, to try SharkViewer without a capture device. It
//! offers one mode in each pixel layout, so each way of showing is exercised.

use std::time::{Duration, Instant};

use super::{DeviceInfo, Source};
use crate::frame::{Colorimetry, Frame, FrameSlot, Layout};
use crate::i18n::tr;
use crate::video::{Subtype, VideoMode};

pub const ID: &str = "sharkviewer:patron";

pub fn info() -> DeviceInfo {
    DeviceInfo { id: ID.into(), name: tr("Patrón de prueba", "Test pattern").into() }
}

pub struct Demo {
    mode: Option<VideoMode>,
    started: Instant,
    next: Instant,
}

impl Demo {
    pub fn new() -> Demo {
        let now = Instant::now();
        Demo { mode: None, started: now, next: now }
    }
}

/// Colour bars in limited-range BT.709 YUV: white, yellow, cyan, green,
/// magenta, red, blue, and the brand's turquoise.
const BARS: [(u8, u8, u8); 8] = [
    (235, 128, 128),
    (219, 16, 138),
    (188, 154, 16),
    (173, 42, 26),
    (78, 214, 230),
    (63, 102, 240),
    (32, 240, 118),
    (152, 145, 75),
];

fn yuv_at(x: u32, y: u32, width: u32, height: u32, moving: u32) -> (u8, u8, u8) {
    // A square crossing the screen, so a frozen picture is easy to spot.
    let size = height / 6;
    let left = moving % (width + size);
    let top = height / 2 - size / 2;
    if x + size >= left && x < left && y >= top && y < top + size {
        return (16, 128, 128);
    }
    if y > height * 3 / 4 {
        // A grey ramp along the bottom.
        let level = 16 + (x * 219 / width.max(1)) as u8;
        return (level, 128, 128);
    }
    BARS[(x * BARS.len() as u32 / width.max(1)) as usize]
}

impl Source for Demo {
    fn modes(&self) -> Vec<VideoMode> {
        vec![
            VideoMode { width: 1920, height: 1080, fps_num: 60, fps_den: 1, subtype: Subtype::Nv12 },
            VideoMode { width: 1280, height: 720, fps_num: 60, fps_den: 1, subtype: Subtype::Yuy2 },
            VideoMode { width: 640, height: 480, fps_num: 30, fps_den: 1, subtype: Subtype::Rgb32 },
        ]
    }

    fn configure(&mut self, mode: &VideoMode) -> Result<(), String> {
        self.mode = Some(*mode);
        self.started = Instant::now();
        self.next = self.started;
        Ok(())
    }

    fn read(&mut self, slot: &FrameSlot) -> Result<bool, String> {
        let mode = self.mode.ok_or("sin configurar")?;
        let now = Instant::now();
        if self.next > now {
            std::thread::sleep(self.next - now);
        }
        self.next += Duration::from_secs_f64(1.0 / mode.fps());

        let (width, height) = (mode.width, mode.height);
        let moving = (self.started.elapsed().as_secs_f64() * width as f64 / 3.0) as u32;
        let layout = match mode.subtype {
            Subtype::Nv12 => Layout::Nv12,
            Subtype::Yuy2 => Layout::Yuy2,
            _ => Layout::Bgrx,
        };
        let mut data = slot.buffer(layout.size(width, height));
        match layout {
            Layout::Nv12 => {
                let (luma, chroma) = data.split_at_mut((width * height) as usize);
                for y in 0..height {
                    for x in 0..width {
                        let (l, u, v) = yuv_at(x, y, width, height, moving);
                        luma[(y * width + x) as usize] = l;
                        if x % 2 == 0 && y % 2 == 0 {
                            let at = ((y / 2) * width + x) as usize;
                            chroma[at] = u;
                            chroma[at + 1] = v;
                        }
                    }
                }
            }
            Layout::Yuy2 => {
                for y in 0..height {
                    for x in (0..width).step_by(2) {
                        let (l0, u, v) = yuv_at(x, y, width, height, moving);
                        let (l1, _, _) = yuv_at(x + 1, y, width, height, moving);
                        let at = ((y * width + x) * 2) as usize;
                        data[at..at + 4].copy_from_slice(&[l0, u, l1, v]);
                    }
                }
            }
            Layout::Bgrx => {
                for y in 0..height {
                    for x in 0..width {
                        let (l, u, v) = yuv_at(x, y, width, height, moving);
                        // Plain BT.709 limited-range conversion, as the GPU does.
                        let l = (l as f32 - 16.0) / 219.0;
                        let (u, v) = ((u as f32 - 128.0) / 224.0, (v as f32 - 128.0) / 224.0);
                        let to_byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                        let r = to_byte(l + 1.5748 * v);
                        let g = to_byte(l - 0.1873 * u - 0.4681 * v);
                        let b = to_byte(l + 1.8556 * u);
                        let at = ((y * width + x) * 4) as usize;
                        data[at..at + 4].copy_from_slice(&[b, g, r, 255]);
                    }
                }
            }
        }
        slot.publish(Frame { width, height, layout, colorimetry: Colorimetry { bt709: true, full_range: false }, data });
        Ok(true)
    }
}
