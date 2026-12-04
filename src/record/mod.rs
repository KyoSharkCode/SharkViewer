//! Recording what SharkViewer shows and hears, on a thread of its own.
//!
//! The screen never waits for the recording: each picture and each block of
//! sound is copied to the recorder's thread through a short queue. If the
//! encoder falls behind, pictures for the file are dropped (and counted),
//! never pictures on screen.
//!
//! The thread keeps both tracks on the wall clock: a picture goes to the frame
//! of the moment it arrived; sound is kept continuous, with silence where it
//! was missing and trimmed where it overlapped. Without signal the last picture
//! is repeated now and then, so the file has no holes.
//!
//! The file is Matroska (MKV): if the computer stops in the middle, what was
//! recorded until then can still be played. FFmpeg does the encoding (see
//! [`encoder`]), the same build as SharkCut's.

mod encoder;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::audio::bridge::{map_channels, Resampler};
use crate::frame::{Colorimetry, Frame, Layout};
use crate::i18n::tr;

/// The sound of a recording: 48 kHz stereo, as the consoles send it.
pub const AUDIO_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: usize = 2;

/// Without a new picture for this long, the last one is written again.
const REPEAT_AFTER: Duration = Duration::from_millis(500);
/// Sound more than this early or late against the clock is corrected.
const AUDIO_TOLERANCE: u64 = AUDIO_RATE as u64 / 20; // 50 ms
/// Pictures and sound blocks waiting for the encoder, at most.
const QUEUE: usize = 90;

/// The picture of a recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoFormat {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub colorimetry: Colorimetry,
}

impl VideoFormat {
    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den.max(1) as f64
    }

    /// The frame number of the moment `elapsed` after the start.
    fn frame_at(&self, elapsed: Duration) -> i64 {
        (elapsed.as_secs_f64() * self.fps()).round() as i64
    }
}

/// What to record and where.
#[derive(Clone, Debug)]
pub struct Plan {
    pub path: PathBuf,
    pub video: VideoFormat,
    /// Record sound too.
    pub audio: bool,
    /// Bits per second for the picture.
    pub bitrate: u32,
}

/// Where the recorder's thread writes: the encoder, or a fake one in tests.
trait Sink {
    /// A picture in NV12, tightly packed, at frame `pts`.
    fn video(&mut self, nv12: &[u8], pts: i64) -> Result<(), String>;
    /// Interleaved stereo sound at 48 kHz, following the previous without gaps.
    fn audio(&mut self, samples: &[f32]) -> Result<(), String>;
    fn finish(&mut self) -> Result<(), String>;
}

enum Message {
    Video { layout: Layout, data: Vec<u8>, at: Instant },
    Audio { samples: Vec<f32>, channels: usize, rate: u32, at: Instant },
    Stop,
}

/// Hands pictures and sound to the recorder. Cheap to clone; once the
/// recording ends it does nothing.
#[derive(Clone)]
pub struct Tap {
    sender: SyncSender<Message>,
    width: u32,
    height: u32,
    dropped: Arc<AtomicU64>,
}

