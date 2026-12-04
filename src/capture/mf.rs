//! Capture through Media Foundation, the way Windows itself reads cameras and
//! capture devices (UVC: the Elgato 4K S, Cam Link, webcams…).
//!
//! The source reader is asked for low latency and, whenever the device sends
//! an uncompressed format, for that same format: no conversion in between,
//! the GPU turns it into colour.

use windows::core::{Interface, GUID, HSTRING, PWSTR};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};

use super::{DeviceInfo, Source};
use crate::frame::{copy_rows, Colorimetry, Frame, FrameSlot, Layout};
use crate::i18n::{tr, trf};
use crate::video::{Subtype, VideoMode};

const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// COM and Media Foundation for the current thread, for as long as it lives.
pub struct ThreadInit {
    com: bool,
    mf: bool,
}

impl ThreadInit {
    pub fn new() -> ThreadInit {
        // SAFETY: paired with the calls in `drop`, on the same thread.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mf = MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok();
            ThreadInit { com, mf }
        }
    }
}

impl Drop for ThreadInit {
    fn drop(&mut self) {
        // SAFETY: undoes what `new` did, on the same thread.
        unsafe {
            if self.mf {
                let _ = MFShutdown();
            }
            if self.com {
                CoUninitialize();
            }
        }
    }
}

fn describe(error: &windows::core::Error) -> String {
    format!("{} (0x{:08X})", error.message().trim(), error.code().0 as u32)
}

fn attributes(count: u32) -> windows::core::Result<IMFAttributes> {
    let mut attributes = None;
    // SAFETY: the out pointer is valid; the result is checked.
    unsafe { MFCreateAttributes(&mut attributes, count)? };
    attributes.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))
}

fn string(activate: &IMFActivate, key: &GUID) -> Option<String> {
    let mut value = PWSTR::null();
    let mut length = 0u32;
    // SAFETY: the string is allocated by the call and freed here.
    unsafe {
        activate.GetAllocatedString(key, &mut value, &mut length).ok()?;
        let text = value.to_string().ok();
        CoTaskMemFree(Some(value.0 as *const _));
        text
    }
}

fn enumerate() -> windows::core::Result<Vec<(DeviceInfo, IMFActivate)>> {
    let filter = attributes(1)?;
    // SAFETY: plain COM calls; the array is released below, each element by
    // dropping it.
    unsafe {
        filter.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        let mut array: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFEnumDeviceSources(&filter, &mut array, &mut count)?;
        let mut devices = Vec::new();
        if !array.is_null() {
            for i in 0..count as usize {
                let Some(activate) = std::ptr::read(array.add(i)) else { continue };
                let id = string(&activate, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK);
                let name = string(&activate, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
                if let (Some(id), Some(name)) = (id, name) {
                    devices.push((DeviceInfo { id, name }, activate));
                }
            }
            CoTaskMemFree(Some(array as *const _));
        }
        Ok(devices)
    }
}

/// Video devices connected now. Runs on a thread of its own so COM is set up
/// the way Media Foundation wants it, whatever the calling thread did.
pub fn list_devices() -> Vec<DeviceInfo> {
    std::thread::spawn(|| {
        let _init = ThreadInit::new();
        enumerate().map(|devices| devices.into_iter().map(|(info, _)| info).collect()).unwrap_or_default()
    })
    .join()
    .unwrap_or_default()
}

fn create_source(id: &str) -> windows::core::Result<IMFMediaSource> {
    let wanted = attributes(2)?;
    // SAFETY: plain COM calls with valid arguments.
    unsafe {
        wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        wanted.SetString(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &HSTRING::from(id))?;
        MFCreateDeviceSource(&wanted)
    }
}

/// An open device.
pub struct MfSource {
    reader: IMFSourceReader,
    /// Every native mode, with the media type that asks for it.
    native: Vec<(VideoMode, IMFMediaType)>,
    output: Option<Output>,
    _source: IMFMediaSource,
}

/// What the reader hands out, once configured.
#[derive(Clone, Copy)]
struct Output {
    width: u32,
    height: u32,
    layout: Layout,
    /// Bytes between rows when the buffer does not say (negative: bottom-up).
    stride: i32,
    colorimetry: Colorimetry,
}

pub fn open(device: &DeviceInfo) -> Result<MfSource, String> {
    let not_found = || trf("No encuentro «{}». ¿Está conectado?", "Can't find “{}”. Is it plugged in?", &[&device.name]);
    // By its link; if it changed (another USB port), by its name.
    let source = match create_source(&device.id) {
        Ok(source) => source,
        Err(_) => {
            let devices = enumerate().map_err(|e| describe(&e))?;
            let found = devices.iter().find(|(info, _)| info.name == device.name).ok_or_else(not_found)?;
            create_source(&found.0.id).map_err(|e| trf("No se pudo abrir «{}»: {}", "Could not open “{}”: {}", &[&device.name, &describe(&e)]))?
        }
    };
    open_reader(source).map_err(|e| trf("No se pudo abrir «{}»: {}", "Could not open “{}”: {}", &[&device.name, &describe(&e)]))
}

fn open_reader(source: IMFMediaSource) -> windows::core::Result<MfSource> {
    let settings = attributes(1)?;
    // SAFETY: plain COM calls with valid arguments.
    unsafe {
        // Hand each picture over as soon as it arrives, without queueing. (For
        // Motion JPEG the reader loads Windows' decoder by itself.)
        settings.SetUINT32(&MF_LOW_LATENCY, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, &settings)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(VIDEO_STREAM, true)?;

        let mut native = Vec::new();
        for index in 0.. {
            let Ok(media_type) = reader.GetNativeMediaType(VIDEO_STREAM, index) else { break };
            if let Some(mode) = mode_of(&media_type) {
                native.push((mode, media_type));
            }
        }
        Ok(MfSource { reader, native, output: None, _source: source })
    }
}

fn subtype_of(media_type: &IMFMediaType) -> Option<Subtype> {
    // SAFETY: reads an attribute.
    let guid = unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }.ok()?;
    Some(Subtype::from_fourcc(guid.data1))
}

