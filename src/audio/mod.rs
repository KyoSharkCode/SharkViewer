//! The sound of the capture device, played on the computer's speakers or
//! headphones (WASAPI on Windows, through `cpal`).

pub mod bridge;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample, StreamConfig};

use self::bridge::{gain, map_channels, Bridge, Resampler, Stats};
use crate::i18n::{tr, trf};
use crate::record::Tap;
use crate::settings::AudioOutput;

/// Volume and mute, shared with the output thread.
#[derive(Debug)]
pub struct Controls {
    /// 0 to 100.
    pub volume: AtomicU32,
    pub muted: AtomicBool,
}

impl Controls {
    pub fn new(volume: u32, muted: bool) -> Controls {
        Controls { volume: AtomicU32::new(volume.min(100)), muted: AtomicBool::new(muted) }
    }

    fn gain(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            gain(self.volume.load(Ordering::Relaxed))
        }
    }
}

fn device_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|description| description.name().to_string())
}

/// Names of the sound inputs (microphones, capture devices…).
pub fn input_names() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|devices| devices.filter_map(|device| device_name(&device)).collect()).unwrap_or_default()
}

/// Names of the sound outputs (speakers, headphones…).
pub fn output_names() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices().map(|devices| devices.filter_map(|device| device_name(&device)).collect()).unwrap_or_default()
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect()
}

/// Of `inputs`, the one that belongs to the video device called `video_name`:
/// the one sharing most words with it (Windows calls the sound of a «Game
/// Capture 4K S» something like «Digital Audio Interface (Game Capture 4K S)»).
pub fn matching_input<'a>(video_name: &str, inputs: &'a [String]) -> Option<&'a String> {
    let wanted = words(video_name);
    inputs
        .iter()
        .map(|input| {
            let theirs = words(input);
            let shared = wanted.iter().filter(|word| theirs.contains(word)).count();
            (shared, input)
        })
        .filter(|(shared, _)| *shared > 0)
        // The most words in common; with a tie, the first listed.
        .fold(None::<(usize, &String)>, |best, candidate| match best {
            Some(best) if best.0 >= candidate.0 => Some(best),
            _ => Some(candidate),
        })
        .map(|(_, input)| input)
}

/// The sound being played. Dropping it stops the sound.
pub struct Session {
    _input: cpal::Stream,
    /// None with no monitoring: the sound is read but not played.
    _output: Option<cpal::Stream>,
    /// Set when either side fails (a device was unplugged…).
    pub failed: Arc<Mutex<Option<String>>>,
    pub input_name: String,
    pub output_name: String,
    bridge: Arc<Mutex<Bridge>>,
    /// Sample rate and channels of each side (no output: not monitoring).
    pub input_format: (u32, u16),
    pub output_format: Option<(u32, u16)>,
}

fn find(devices: impl Iterator<Item = cpal::Device>, name: &str) -> Option<cpal::Device> {
    devices.into_iter().find(|device| device_name(device).as_deref() == Some(name))
}

