//! The short queue between the capture's sound and the speakers.
//!
//! Capture and output run on clocks that never quite agree, on different
//! threads, and each hands over sound in blocks of its own size (10 ms is
//! usual, but some drivers and virtual devices such as Wave Link use much
//! larger ones). The queue adapts to both:
//!
//! - It keeps as little sound as the two block sizes allow (never less than
//!   [`MIN_TARGET_MS`]), so it does not run dry between blocks.
//! - When the clocks drift apart, it corrects the level gently: it plays one
//!   block one sample shorter or longer, stretched smoothly. That is a speed
//!   change of a fraction of a percent, which cannot be heard, instead of
//!   cutting sound or inserting silence (which sounds choppy or "metallic").
//! - Only after a real hiccup (the computer stalled) does it drop or wait.

use std::collections::VecDeque;

/// The least sound kept waiting, in milliseconds.
pub const MIN_TARGET_MS: u32 = 15;
/// How far the level may wander from its target before it is nudged back.
const SLACK_MS: f64 = 6.0;
/// Beyond the target and a block of each side, this much more sound means a
/// hiccup: the excess is dropped at once.
const HICCUP_MS: u32 = 80;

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
    rate: u32,
    /// Largest blocks seen lately, in frames (they slowly forget a one-off).
    input_block: f64,
    output_block: f64,
    /// Level of the queue just before each pull, averaged, in frames.
    level: f64,
    /// Lowest level before a pull in the current window, and in the last one.
    window_low: usize,
    window_pulls: usize,
    low: Option<usize>,
    /// Waiting to reach the target (at the start, or after running dry).
    filling: bool,
    /// For diagnosis: times it ran dry, hiccups dropped and gentle corrections.
    pub underruns: u64,
    pub overruns: u64,
    pub nudges: u64,
}

/// Statistics of the queue, for the interface.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub delay_ms: f64,
    pub underruns: u64,
    pub overruns: u64,
}

impl Bridge {
    pub fn new(channels: usize, rate: u32) -> Bridge {
        Bridge {
            queue: VecDeque::new(),
            channels: channels.max(1),
            rate: rate.max(1),
            input_block: 0.0,
            output_block: 0.0,
            level: 0.0,
            window_low: usize::MAX,
            window_pulls: 0,
            low: None,
            filling: true,
            underruns: 0,
            overruns: 0,
            nudges: 0,
        }
    }

    fn frames(&self, ms: f64) -> f64 {
        self.rate as f64 * ms / 1000.0
    }

    /// Frames waiting.
    fn waiting(&self) -> usize {
        self.queue.len() / self.channels
    }

    /// The level to keep, in frames: enough for an output block to find a
    /// full block waiting even just before the next input block arrives.
    fn target(&self) -> f64 {
        (self.floor() + self.frames(SLACK_MS / 2.0)).max(self.frames(MIN_TARGET_MS as f64))
    }

    fn remember(&self, block: f64, frames: usize) -> f64 {
        // The largest block, forgetting a one-off one over a few seconds; a
        // block of more than 100 ms is a hiccup, not the device's size.
        (block * 0.998).max((frames as f64).min(self.frames(100.0)))
    }

    /// The lowest the queue should get just before a pull: a full output
    /// block, plus an input block in case the input is one block late (it
    /// happens whenever the two sides' blocks fall in step), and a little more.
    fn floor(&self) -> f64 {
        self.output_block + self.input_block + self.frames(4.0)
    }

    /// Adds interleaved samples, already in the output's channels and rate.
    pub fn push(&mut self, samples: &[f32]) {
        self.input_block = self.remember(self.input_block, samples.len() / self.channels);
        self.queue.extend(samples);
        let limit = self.target() + self.input_block + self.output_block + self.frames(HICCUP_MS as f64);
        if self.waiting() as f64 > limit {
            let excess = self.waiting() - self.target().ceil() as usize;
            self.queue.drain(..excess * self.channels);
            self.level = self.target();
            self.low = None;
            self.overruns += 1;
        }
    }

