//! The short queue between the capture's sound and the speakers.
//!
//! Capture and output run on clocks that never quite agree, and on different
//! threads. The queue keeps about [`TARGET_MS`] of sound: if it grows past
//! [`MAX_MS`] (the capture runs fast) the oldest sound is dropped, so the delay
//! cannot pile up; if it runs dry (the capture runs slow) the output plays
//! silence until there is [`TARGET_MS`] again, instead of crackling.

use std::collections::VecDeque;

/// Sound kept waiting, in milliseconds.
pub const TARGET_MS: u32 = 20;
/// Beyond this, the oldest sound is dropped down to [`TARGET_MS`].
pub const MAX_MS: u32 = 60;

/// Takes the capture's channels to the output's.
pub fn map_channels(input: &[f32], output: &mut [f32]) {
    match (input.len(), output.len()) {
        (_, 0) => {}
        (0, _) => output.fill(0.0),
        (a, b) if a == b => output.copy_from_slice(input),
        (1, _) => output.fill(input[0]),
        (_, 1) => output[0] = input.iter().sum::<f32>() / input.len() as f32,
        // More channels out than in: the first ones carry the sound (left,
        // right), the rest are silent.
        (a, b) if a < b => {
            output[..a].copy_from_slice(input);
            output[a..].fill(0.0);
        }
        // Fewer out than in: keep the first ones (left and right come first).
        (_, b) => output.copy_from_slice(&input[..b]),
    }
}

/// Changes the sample rate by straight lines between samples: plenty for a
/// console's sound, and with no delay of its own.
pub struct Resampler {
    channels: usize,
    /// Input samples per output sample.
    step: f64,
    /// Where the next output sample falls, in input samples after `previous`.
    position: f64,
    previous: Vec<f32>,
    primed: bool,
}

impl Resampler {
    pub fn new(channels: usize, from_rate: u32, to_rate: u32) -> Resampler {
        Resampler {
            channels,
            step: from_rate as f64 / to_rate.max(1) as f64,
            position: 0.0,
            previous: vec![0.0; channels],
            primed: false,
        }
    }

    pub fn is_identity(&self) -> bool {
        self.step == 1.0
    }

    /// Resamples interleaved `input`, appending to `output`.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        let channels = self.channels;
        if channels == 0 {
            return;
        }
        if self.is_identity() {
            output.extend_from_slice(input);
            return;
        }
        let frames = input.len() / channels;
        if frames == 0 {
            return;
        }
        if !self.primed {
            // The very first output sample is the first input sample.
            self.previous.copy_from_slice(&input[..channels]);
            self.position = 1.0;
            self.primed = true;
        }
        // Frame `i` of the input is at position `i + 1` (`previous` is at 0).
        let at = |index: usize, channel: usize, previous: &[f32]| {
            if index == 0 {
                previous[channel]
            } else {
                input[(index - 1) * channels + channel]
            }
        };
        while self.position < frames as f64 {
            let index = self.position.floor() as usize;
            let fraction = (self.position - index as f64) as f32;
            for channel in 0..channels {
                let a = at(index, channel, &self.previous);
                let b = at(index + 1, channel, &self.previous);
                output.push(a + (b - a) * fraction);
            }
            self.position += self.step;
        }
        self.position -= frames as f64;
        self.previous.copy_from_slice(&input[(frames - 1) * channels..frames * channels]);
    }
}

/// The queue itself, in the output's channels and rate.
pub struct Bridge {
    queue: VecDeque<f32>,
    channels: usize,
    target: usize,
    max: usize,
    /// Waiting to reach `target` again after running dry.
    filling: bool,
    /// Times the output ran dry and times sound was dropped, for diagnosis.
    pub underruns: u64,
    pub overruns: u64,
}

impl Bridge {
    pub fn new(channels: usize, rate: u32) -> Bridge {
        let frames = |ms: u32| (rate as usize * ms as usize / 1000).max(1) * channels;
        Bridge { queue: VecDeque::new(), channels, target: frames(TARGET_MS), max: frames(MAX_MS), filling: true, underruns: 0, overruns: 0 }
    }

