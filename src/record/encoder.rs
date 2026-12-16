//! Encoding with FFmpeg: H.264 and AAC in a Matroska file.
//!
//! The video encoder is the first that opens of NVIDIA, AMD and Intel's
//! (with the settings SharkCut uses) and, failing those, x264 on the
//! processor. On Windows FFmpeg is the same build SharkCut ships (see the
//! README), on Linux the system's.

use std::ffi::{CStr, CString};
use std::ptr;

use ffmpeg_sys_next::*;

use super::{Plan, Sink, AUDIO_CHANNELS, AUDIO_RATE};
use crate::i18n::tr;

/// The video encoders to try, best first.
const VIDEO_ENCODERS: [&str; 4] = ["h264_nvenc", "h264_amf", "h264_qsv", "libx264"];

fn error_text(code: i32) -> String {
    let mut buffer = [0 as libc::c_char; 256];
    // SAFETY: the buffer is large enough and NUL-terminated by FFmpeg.
    unsafe {
        av_strerror(code, buffer.as_mut_ptr(), buffer.len());
        CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned()
    }
}

fn check(code: i32, what: &str) -> Result<i32, String> {
    if code < 0 {
        Err(format!("{what}: {}", error_text(code)))
    } else {
        Ok(code)
    }
}

fn c(text: &str) -> CString {
    CString::new(text).expect("sin NUL")
}

/// Sets an option of an encoder's private settings, ignoring unknown ones.
unsafe fn option(context: *mut AVCodecContext, name: &str, value: &str) {
    // SAFETY: the context is valid; the strings live through the call.
    unsafe {
        av_opt_set((*context).priv_data, c(name).as_ptr(), c(value).as_ptr(), 0);
    }
}

struct Encoder {
    context: *mut AVCodecContext,
    stream: *mut AVStream,
    frame: *mut AVFrame,
}

pub(super) struct FfmpegSink {
    format: *mut AVFormatContext,
    video: Encoder,
    /// The encoder takes NV12 (true) or YUV 4:2:0 in three planes.
    video_nv12: bool,
    width: usize,
    height: usize,
    audio: Option<Encoder>,
    /// Interleaved stereo waiting for a full block of the AAC encoder.
    pending: Vec<f32>,
    next_audio_pts: i64,
    packet: *mut AVPacket,
    header_written: bool,
    finished: bool,
    pub encoder_name: String,
}

// SAFETY: the FFmpeg objects are used by one thread at a time (the
// recorder's, after being opened on it).
unsafe impl Send for FfmpegSink {}

impl FfmpegSink {
    pub fn open(plan: &Plan) -> Result<FfmpegSink, String> {
        // SAFETY: FFmpeg's API used as documented; everything allocated is
        // owned by the sink and freed in `Drop`.
        unsafe {
            av_log_set_level(AV_LOG_ERROR);
            let path = c(&plan.path.to_string_lossy());
            let mut format = ptr::null_mut();
            check(avformat_alloc_output_context2(&mut format, ptr::null(), c("matroska").as_ptr(), path.as_ptr()), "Matroska")?;
            let packet = av_packet_alloc();
            let mut sink = FfmpegSink {
                format,
                video: Encoder { context: ptr::null_mut(), stream: ptr::null_mut(), frame: ptr::null_mut() },
                video_nv12: true,
                width: plan.video.width as usize,
                height: plan.video.height as usize,
                audio: None,
                pending: Vec::new(),
                next_audio_pts: 0,
                packet,
                header_written: false,
                finished: false,
                encoder_name: String::new(),
            };
            sink.open_video(plan)?;
            if plan.audio {
                sink.open_audio()?;
            }
            check(avio_open(&mut (*format).pb, path.as_ptr(), AVIO_FLAG_WRITE), &plan.path.to_string_lossy())?;
            check(avformat_write_header(format, ptr::null_mut()), tr("No se pudo empezar el archivo", "Could not start the file"))?;
            sink.header_written = true;
            Ok(sink)
        }
    }