    /// Fills `output` with the oldest sound; silence while there is too little.
    ///
    /// The level that matters is the lowest one just before a pull: when the
    /// two sides' blocks fall in step, the output may ask twice before the
    /// input delivers, so an average says little. The lowest level of each
    /// half second is kept just above a block and a little, gently.
    pub fn pull(&mut self, output: &mut [f32]) {
        let wanted = output.len() / self.channels;
        self.output_block = self.remember(self.output_block, wanted);
        let waiting = self.waiting();
        if self.filling {
            if (waiting as f64) < self.target() {
                output.fill(0.0);
                return;
            }
            self.filling = false;
            // Sound that piled up while silence played is old: it goes.
            let target = self.target().ceil() as usize;
            if waiting > target {
                self.queue.drain(..(waiting - target) * self.channels);
            }
            let waiting = self.waiting();
            self.level = waiting as f64;
            self.low = None;
            self.window_low = usize::MAX;
            self.window_pulls = 0;
        }
        let waiting = self.waiting();
        if waiting < wanted {
            // Ran dry: what there is, then silence until the queue refills.
            let available = waiting * self.channels;
            for (sample, queued) in output.iter_mut().zip(self.queue.drain(..available)) {
                *sample = queued;
            }
            output[available..].fill(0.0);
            self.underruns += 1;
            self.filling = true;
            return;
        }
        self.level += (waiting as f64 - self.level) * 0.05;
        self.window_low = self.window_low.min(waiting);
        self.window_pulls += 1;
        if self.window_pulls as f64 * wanted.max(1) as f64 >= self.frames(500.0) {
            self.low = Some(self.window_low);
            self.window_low = usize::MAX;
            self.window_pulls = 0;
        }
        // A few frames more or less than asked if the level drifted: at most
        // 0.2 % of the block, a change of speed nobody can hear.
        let step = (wanted / 500).max(1);
        let take = match self.low {
            Some(low) if low as f64 > self.floor() + self.frames(SLACK_MS) && waiting >= wanted + step => wanted + step,
            Some(low) if (low as f64) < self.floor() && wanted > step => wanted - step,
            _ => wanted,
        };
        if take != wanted {
            self.nudges += 1;
        }
        self.stretch(output, take);
    }

    /// Plays `take` queued frames in the length of `output`, interpolating.
    fn stretch(&mut self, output: &mut [f32], take: usize) {
        let channels = self.channels;
        let wanted = output.len() / channels;
        if take == wanted {
            for (sample, queued) in output.iter_mut().zip(self.queue.drain(..take * channels)) {
                *sample = queued;
            }
            return;
        }
        let step = if wanted > 1 { (take - 1) as f64 / (wanted - 1) as f64 } else { 0.0 };
        for frame in 0..wanted {
            let position = frame as f64 * step;
            let index = position.floor() as usize;
            let next = (index + 1).min(take - 1);
            let fraction = (position - index as f64) as f32;
            for channel in 0..channels {
                let a = self.queue[index * channels + channel];
                let b = self.queue[next * channels + channel];
                output[frame * channels + channel] = a + (b - a) * fraction;
            }
        }
        output[wanted * channels..].fill(0.0);
        self.queue.drain(..take * channels);
    }