impl Session {
    /// Plays input `input` on `output`.
    /// While recording, `tap` gets a copy of the sound as the device gives it
    /// (before the volume: muting what you hear does not mute the recording).
    pub fn start(input: &str, output: &AudioOutput, controls: Arc<Controls>, tap: Arc<Mutex<Option<Tap>>>) -> Result<Session, String> {
        let host = cpal::default_host();
        let error = |what: &str, error: &dyn std::fmt::Display| trf("{}: {}", "{}: {}", &[what, &error.to_string()]);

        let input_device = host
            .input_devices()
            .ok()
            .and_then(|devices| find(devices, input))
            .ok_or_else(|| trf("No encuentro la entrada de audio «{}».", "Can't find the audio input “{}”.", &[input]))?;
        let output_device = match output {
            AudioOutput::Named(name) => Some(
                host.output_devices()
                    .ok()
                    .and_then(|devices| find(devices, name))
                    .ok_or_else(|| trf("No encuentro la salida de audio «{}».", "Can't find the audio output “{}”.", &[name]))?,
            ),
            AudioOutput::Default => Some(host.default_output_device().ok_or_else(|| trf("No hay salida de audio.", "There is no audio output.", &[]))?),
            AudioOutput::Silent => None,
        };

        let input_config = input_device.default_input_config().map_err(|e| error(input, &e))?;
        let output_config = match &output_device {
            Some(device) => Some(device.default_output_config().map_err(|e| error(tr("salida", "output"), &e))?),
            None => None,
        };
        let in_channels = input_config.channels() as usize;
        let in_rate = input_config.sample_rate();
        // Without an output, the queue keeps the capture's own format.
        let out_channels = output_config.as_ref().map_or(in_channels, |config| config.channels() as usize);
        let out_rate = output_config.as_ref().map_or(in_rate, |config| config.sample_rate());

        let bridge = Arc::new(Mutex::new(Bridge::new(out_channels, out_rate)));
        let failed = Arc::new(Mutex::new(None::<String>));

        // Capture: to f32, to the output's channels, to its rate, into the queue.
        let mut resampler = Resampler::new(out_channels, in_rate, out_rate);
        let mut mapped: Vec<f32> = Vec::new();
        let mut resampled: Vec<f32> = Vec::new();
        let mut frame_out = vec![0.0f32; out_channels];
        let push_bridge = bridge.clone();
        let monitoring = output_device.is_some();
        let on_input = move |samples: &[f32]| {
            if let Some(tap) = &*tap.lock().unwrap() {
                tap.audio(samples, in_channels, in_rate);
            }
            if !monitoring {
                return;
            }
            mapped.clear();
            for frame in samples.chunks_exact(in_channels.max(1)) {
                map_channels(frame, &mut frame_out);
                mapped.extend_from_slice(&frame_out);
            }
            resampled.clear();
            resampler.process(&mapped, &mut resampled);
            push_bridge.lock().unwrap().push(&resampled);
        };
        let input_failed = failed.clone();
        let input_stream = build_input(&input_device, &input_config.config(), input_config.sample_format(), on_input, move |e| {
            input_failed.lock().unwrap().get_or_insert(e);
        })
        .map_err(|e| error(input, &e))?;

        // Playback: out of the queue, at the chosen volume.
        let output_stream = match (&output_device, &output_config) {
            (Some(device), Some(config)) => {
                let pull_bridge = bridge.clone();
                let on_output = move |samples: &mut [f32]| {
                    pull_bridge.lock().unwrap().pull(samples);
                    let gain = controls.gain();
                    if gain != 1.0 {
                        samples.iter_mut().for_each(|sample| *sample *= gain);
                    }
                };
                let output_failed = failed.clone();
                let stream = build_output(device, &config.config(), config.sample_format(), on_output, move |e| {
                    output_failed.lock().unwrap().get_or_insert(e);
                })
                .map_err(|e| error(tr("salida", "output"), &e))?;
                Some(stream)
            }
            _ => None,
        };

        input_stream.play().map_err(|e| error(input, &e))?;
        if let Some(stream) = &output_stream {
            stream.play().map_err(|e| error(tr("salida", "output"), &e))?;
        }
        Ok(Session {
            _input: input_stream,
            _output: output_stream,
            failed,
            input_name: input.to_string(),
            output_name: output_device.as_ref().and_then(device_name).unwrap_or_default(),
            bridge,
            input_format: (in_rate, in_channels as u16),
            output_format: output_config.as_ref().map(|_| (out_rate, out_channels as u16)),
        })
    }

    /// How the queue between both sides is doing.
    pub fn stats(&self) -> Stats {
        self.bridge.lock().unwrap().stats()
    }

    pub fn failure(&self) -> Option<String> {
        self.failed.lock().unwrap().clone()
    }
}