    unsafe fn open_video(&mut self, plan: &Plan) -> Result<(), String> {
        let video = plan.video;
        let mut failures = Vec::new();
        for name in VIDEO_ENCODERS {
            // SAFETY: as in `open`.
            unsafe {
                let codec = avcodec_find_encoder_by_name(c(name).as_ptr());
                if codec.is_null() {
                    continue;
                }
                // NV12 first (what the device sends); YUV 4:2:0 if refused.
                for nv12 in [true, false] {
                    let mut context = avcodec_alloc_context3(codec);
                    let ctx = &mut *context;
                    ctx.width = video.width as i32;
                    ctx.height = video.height as i32;
                    ctx.time_base = AVRational { num: video.fps_den as i32, den: video.fps_num as i32 };
                    ctx.framerate = AVRational { num: video.fps_num as i32, den: video.fps_den as i32 };
                    ctx.sample_aspect_ratio = AVRational { num: 1, den: 1 };
                    ctx.pix_fmt = if nv12 { AVPixelFormat::AV_PIX_FMT_NV12 } else { AVPixelFormat::AV_PIX_FMT_YUV420P };
                    ctx.gop_size = (video.fps() * 2.0).round() as i32; // a key frame every 2 s
                    ctx.max_b_frames = 2;
                    ctx.bit_rate = plan.bitrate as i64;
                    ctx.rc_max_rate = plan.bitrate as i64 * 3 / 2;
                    ctx.rc_buffer_size = (plan.bitrate as i64 * 2).min(i32::MAX as i64) as i32;
                    ctx.colorspace = if video.colorimetry.bt709 { AVColorSpace::AVCOL_SPC_BT709 } else { AVColorSpace::AVCOL_SPC_SMPTE170M };
                    ctx.color_primaries = if video.colorimetry.bt709 { AVColorPrimaries::AVCOL_PRI_BT709 } else { AVColorPrimaries::AVCOL_PRI_SMPTE170M };
                    ctx.color_trc = if video.colorimetry.bt709 { AVColorTransferCharacteristic::AVCOL_TRC_BT709 } else { AVColorTransferCharacteristic::AVCOL_TRC_SMPTE170M };
                    ctx.color_range = if video.colorimetry.full_range { AVColorRange::AVCOL_RANGE_JPEG } else { AVColorRange::AVCOL_RANGE_MPEG };
                    if (*(*self.format).oformat).flags & AVFMT_GLOBALHEADER != 0 {
                        ctx.flags |= AV_CODEC_FLAG_GLOBAL_HEADER as i32;
                    }
                    match name {
                        // The settings of SharkCut's exports.
                        "h264_nvenc" => {
                            option(context, "preset", "p5");
                            option(context, "rc", "vbr");
                            option(context, "cq", "19");
                            option(context, "spatial-aq", "1");
                        }
                        "h264_amf" => option(context, "quality", "quality"),
                        "h264_qsv" => option(context, "preset", "slow"),
                        // On the processor and live: fast enough for 1080p60.
                        "libx264" => option(context, "preset", "veryfast"),
                        _ => {}
                    }
                    let opened = avcodec_open2(context, codec, ptr::null_mut());
                    if opened < 0 {
                        failures.push(format!("{name}: {}", error_text(opened)));
                        avcodec_free_context(&mut context);
                        continue;
                    }
                    let stream = avformat_new_stream(self.format, ptr::null());
                    check(avcodec_parameters_from_context((*stream).codecpar, context), name)?;
                    (*stream).time_base = ctx.time_base;
                    (*stream).avg_frame_rate = ctx.framerate;
                    let frame = av_frame_alloc();
                    (*frame).format = ctx.pix_fmt as i32;
                    (*frame).width = ctx.width;
                    (*frame).height = ctx.height;
                    check(av_frame_get_buffer(frame, 0), name)?;
                    self.video = Encoder { context, stream, frame };
                    self.video_nv12 = nv12;
                    self.encoder_name = name.to_string();
                    return Ok(());
                }
            }
        }
        // The details name other people's encoders: they go to the error output for
        // whoever debugs, and the interface says what happened in general terms.
        eprintln!("video encoders: {}", failures.join("; "));
        Err(tr(
            "Ni la tarjeta gráfica ni el procesador pudieron codificar el video.",
            "Neither the graphics card nor the processor could encode the video.",
        )
        .into())
    }

    unsafe fn open_audio(&mut self) -> Result<(), String> {
        // SAFETY: as in `open`.
        unsafe {
            let codec = avcodec_find_encoder_by_name(c("aac").as_ptr());
            if codec.is_null() {
                return Err(tr("No se encontró el codificador de audio.", "The audio encoder was not found.").into());
            }
            let context = avcodec_alloc_context3(codec);
            let ctx = &mut *context;
            ctx.sample_fmt = AVSampleFormat::AV_SAMPLE_FMT_FLTP;
            ctx.sample_rate = AUDIO_RATE as i32;
            av_channel_layout_default(&mut ctx.ch_layout, AUDIO_CHANNELS as i32);
            ctx.bit_rate = 192_000;
            ctx.time_base = AVRational { num: 1, den: AUDIO_RATE as i32 };
            if (*(*self.format).oformat).flags & AVFMT_GLOBALHEADER != 0 {
                ctx.flags |= AV_CODEC_FLAG_GLOBAL_HEADER as i32;
            }
            check(avcodec_open2(context, codec, ptr::null_mut()), "AAC")?;
            let stream = avformat_new_stream(self.format, ptr::null());
            check(avcodec_parameters_from_context((*stream).codecpar, context), "AAC")?;
            (*stream).time_base = ctx.time_base;
            let frame = av_frame_alloc();
            (*frame).format = ctx.sample_fmt as i32;
            (*frame).nb_samples = if ctx.frame_size > 0 { ctx.frame_size } else { 1024 };
            (*frame).sample_rate = ctx.sample_rate;
            check(av_channel_layout_copy(&mut (*frame).ch_layout, &ctx.ch_layout), "AAC")?;
            check(av_frame_get_buffer(frame, 0), "AAC")?;
            self.audio = Some(Encoder { context, stream, frame });
            Ok(())
        }
    }