    pub fn stats(&self) -> Stats {
        Stats { delay_ms: self.level * 1000.0 / self.rate as f64, underruns: self.underruns, overruns: self.overruns }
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

    /// Runs `seconds` of sound through a bridge: the input hands over blocks of
    /// `in_block` frames at `in_rate` (its clock, so 48 100 means it runs fast)
    /// and the output asks for `out_block` frames at 48 000. Returns the bridge
    /// and whether the sound that came out is the same ramp that went in.
    fn simulate(in_block: usize, in_rate: f64, out_block: usize, seconds: f64) -> (Bridge, bool) {
        let mut bridge = Bridge::new(1, 48_000);
        let (mut next_in, mut next_out) = (0.0f64, 0.0f64);
        let mut counter = 0.0f32;
        let mut previous: Option<f32> = None;
        let mut smooth = true;
        let mut out = vec![0.0; out_block];
        let mut t = 0.0;
        while t < seconds {
            if t >= next_in {
                // The ramp starts again every 65 536 samples: f32 stays exact.
                let block: Vec<f32> = (0..in_block).map(|_| { counter = counter % 65_536.0 + 1.0; counter }).collect();
                bridge.push(&block);
                next_in += in_block as f64 / in_rate;
            }
            if t >= next_out {
                bridge.pull(&mut out);
                for &sample in &out {
                    if sample != 0.0 {
                        // A ramp stays a ramp: each step about 1 (a nudge stretches it slightly).
                        if let Some(p) = previous {
                            let restart = p > 65_000.0 || sample < 600.0;
                            if t > 1.0 && !restart && !(0.9..=1.1).contains(&(sample - p)) {
                                smooth = false;
                            }
                        }
                        previous = Some(sample);
                    }
                }
                next_out += out_block as f64 / 48_000.0;
            }
            t += 0.0005;
        }
        (bridge, smooth)
    }

    #[test]
    fn steady_ten_millisecond_blocks_play_cleanly() {
        let (bridge, smooth) = simulate(480, 48_000.0, 480, 20.0);
        assert_eq!((bridge.underruns, bridge.overruns), (0, 0));
        assert!(smooth);
        assert!(bridge.stats().delay_ms < 40.0, "{:?}", bridge.stats());
    }

    #[test]
    fn large_blocks_of_a_virtual_device_do_not_run_dry() {
        // Wave Link and some drivers ask for 40–50 ms at once.
        let (bridge, smooth) = simulate(480, 48_000.0, 2400, 20.0);
        assert_eq!((bridge.underruns, bridge.overruns), (0, 0), "{:?}", bridge.stats());
        assert!(smooth);
        let (bridge, smooth) = simulate(1764, 48_000.0, 441, 20.0);
        assert_eq!((bridge.underruns, bridge.overruns), (0, 0), "{:?}", bridge.stats());
        assert!(smooth);
    }

    #[test]
    fn clock_drift_is_corrected_gently() {
        for in_rate in [48_050.0, 47_950.0] {
            let (bridge, smooth) = simulate(480, in_rate, 480, 60.0);
            assert_eq!((bridge.underruns, bridge.overruns), (0, 0), "{in_rate}: {:?}", bridge.stats());
            assert!(bridge.nudges > 0, "{in_rate}: sin correcciones");
            assert!(smooth, "{in_rate}: no es suave {:?}", bridge.stats());
            assert!(bridge.stats().delay_ms < 45.0, "{in_rate}: {:?}", bridge.stats());
        }
    }

    #[test]
    fn every_usual_block_size_and_drift_plays_cleanly() {
        for in_block in [441, 480, 960, 1024] {
            for out_block in [480, 1024, 2400] {
                for in_rate in [47_990.0, 48_000.0, 48_010.0] {
                    let (bridge, smooth) = simulate(in_block, in_rate, out_block, 30.0);
                    let case = format!("entrada {in_block}, salida {out_block}, reloj {in_rate}: {:?}", bridge.stats());
                    assert_eq!((bridge.underruns, bridge.overruns), (0, 0), "{case}");
                    assert!(smooth, "{case}");
                    // A block of each side, half an input block of swing and a
                    // little margin: never more than that.
                    let most = (1.5 * in_block as f64 + out_block as f64) / 48.0 + 15.0;
                    assert!(bridge.stats().delay_ms < most, "{case}");
                }
            }
        }
    }

    #[test]
    fn it_waits_to_fill_and_drops_a_hiccup() {
        let mut bridge = Bridge::new(2, 48_000);
        let mut out = vec![1.0; 960];
        bridge.pull(&mut out);
        assert!(out.iter().all(|s| *s == 0.0), "aún llenándose");
        for _ in 0..4 {
            bridge.push(&[0.5; 960]);
        }
        bridge.pull(&mut out);
        assert!(out.iter().all(|s| *s == 0.5));
        // The computer stalled: a whole second arrives in a burst.
        for _ in 0..100 {
            bridge.push(&[0.25; 960]);
        }
        assert!(bridge.overruns >= 1);
        // What is left is well under the second that arrived (≤ 125 ms).
        assert!(bridge.len() <= 12_000, "{}", bridge.len());
    }

    #[test]
    fn volume_is_squared() {
        assert_eq!(gain(100), 1.0);
        assert_eq!(gain(0), 0.0);
        assert!((gain(50) - 0.25).abs() < 1e-6);
        assert_eq!(gain(500), 1.0);
    }
}