fn split(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

fn mode_of(media_type: &IMFMediaType) -> Option<VideoMode> {
    let subtype = subtype_of(media_type)?;
    // SAFETY: reads attributes.
    let (size, rate) = unsafe { (media_type.GetUINT64(&MF_MT_FRAME_SIZE).ok()?, media_type.GetUINT64(&MF_MT_FRAME_RATE).ok()?) };
    let (width, height) = split(size);
    let (fps_num, fps_den) = split(rate);
    Some(VideoMode { width, height, fps_num, fps_den, subtype })
}

fn output_of(media_type: &IMFMediaType) -> Result<Output, String> {
    let mode = mode_of(media_type).ok_or("tipo de vídeo sin tamaño")?;
    let layout = match mode.subtype {
        Subtype::Nv12 => Layout::Nv12,
        Subtype::Yuy2 => Layout::Yuy2,
        Subtype::Rgb32 => Layout::Bgrx,
        other => return Err(trf("Formato de salida inesperado: {}", "Unexpected output format: {}", &[&other.code()])),
    };
    let row_bytes = match layout {
        Layout::Nv12 => mode.width,
        Layout::Yuy2 => mode.width * 2,
        Layout::Bgrx => mode.width * 4,
    } as i32;
    // SAFETY: reads attributes.
    let (stride, matrix, range) = unsafe {
        (
            media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE).ok().map(|value| value as i32),
            media_type.GetUINT32(&MF_MT_YUV_MATRIX).ok(),
            media_type.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).ok(),
        )
    };
    let mut colorimetry = Colorimetry::guess(mode.height);
    match matrix {
        Some(m) if m == MFVideoTransferMatrix_BT709.0 as u32 => colorimetry.bt709 = true,
        Some(m) if m == MFVideoTransferMatrix_BT601.0 as u32 => colorimetry.bt709 = false,
        _ => {}
    }
    if range == Some(MFNominalRange_0_255.0 as u32) {
        colorimetry.full_range = true;
    }
    Ok(Output {
        width: mode.width,
        height: mode.height,
        layout,
        stride: stride.filter(|s| s.unsigned_abs() >= row_bytes.unsigned_abs()).unwrap_or(row_bytes),
        colorimetry,
    })
}

impl MfSource {
    fn set_output(&mut self, media_type: &IMFMediaType) -> windows::core::Result<()> {
        // SAFETY: plain COM call.
        unsafe { self.reader.SetCurrentMediaType(VIDEO_STREAM, None, media_type) }
    }

    fn refresh_output(&mut self) -> Result<(), String> {
        // SAFETY: plain COM call.
        let current = unsafe { self.reader.GetCurrentMediaType(VIDEO_STREAM) }.map_err(|e| describe(&e))?;
        self.output = Some(output_of(&current)?);
        Ok(())
    }

    /// Asks the reader to decode into `subtype` (for Motion JPEG).
    fn decode_into(&mut self, mode: &VideoMode, subtype: &GUID) -> windows::core::Result<()> {
        // SAFETY: plain COM calls with valid arguments.
        unsafe {
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, subtype)?;
            wanted.SetUINT64(&MF_MT_FRAME_SIZE, (mode.width as u64) << 32 | mode.height as u64)?;
            wanted.SetUINT64(&MF_MT_FRAME_RATE, (mode.fps_num as u64) << 32 | mode.fps_den as u64)?;
            self.set_output(&wanted)
        }
    }
}

impl Source for MfSource {
    fn modes(&self) -> Vec<VideoMode> {
        self.native.iter().map(|(mode, _)| *mode).collect()
    }