    /// Writes every packet the encoder has ready.
    unsafe fn drain(&mut self, context: *mut AVCodecContext, stream: *mut AVStream) -> Result<(), String> {
        // SAFETY: as in `open`.
        unsafe {
            loop {
                let received = avcodec_receive_packet(context, self.packet);
                if received == AVERROR(libc::EAGAIN) || received == AVERROR_EOF {
                    return Ok(());
                }
                check(received, tr("Error al codificar", "Encoding error"))?;
                av_packet_rescale_ts(self.packet, (*context).time_base, (*stream).time_base);
                (*self.packet).stream_index = (*stream).index;
                check(av_interleaved_write_frame(self.format, self.packet), tr("Error al escribir el archivo", "Error writing the file"))?;
            }
        }
    }

    unsafe fn send(&mut self, which_audio: bool, frame: *mut AVFrame) -> Result<(), String> {
        let encoder = if which_audio { self.audio.as_ref().expect("audio abierto") } else { &self.video };
        let (context, stream) = (encoder.context, encoder.stream);
        // SAFETY: as in `open`.
        unsafe {
            check(avcodec_send_frame(context, frame), tr("Error al codificar", "Encoding error"))?;
            self.drain(context, stream)
        }
    }

    unsafe fn write_audio_block(&mut self) -> Result<(), String> {
        let frame = self.audio.as_ref().expect("audio abierto").frame;
        // SAFETY: as in `open`; the planes hold `nb_samples` floats each.
        unsafe {
            check(av_frame_make_writable(frame), "AAC")?;
            let samples = (*frame).nb_samples as usize;
            let left = std::slice::from_raw_parts_mut((*frame).data[0] as *mut f32, samples);
            let right = std::slice::from_raw_parts_mut((*frame).data[1] as *mut f32, samples);
            for (i, pair) in self.pending.drain(..samples * AUDIO_CHANNELS).collect::<Vec<_>>().chunks_exact(2).enumerate() {
                left[i] = pair[0];
                right[i] = pair[1];
            }
            (*frame).pts = self.next_audio_pts;
            self.next_audio_pts += samples as i64;
            self.send(true, frame)
        }
    }
}

impl Sink for FfmpegSink {
    fn video(&mut self, nv12: &[u8], pts: i64) -> Result<(), String> {
        let frame = self.video.frame;
        let (w, h) = (self.width, self.height);
        // SAFETY: as in `open`; the frame's planes hold the picture's rows.
        unsafe {
            check(av_frame_make_writable(frame), &self.encoder_name)?;
            let line = |plane: usize| (*frame).linesize[plane] as usize;
            for y in 0..h {
                ptr::copy_nonoverlapping(nv12[y * w..].as_ptr(), (*frame).data[0].add(y * line(0)), w);
            }
            let chroma = &nv12[w * h..];
            for y in 0..h.div_ceil(2) {
                let row = &chroma[y * w..y * w + w];
                if self.video_nv12 {
                    ptr::copy_nonoverlapping(row.as_ptr(), (*frame).data[1].add(y * line(1)), w);
                } else {
                    for x in 0..w / 2 {
                        *(*frame).data[1].add(y * line(1) + x) = row[x * 2];
                        *(*frame).data[2].add(y * line(2) + x) = row[x * 2 + 1];
                    }
                }
            }
            (*frame).pts = pts;
            self.send(false, frame)
        }
    }

    fn audio(&mut self, samples: &[f32]) -> Result<(), String> {
        let Some(audio) = &self.audio else { return Ok(()) };
        // SAFETY: reads a field of a valid frame.
        let block = unsafe { (*audio.frame).nb_samples } as usize * AUDIO_CHANNELS;
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= block {
            // SAFETY: as in `open`.
            unsafe { self.write_audio_block()? };
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), String> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        // SAFETY: as in `open`.
        unsafe {
            // The last sound, completed with silence to a whole block.
            if let Some(audio) = &self.audio {
                let block = (*audio.frame).nb_samples as usize * AUDIO_CHANNELS;
                if !self.pending.is_empty() {
                    self.pending.resize(block, 0.0);
                    self.write_audio_block()?;
                }
                self.send(true, ptr::null_mut())?;
            }
            self.send(false, ptr::null_mut())?;
            check(av_write_trailer(self.format), tr("No se pudo cerrar el archivo", "Could not close the file"))?;
        }
        Ok(())
    }
}

impl Drop for FfmpegSink {
    fn drop(&mut self) {
        // SAFETY: frees what `open` allocated, once.
        unsafe {
            if self.header_written && !self.finished {
                // Stopped by an error: what is there stays readable (Matroska).
                let _ = av_write_trailer(self.format);
            }
            for encoder in [Some(&mut self.video), self.audio.as_mut()].into_iter().flatten() {
                av_frame_free(&mut encoder.frame);
                avcodec_free_context(&mut encoder.context);
            }
            av_packet_free(&mut self.packet);
            if !self.format.is_null() {
                if !(*self.format).pb.is_null() {
                    avio_closep(&mut (*self.format).pb);
                }
                avformat_free_context(self.format);
            }
        }
    }
}