impl Tap {
    /// A copy of `frame` for the recording. Pictures of another size (the
    /// device changed mode) are not recorded.
    pub fn video(&self, frame: &Frame) {
        if frame.width != self.width || frame.height != self.height {
            return;
        }
        let message = Message::Video { layout: frame.layout, data: frame.data.clone(), at: Instant::now() };
        if let Err(TrySendError::Full(_)) = self.sender.try_send(message) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// A copy of a block of sound, interleaved, as the device gives it.
    pub fn audio(&self, samples: &[f32], channels: usize, rate: u32) {
        let message = Message::Audio { samples: samples.to_vec(), channels, rate, at: Instant::now() };
        // A full queue means the encoder is behind: the gap becomes silence.
        let _ = self.sender.try_send(message);
    }
}

/// A recording in progress. Stop it with [`Recorder::stop`]; dropping it
/// also stops it and finishes the file.
pub struct Recorder {
    sender: SyncSender<Message>,
    thread: Option<JoinHandle<Result<(), String>>>,
    tap: Tap,
    pub path: PathBuf,
    started: Instant,
    /// The encoder in use, as FFmpeg names it (`h264_nvenc`, `libx264`…).
    pub encoder: String,
    failure: Arc<Mutex<Option<String>>>,
}

impl Recorder {
    /// Opens the file and the encoder, and starts the thread.
    pub fn start(plan: Plan) -> Result<Recorder, String> {
        if let Some(folder) = plan.path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let (sender, receiver) = mpsc::sync_channel(QUEUE);
        let (opened_tx, opened_rx) = mpsc::channel();
        let failure = Arc::new(Mutex::new(None));
        let thread_failure = failure.clone();
        let thread_plan = plan.clone();
        let started = Instant::now();
        let thread = std::thread::Builder::new()
            .name("grabacion".into())
            .spawn(move || {
                let mut sink = match encoder::FfmpegSink::open(&thread_plan) {
                    Ok(sink) => {
                        let _ = opened_tx.send(Ok(sink.encoder_name.clone()));
                        sink
                    }
                    Err(error) => {
                        let _ = opened_tx.send(Err(error.clone()));
                        return Err(error);
                    }
                };
                let result = work(&mut sink, &receiver, thread_plan.video, thread_plan.audio, started);
                if let Err(error) = &result {
                    *thread_failure.lock().unwrap() = Some(error.clone());
                }
                result
            })
            .map_err(|e| e.to_string())?;
        let encoder = match opened_rx.recv() {
            Ok(Ok(name)) => name,
            Ok(Err(error)) => {
                let _ = thread.join();
                return Err(error);
            }
            Err(_) => return Err(tr("El grabador se cerró al empezar.", "The recorder closed on starting.").into()),
        };
        let tap = Tap { sender: sender.clone(), width: plan.video.width, height: plan.video.height, dropped: Arc::new(AtomicU64::new(0)) };
        Ok(Recorder { sender, thread: Some(thread), tap, path: plan.path, started, encoder, failure })
    }

    pub fn tap(&self) -> Tap {
        self.tap.clone()
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Pictures the encoder could not keep up with.
    pub fn dropped(&self) -> u64 {
        self.tap.dropped.load(Ordering::Relaxed)
    }

    /// Set if the recording stopped by itself (the disk filled up…).
    pub fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap().clone()
    }

    /// Ends the recording and finishes the file. Returns where it is.
    pub fn stop(mut self) -> Result<PathBuf, String> {
        self.finish()?;
        Ok(std::mem::take(&mut self.path))
    }