fn report(on_error: impl FnMut(String) + Send + 'static) -> impl FnMut(cpal::Error) + Send + 'static {
    let mut on_error = on_error;
    move |error: cpal::Error| {
        // A change of the default device is followed by the stream itself, and
        // a late buffer now and then is not a failure.
        if !matches!(error.kind(), cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::Xrun) {
            on_error(error.to_string());
        }
    }
}

fn build_input(
    device: &cpal::Device,
    config: &StreamConfig,
    format: SampleFormat,
    on_data: impl FnMut(&[f32]) + Send + 'static,
    on_error: impl FnMut(String) + Send + 'static,
) -> Result<cpal::Stream, cpal::Error> {
    fn typed<T: SizedSample + cpal::Sample>(
        device: &cpal::Device,
        config: &StreamConfig,
        mut on_data: impl FnMut(&[f32]) + Send + 'static,
        on_error: impl FnMut(String) + Send + 'static,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        f32: cpal::FromSample<T>,
    {
        let mut converted = Vec::new();
        device.build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], _| {
                converted.clear();
                converted.extend(data.iter().map(|sample| sample.to_sample::<f32>()));
                on_data(&converted);
            },
            report(on_error),
            None,
        )
    }
    match format {
        SampleFormat::F32 => {
            let mut on_data = on_data;
            device.build_input_stream::<f32, _, _>(*config, move |data: &[f32], _| on_data(data), report(on_error), None)
        }
        SampleFormat::I16 => typed::<i16>(device, config, on_data, on_error),
        SampleFormat::I32 => typed::<i32>(device, config, on_data, on_error),
        SampleFormat::U16 => typed::<u16>(device, config, on_data, on_error),
        SampleFormat::U8 => typed::<u8>(device, config, on_data, on_error),
        other => Err(unsupported(other)),
    }
}

fn build_output(
    device: &cpal::Device,
    config: &StreamConfig,
    format: SampleFormat,
    on_data: impl FnMut(&mut [f32]) + Send + 'static,
    on_error: impl FnMut(String) + Send + 'static,
) -> Result<cpal::Stream, cpal::Error> {
    fn typed<T: SizedSample + cpal::Sample + cpal::FromSample<f32>>(
        device: &cpal::Device,
        config: &StreamConfig,
        mut on_data: impl FnMut(&mut [f32]) + Send + 'static,
        on_error: impl FnMut(String) + Send + 'static,
    ) -> Result<cpal::Stream, cpal::Error> {
        let mut staged = Vec::new();
        device.build_output_stream::<T, _, _>(
            *config,
            move |data: &mut [T], _| {
                staged.resize(data.len(), 0.0f32);
                on_data(&mut staged);
                for (out, sample) in data.iter_mut().zip(&staged) {
                    *out = T::from_sample(*sample);
                }
            },
            report(on_error),
            None,
        )
    }
    match format {
        SampleFormat::F32 => {
            let mut on_data = on_data;
            device.build_output_stream::<f32, _, _>(*config, move |data: &mut [f32], _| on_data(data), report(on_error), None)
        }
        SampleFormat::I16 => typed::<i16>(device, config, on_data, on_error),
        SampleFormat::I32 => typed::<i32>(device, config, on_data, on_error),
        SampleFormat::U16 => typed::<u16>(device, config, on_data, on_error),
        SampleFormat::U8 => typed::<u8>(device, config, on_data, on_error),
        other => Err(unsupported(other)),
    }
}

fn unsupported(format: SampleFormat) -> cpal::Error {
    cpal::Error::with_message(cpal::ErrorKind::UnsupportedConfig, format!("formato de muestras no compatible: {format}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capture_finds_its_own_sound() {
        let inputs = vec![
            "Micrófono (Realtek(R) Audio)".to_string(),
            "Digital Audio Interface (Game Capture 4K S)".to_string(),
            "Micrófono (Cam Link 4K)".to_string(),
        ];
        assert_eq!(matching_input("Game Capture 4K S", &inputs), Some(&inputs[1]));
        assert_eq!(matching_input("Cam Link 4K", &inputs), Some(&inputs[2]));
        assert_eq!(matching_input("OBS Virtual Camera", &inputs), None);
    }
}