    fn configure(&mut self, mode: &VideoMode) -> Result<(), String> {
        let native = self
            .native
            .iter()
            .find(|(offered, _)| offered == mode)
            .map(|(_, media_type)| media_type.clone())
            .ok_or_else(|| tr("El dispositivo ya no ofrece ese formato.", "The device no longer offers that format.").to_string())?;
        self.set_output(&native).map_err(|e| describe(&e))?;
        if mode.subtype == Subtype::Mjpg {
            // Decoded by Windows: NV12 if it can, YUY2 otherwise, RGB as a last resort.
            let decoded = [MFVideoFormat_NV12, MFVideoFormat_YUY2, MFVideoFormat_RGB32]
                .iter()
                .any(|subtype| self.decode_into(mode, subtype).is_ok());
            if !decoded {
                return Err(tr("Windows no puede descomprimir este formato (MJPG).", "Windows can't decode this format (MJPG).").into());
            }
        }
        self.refresh_output()
    }

    fn read(&mut self, slot: &FrameSlot) -> Result<bool, String> {
        let mut flags = 0u32;
        let mut timestamp = 0i64;
        let mut sample: Option<IMFSample> = None;
        // SAFETY: the out pointers are valid for the call.
        unsafe { self.reader.ReadSample(VIDEO_STREAM, 0, None, Some(&mut flags), Some(&mut timestamp), Some(&mut sample)) }
            .map_err(|e| trf("Se perdió la conexión con el dispositivo: {}", "Lost the connection with the device: {}", &[&describe(&e)]))?;
        let flag = |f: MF_SOURCE_READER_FLAG| flags & f.0 as u32 != 0;
        if flag(MF_SOURCE_READERF_ERROR) {
            return Err(tr("El dispositivo dejó de responder.", "The device stopped responding.").into());
        }
        if flag(MF_SOURCE_READERF_ENDOFSTREAM) {
            return Err(tr("El dispositivo dejó de enviar imagen.", "The device stopped sending video.").into());
        }
        if flag(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) || self.output.is_none() {
            self.refresh_output()?;
        }
        let (Some(sample), Some(output)) = (sample, self.output) else { return Ok(false) };
        // SAFETY: plain COM calls; the buffer is locked while it is read.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().map_err(|e| describe(&e))?;
            let mut data = slot.buffer(output.layout.size(output.width, output.height));
            let copied = if let Ok(buffer2d) = buffer.cast::<IMF2DBuffer>() {
                let mut scanline0 = std::ptr::null_mut();
                let mut pitch = 0i32;
                match buffer2d.Lock2D(&mut scanline0, &mut pitch) {
                    Ok(()) => {
                        copy_picture(&mut data, scanline0, pitch as isize, &output);
                        let _ = buffer2d.Unlock2D();
                        true
                    }
                    Err(_) => false,
                }
            } else {
                false
            };
            let copied = copied || {
                let mut start = std::ptr::null_mut();
                let mut length = 0u32;
                match buffer.Lock(&mut start, None, Some(&mut length)) {
                    Ok(()) => {
                        let ok = copy_contiguous(&mut data, start, length as usize, &output);
                        let _ = buffer.Unlock();
                        ok
                    }
                    Err(_) => false,
                }
            };
            if !copied {
                slot.recycle(data);
                return Ok(false);
            }
            slot.publish(Frame { width: output.width, height: output.height, layout: output.layout, colorimetry: output.colorimetry, data });
        }
        Ok(true)
    }
}

fn row_bytes(output: &Output) -> usize {
    match output.layout {
        Layout::Nv12 => output.width as usize,
        Layout::Yuy2 => output.width as usize * 2,
        Layout::Bgrx => output.width as usize * 4,
    }
}

/// Copies a picture whose first row is at `first` and rows `pitch` apart.
///
/// # Safety
/// The whole picture must be readable at those addresses.
unsafe fn copy_picture(target: &mut [u8], first: *const u8, pitch: isize, output: &Output) {
    let (row, height) = (row_bytes(output), output.height as usize);
    // SAFETY: as the caller guarantees.
    unsafe {
        copy_rows(&mut target[..row * height], first, pitch, row, height);
        if output.layout == Layout::Nv12 {
            // The chroma plane follows the luma plane, with the same pitch.
            let chroma = first.offset(pitch * height as isize);
            copy_rows(&mut target[row * height..], chroma, pitch, row, height.div_ceil(2));
        }
    }
}

/// Copies a picture from a plain buffer of `length` bytes, using the stride
/// of the media type. `false` if the buffer is too short for it.
///
/// # Safety
/// `start` must be readable for `length` bytes.
unsafe fn copy_contiguous(target: &mut [u8], start: *const u8, length: usize, output: &Output) -> bool {
    let pitch = output.stride as isize;
    let rows = match output.layout {
        Layout::Nv12 => output.height as usize + (output.height as usize).div_ceil(2),
        _ => output.height as usize,
    };
    if length < pitch.unsigned_abs() * rows.saturating_sub(1) + row_bytes(output) {
        return false;
    }
    // SAFETY: the length was checked above. Bottom-up pictures start at their last row.
    unsafe {
        if pitch < 0 {
            let first = start.add(pitch.unsigned_abs() * (output.height as usize - 1));
            copy_picture(target, first, pitch, output);
        } else {
            copy_picture(target, start, pitch, output);
        }
    }
    true
}