    fn finish(&mut self) -> Result<(), String> {
        let Some(thread) = self.thread.take() else { return Ok(()) };
        // Blocks until there is room: the stop must not be lost.
        let _ = self.sender.send(Message::Stop);
        thread.join().map_err(|_| tr("El grabador falló.", "The recorder failed.").to_string())?
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// The sound of a recording, kept continuous and on the clock.
struct AudioTrack {
    resampler: Option<(usize, u32, Resampler)>,
    mapped: Vec<f32>,
    converted: Vec<f32>,
    /// Frames written so far (at [`AUDIO_RATE`]).
    written: u64,
}

impl AudioTrack {
    fn new() -> AudioTrack {
        AudioTrack { resampler: None, mapped: Vec::new(), converted: Vec::new(), written: 0 }
    }

    /// Adds a block of sound whose last sample arrived `arrival` after the start.
    fn push(&mut self, sink: &mut dyn Sink, samples: &[f32], channels: usize, rate: u32, arrival: Duration) -> Result<(), String> {
        if channels == 0 || rate == 0 {
            return Ok(());
        }
        // To stereo at 48 kHz.
        self.mapped.clear();
        let mut frame = [0.0f32; AUDIO_CHANNELS];
        for input in samples.chunks_exact(channels) {
            map_channels(input, &mut frame);
            self.mapped.extend_from_slice(&frame);
        }
        if !matches!(self.resampler, Some((c, r, _)) if c == channels && r == rate) {
            self.resampler = Some((channels, rate, Resampler::new(AUDIO_CHANNELS, rate, AUDIO_RATE)));
        }
        let (_, _, resampler) = self.resampler.as_mut().expect("recién creado");
        self.converted.clear();
        resampler.process(&self.mapped, &mut self.converted);
        let frames = (self.converted.len() / AUDIO_CHANNELS) as u64;

        // Where the block belongs on the clock, against where the track is.
        let ends = (arrival.as_secs_f64() * AUDIO_RATE as f64) as u64;
        let begins = ends.saturating_sub(frames);
        let mut skip = 0;
        if begins > self.written + AUDIO_TOLERANCE {
            // Sound went missing (or started late): silence up to here.
            self.silence(sink, begins - self.written)?;
        } else if begins + AUDIO_TOLERANCE < self.written {
            // It overlaps what is written: the repeated part goes.
            skip = (self.written - begins).min(frames);
        }
        let block = &self.converted[skip as usize * AUDIO_CHANNELS..];
        if !block.is_empty() {
            sink.audio(block)?;
            self.written += (block.len() / AUDIO_CHANNELS) as u64;
        }
        Ok(())
    }

    fn silence(&mut self, sink: &mut dyn Sink, frames: u64) -> Result<(), String> {
        let chunk = vec![0.0f32; AUDIO_RATE as usize / 10 * AUDIO_CHANNELS];
        let mut left = frames;
        while left > 0 {
            let now = left.min((chunk.len() / AUDIO_CHANNELS) as u64);
            sink.audio(&chunk[..now as usize * AUDIO_CHANNELS])?;
            self.written += now;
            left -= now;
        }
        Ok(())
    }

    /// Fills with silence up to `until` after the start (the sound stopped).
    fn silence_until(&mut self, sink: &mut dyn Sink, until: Duration) -> Result<(), String> {
        let target = (until.as_secs_f64() * AUDIO_RATE as f64) as u64;
        if target > self.written {
            self.silence(sink, target - self.written)?;
        }
        Ok(())
    }

    fn time(&self) -> Duration {
        Duration::from_secs_f64(self.written as f64 / AUDIO_RATE as f64)
    }
}

/// The recorder's thread: takes what arrives and writes it in order.
fn work(sink: &mut dyn Sink, receiver: &Receiver<Message>, format: VideoFormat, audio: bool, started: Instant) -> Result<(), String> {
    let mut picture: Vec<u8> = Vec::new();
    let mut last_pts: Option<i64> = None;
    let mut last_picture_at: Option<Instant> = None;
    let mut track = AudioTrack::new();
    loop {
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(Message::Video { layout, data, at }) => {
                to_nv12(layout, format.width, format.height, format.colorimetry, &data, &mut picture);
                let pts = format.frame_at(at.saturating_duration_since(started));
                // Two pictures in the same frame of the file: the first stays.
                if last_pts.is_none_or(|last| pts > last) {
                    sink.video(&picture, pts)?;
                    last_pts = Some(pts);
                }
                last_picture_at = Some(at);
            }
            Ok(Message::Audio { samples, channels, rate, at }) => {
                if audio {
                    track.push(sink, &samples, channels, rate, at.saturating_duration_since(started))?;
                }
            }
            Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(started);
        // No signal: the last picture again, so the file has no holes.
        if let (Some(at), Some(last)) = (last_picture_at, last_pts) {
            if now.saturating_duration_since(at) > REPEAT_AFTER {
                let pts = format.frame_at(elapsed);
                if pts > last {
                    sink.video(&picture, pts)?;
                    last_pts = Some(pts);
                }
                last_picture_at = Some(now);
            }
        }
        // No sound arriving: silence, so the two tracks stay side by side.
        if audio && elapsed > track.time() + Duration::from_millis(500) {
            track.silence_until(sink, elapsed - Duration::from_millis(200))?;
        }
    }
    sink.finish()
}

/// Puts a picture in NV12 (what every H.264 encoder takes) into `out`.
pub fn to_nv12(layout: Layout, width: u32, height: u32, colorimetry: Colorimetry, data: &[u8], out: &mut Vec<u8>) {
    let (w, h) = (width as usize, height as usize);
    let size = Layout::Nv12.size(width, height);
    out.resize(size, 0);
    match layout {
        Layout::Nv12 => out.copy_from_slice(&data[..size]),
        Layout::Yuy2 => {
            let (luma, chroma) = out.split_at_mut(w * h);
            for y in 0..h {
                let row = &data[y * w * 2..(y + 1) * w * 2];
                for x in 0..w {
                    luma[y * w + x] = row[x * 2];
                }
            }
            // Chroma: each pair of rows becomes one, averaged.
            for y in 0..h.div_ceil(2) {
                let top = &data[2 * y * w * 2..(2 * y + 1) * w * 2];
                let bottom = if 2 * y + 1 < h { &data[(2 * y + 1) * w * 2..(2 * y + 2) * w * 2] } else { top };
                for pair in 0..w / 2 {
                    let at = pair * 4;
                    chroma[y * w + pair * 2] = (top[at + 1] as u16 + bottom[at + 1] as u16).div_ceil(2) as u8;
                    chroma[y * w + pair * 2 + 1] = (top[at + 3] as u16 + bottom[at + 3] as u16).div_ceil(2) as u8;
                }
            }
        }
        Layout::Bgrx => {
            // To YUV as the colorimetry says (BT.709 or 601, limited or full range).
            let (kr, kb) = if colorimetry.bt709 { (0.2126, 0.0722) } else { (0.299, 0.114) };
            let kg = 1.0 - kr - kb;
            let (y_scale, y_offset, c_scale) = if colorimetry.full_range { (255.0, 0.0, 255.0) } else { (219.0, 16.0, 224.0) };
            let pixel = |x: usize, y: usize| {
                let at = (y * w + x) * 4;
                (data[at + 2] as f32 / 255.0, data[at + 1] as f32 / 255.0, data[at] as f32 / 255.0)
            };
            let (luma, chroma) = out.split_at_mut(w * h);
            for y in 0..h {
                for x in 0..w {
                    let (r, g, b) = pixel(x, y);
                    luma[y * w + x] = (y_offset + y_scale * (kr * r + kg * g + kb * b)).round().clamp(0.0, 255.0) as u8;
                }
            }
            for y in 0..h.div_ceil(2) {
                for pair in 0..w / 2 {
                    let mut sum = (0.0, 0.0, 0.0);
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (r, g, b) = pixel(pair * 2 + dx, (y * 2 + dy).min(h - 1));
                        sum = (sum.0 + r / 4.0, sum.1 + g / 4.0, sum.2 + b / 4.0);
                    }
                    let (r, g, b) = sum;
                    let luma = kr * r + kg * g + kb * b;
                    let u = (b - luma) / (2.0 * (1.0 - kb));
                    let v = (r - luma) / (2.0 * (1.0 - kr));
                    chroma[y * w + pair * 2] = (128.0 + c_scale * u).round().clamp(0.0, 255.0) as u8;
                    chroma[y * w + pair * 2 + 1] = (128.0 + c_scale * v).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// The name of a new recording: `SharkViewer 2026-12-04 15-30-12.mkv`.
pub fn file_name(time: LocalTime) -> String {
    format!(
        "SharkViewer {:04}-{:02}-{:02} {:02}-{:02}-{:02}.mkv",
        time.year, time.month, time.day, time.hour, time.minute, time.second
    )
}

/// A date and time on the user's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    pub fn now() -> LocalTime {
        #[cfg(windows)]
        {
            // SAFETY: a call without arguments that only reads the clock.
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            LocalTime { year: t.wYear, month: t.wMonth as u8, day: t.wDay as u8, hour: t.wHour as u8, minute: t.wMinute as u8, second: t.wSecond as u8 }
        }
        #[cfg(not(windows))]
        {
            // Away from Windows, UTC is close enough for a file name.
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            Self::from_unix(secs)
        }
    }

    /// From seconds since 1970 (UTC).
    pub fn from_unix(secs: u64) -> LocalTime {
        let days = (secs / 86_400) as i64;
        let rest = secs % 86_400;
        // Civil date from days (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as u16;
        LocalTime { year, month, day, hour: (rest / 3600) as u8, minute: (rest / 60 % 60) as u8, second: (rest % 60) as u8 }
    }
}

/// Where recordings go unless the user chose: `Videos\SharkViewer`.
pub fn default_folder() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    videos_folder().unwrap_or_else(|| home.join("Videos")).join("SharkViewer")
}

/// The user's Videos folder, as Windows knows it (it may have been moved).
#[cfg(windows)]
fn videos_folder() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the path is allocated by the call and freed here.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

#[cfg(not(windows))]
fn videos_folder() -> Option<PathBuf> {
    None
}

/// A new recording's path in `folder`, never one that exists.
pub fn new_path(folder: &Path) -> PathBuf {
    free_path(folder, &file_name(LocalTime::now()))
}

/// `name` in `folder`, or `name (2)`, `name (3)`… if it is taken.
fn free_path(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    if !path.exists() {
        return path;
    }
    let stem = name.trim_end_matches(".mkv");
    (2..).map(|n| folder.join(format!("{stem} ({n}).mkv"))).find(|p| !p.exists()).expect("siempre hay un nombre libre")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sink that remembers what it was given.
    #[derive(Default)]
    struct Fake {
        pictures: Vec<i64>,
        sound: usize,
        finished: bool,
    }

    impl Sink for Fake {
        fn video(&mut self, nv12: &[u8], pts: i64) -> Result<(), String> {
            assert_eq!(nv12.len(), Layout::Nv12.size(4, 2));
            self.pictures.push(pts);
            Ok(())
        }
        fn audio(&mut self, samples: &[f32]) -> Result<(), String> {
            assert_eq!(samples.len() % AUDIO_CHANNELS, 0);
            self.sound += samples.len() / AUDIO_CHANNELS;
            Ok(())
        }
        fn finish(&mut self) -> Result<(), String> {
            self.finished = true;
            Ok(())
        }
    }

    const FORMAT: VideoFormat = VideoFormat { width: 4, height: 2, fps_num: 60, fps_den: 1, colorimetry: Colorimetry { bt709: true, full_range: false } };

    #[test]
    fn pictures_go_to_their_frame_once() {
        let (sender, receiver) = mpsc::sync_channel(16);
        let start = Instant::now();
        let picture = |ms: u64| Message::Video { layout: Layout::Nv12, data: vec![16; 12], at: start + Duration::from_millis(ms) };
        for ms in [0, 17, 20, 50] {
            sender.send(picture(ms)).unwrap();
        }
        sender.send(Message::Stop).unwrap();
        let mut sink = Fake::default();
        work(&mut sink, &receiver, FORMAT, false, start).unwrap();
        // 17 and 20 ms both fall in frame 1: only the first is kept.
        assert_eq!(sink.pictures, [0, 1, 3]);
        assert!(sink.finished);
    }

    #[test]
    fn sound_stays_on_the_clock() {
        let mut sink = Fake::default();
        let mut track = AudioTrack::new();
        let block = vec![0.1f32; 480 * 2];
        // Ten blocks of 10 ms at 48 kHz, on time.
        for i in 1..=10u64 {
            track.push(&mut sink, &block, 2, 48_000, Duration::from_millis(i * 10)).unwrap();
        }
        assert_eq!(sink.sound, 4_800);
        // Then nothing for 200 ms: the next block comes after silence.
        track.push(&mut sink, &block, 2, 48_000, Duration::from_millis(310)).unwrap();
        assert_eq!(sink.sound as u64, 310 * 48);
        // A block that repeats only what is already written goes entirely.
        track.push(&mut sink, &block, 2, 48_000, Duration::from_millis(250)).unwrap();
        assert_eq!(sink.sound as u64, 310 * 48);
        // A 100 ms block that overlaps 62.5 ms of it: only the new part.
        let long = vec![0.1f32; 4_800 * 2];
        let ends = (310 * 48 + 1_800) as f64 / 48_000.0;
        track.push(&mut sink, &long, 2, 48_000, Duration::from_secs_f64(ends)).unwrap();
        assert_eq!(sink.sound as u64, 310 * 48 + 1_800);
    }

    #[test]
    fn other_rates_and_channels_become_48_khz_stereo() {
        let mut sink = Fake::default();
        let mut track = AudioTrack::new();
        // 100 ms of 44.1 kHz mono, in 10 ms blocks.
        let block = vec![0.2f32; 441];
        for i in 1..=10u64 {
            track.push(&mut sink, &block, 1, 44_100, Duration::from_millis(i * 10)).unwrap();
        }
        assert!((sink.sound as i64 - 4_800).abs() <= 2, "{}", sink.sound);
    }

    #[test]
    fn yuy2_and_bgrx_become_the_same_nv12() {
        // A 4 × 2 grey picture, in each layout.
        let yuy2 = [126u8, 128, 126, 128].repeat(4);
        let bgrx = [128u8, 128, 128, 255].repeat(8);
        let colorimetry = Colorimetry { bt709: true, full_range: false };
        let (mut a, mut b) = (Vec::new(), Vec::new());
        to_nv12(Layout::Yuy2, 4, 2, colorimetry, &yuy2, &mut a);
        to_nv12(Layout::Bgrx, 4, 2, colorimetry, &bgrx, &mut b);
        assert_eq!(a.len(), 12);
        assert_eq!(a, b);
        assert_eq!(&a[8..], &[128, 128, 128, 128]);
    }

    #[test]
    fn file_names_carry_the_date() {
        let time = LocalTime::from_unix(1_796_398_212); // 2026-12-04 15:30:12 UTC
        assert_eq!(time, LocalTime { year: 2026, month: 12, day: 4, hour: 15, minute: 30, second: 12 });
        assert_eq!(file_name(time), "SharkViewer 2026-12-04 15-30-12.mkv");
        assert_eq!(LocalTime::from_unix(0), LocalTime { year: 1970, month: 1, day: 1, hour: 0, minute: 0, second: 0 });
    }

    #[test]
    fn a_new_path_never_overwrites() {
        let folder = std::env::temp_dir().join(format!("sharkviewer-prueba-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = free_path(&folder, "SharkViewer 2026-12-04 15-30-12.mkv");
        std::fs::write(&first, b"x").unwrap();
        let second = free_path(&folder, "SharkViewer 2026-12-04 15-30-12.mkv");
        assert_ne!(first, second);
        assert!(second.to_string_lossy().ends_with("(2).mkv"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn records_a_playable_file() {
        let folder = std::env::temp_dir().join(format!("sharkviewer-grabacion-{}", std::process::id()));
        let path = folder.join("prueba.mkv");
        let video = VideoFormat { width: 320, height: 240, fps_num: 30, fps_den: 1, colorimetry: Colorimetry { bt709: true, full_range: false } };
        let recorder = Recorder::start(Plan { path: path.clone(), video, audio: true, bitrate: 2_000_000 }).expect("abre el codificador");
        let tap = recorder.tap();
        // One second: 30 moving pictures and a 440 Hz tone in 10 ms blocks.
        let start = Instant::now();
        let mut phase = 0.0f32;
        for tick in 0..100u32 {
            if tick % 10 < 3 && tick * 3 / 10 < 30 {
                let n = tick * 3 / 10;
                let mut data = vec![128u8; Layout::Nv12.size(320, 240)];
                data[..320 * 240].iter_mut().enumerate().for_each(|(i, y)| *y = ((i as u32 % 320 + n * 8) % 220 + 16) as u8);
                tap.video(&Frame { width: 320, height: 240, layout: Layout::Nv12, colorimetry: video.colorimetry, data });
            }
            let block: Vec<f32> = (0..480)
                .flat_map(|_| {
                    phase += 440.0 / 48_000.0 * std::f32::consts::TAU;
                    let s = phase.sin() * 0.3;
                    [s, s]
                })
                .collect();
            tap.audio(&block, 2, 48_000);
            let next = start + Duration::from_millis(10 * (tick as u64 + 1));
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        let encoder = recorder.encoder.clone();
        let saved = recorder.stop().expect("cierra el archivo");
        assert_eq!(saved, path);
        let size = std::fs::metadata(&path).expect("el archivo existe").len();
        assert!(size > 10_000, "{size} bytes");
        eprintln!("grabado con {encoder}: {size} bytes");

        // With ffprobe at hand, what is inside.
        if let Ok(probe) = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_name,width,height:format=duration", "-of", "default=nw=1"])
            .arg(&path)
            .output()
        {
            let text = String::from_utf8_lossy(&probe.stdout).to_string();
            eprintln!("{text}");
            assert!(text.contains("codec_name=h264"), "{text}");
            assert!(text.contains("codec_name=aac"), "{text}");
            assert!(text.contains("width=320") && text.contains("height=240"), "{text}");
            let duration: f64 = text.lines().find_map(|l| l.strip_prefix("duration=")).and_then(|d| d.parse().ok()).unwrap_or(0.0);
            assert!((0.9..1.3).contains(&duration), "duración {duration}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