    /// Adds interleaved samples, already in the output's channels and rate.
    pub fn push(&mut self, samples: &[f32]) {
        self.queue.extend(samples);
        if self.queue.len() > self.max {
            let excess = self.queue.len() - self.target;
            // Whole frames only, so channels do not swap.
            let excess = excess - excess % self.channels.max(1);
            self.queue.drain(..excess);
            self.overruns += 1;
        }
    }

    /// Fills `output` with the oldest sound, or silence while there is too little.
    pub fn pull(&mut self, output: &mut [f32]) {
        if self.filling && self.queue.len() >= self.target {
            self.filling = false;
        }
        if self.filling || self.queue.len() < output.len() {
            if !self.filling {
                self.underruns += 1;
                self.filling = true;
            }
            output.fill(0.0);
            return;
        }
        let wanted = output.len();
        for (sample, queued) in output.iter_mut().zip(self.queue.drain(..wanted)) {
            *sample = queued;
        }
    }

    /// Samples waiting.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Loudness for a volume slider from 0 to 100: squared, as ears hear it.
pub fn gain(volume: u32) -> f32 {
    let v = volume.min(100) as f32 / 100.0;
    v * v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_mapped() {
        let mut out = [9.0; 2];
        map_channels(&[0.5], &mut out);
        assert_eq!(out, [0.5, 0.5]);
        let mut out = [9.0; 1];
        map_channels(&[0.2, 0.4], &mut out);
        assert!((out[0] - 0.3).abs() < 1e-6);
        let mut out = [9.0; 4];
        map_channels(&[0.1, 0.2], &mut out);
        assert_eq!(out, [0.1, 0.2, 0.0, 0.0]);
        let mut out = [9.0; 2];
        map_channels(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], &mut out);
        assert_eq!(out, [0.1, 0.2]);
    }

    #[test]
    fn the_same_rate_passes_untouched() {
        let mut resampler = Resampler::new(2, 48_000, 48_000);
        let mut out = Vec::new();
        resampler.process(&[1.0, 2.0, 3.0, 4.0], &mut out);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn rates_change_in_the_right_proportion() {
        for (from, to) in [(48_000, 44_100), (44_100, 48_000), (48_000, 96_000), (96_000, 48_000)] {
            let mut resampler = Resampler::new(2, from, to);
            let mut out = Vec::new();
            let chunk: Vec<f32> = (0..960).map(|i| (i / 2) as f32).collect();
            for _ in 0..100 {
                resampler.process(&chunk, &mut out);
            }
            let expected = 480.0 * 100.0 * to as f64 / from as f64;
            let got = (out.len() / 2) as f64;
            assert!((got - expected).abs() <= 2.0, "{from}→{to}: {got} en vez de {expected}");
        }
    }

    #[test]
    fn a_ramp_stays_a_ramp() {
        let mut resampler = Resampler::new(1, 2, 1);
        let mut out = Vec::new();
        resampler.process(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], &mut out);
        resampler.process(&[6.0, 7.0, 8.0, 9.0], &mut out);
        // One of every two samples, with no jump between the calls.
        assert_eq!(out, [0.0, 2.0, 4.0, 6.0, 8.0]);
        for pair in out.windows(2) {
            assert!((pair[1] - pair[0] - 2.0).abs() < 1e-5, "{out:?}");
        }
    }

    #[test]
    fn the_queue_waits_to_fill_and_drops_excess() {
        let mut bridge = Bridge::new(2, 1000); // 20 frames = 40 samples of target, 120 of max.
        let mut out = [1.0; 10];
        bridge.push(&[0.5; 30]);
        bridge.pull(&mut out);
        assert_eq!(out, [0.0; 10], "aún llenándose");
        bridge.push(&[0.5; 10]);
        bridge.pull(&mut out);
        assert_eq!(out, [0.5; 10]);
        bridge.push(&[0.25; 200]);
        assert_eq!(bridge.len(), 40, "vuelve al objetivo");
        assert_eq!(bridge.overruns, 1);
        let mut big = [1.0; 60];
        bridge.pull(&mut big);
        assert_eq!(big, [0.0; 60], "sin bastante: silencio");
        assert_eq!(bridge.underruns, 1);
    }

    #[test]
    fn volume_is_squared() {
        assert_eq!(gain(100), 1.0);
        assert_eq!(gain(0), 0.0);
        assert!((gain(50) - 0.25).abs() < 1e-6);
        assert_eq!(gain(500), 1.0);
    }
}
