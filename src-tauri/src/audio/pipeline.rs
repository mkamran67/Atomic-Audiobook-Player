//! Turns decoded samples into what the output device plays: matches its
//! channels and sample rate, and changes speed without changing pitch. One time-stretcher does both jobs: stretching time by
//! (device rate / file rate) / speed, and transposing by file rate / device
//! rate so the voice keeps its pitch. When the rates match at 1x it is skipped.

use std::collections::VecDeque;

use signalsmith_stretch::Stretch;

pub const MIN_SPEED: f64 = 0.5;
pub const MAX_SPEED: f64 = 3.0;

pub struct Pipeline {
    in_rate: u32,
    in_ch: usize,
    out_rate: u32,
    out_ch: usize,
    speed: f64,
    stretch: Option<Stretch>,
    /// Fraction of an output frame carried between chunks, so lengths don't drift.
    carry: f64,
    mapped: Vec<f32>,
    out: Vec<f32>,
}

impl Pipeline {
    pub fn new(in_rate: u32, in_ch: usize, out_rate: u32, out_ch: usize, speed: f64) -> Self {
        let mut p = Pipeline {
            in_rate,
            in_ch,
            out_rate,
            out_ch,
            speed: speed.clamp(MIN_SPEED, MAX_SPEED),
            stretch: None,
            carry: 0.0,
            mapped: Vec::new(),
            out: Vec::new(),
        };
        p.configure();
        p
    }

    fn configure(&mut self) {
        self.carry = 0.0;
        self.stretch = if self.in_rate == self.out_rate && (self.speed - 1.0).abs() < 1e-9 {
            None
        } else {
            let mut s = Stretch::preset_default(self.out_ch as u32, self.out_rate);
            s.set_transpose_factor(self.in_rate as f32 / self.out_rate as f32, None);
            Some(s)
        };
    }

    /// Changes speed from the next chunk; the caller drops buffered audio.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        self.configure();
    }

    /// The file format this pipeline was built for: (rate, channels).
    pub fn input(&self) -> (u32, usize) {
        (self.in_rate, self.in_ch)
    }

    /// Output frames per input frame.
    fn ratio(&self) -> f64 {
        self.out_rate as f64 / self.in_rate as f64 / self.speed
    }

    /// Seconds of the book that one output frame stands for.
    pub fn secs_per_output_frame(&self) -> f64 {
        self.speed / self.out_rate as f64
    }

    /// Forgets buffered audio, after a seek.
    pub fn reset(&mut self) {
        self.carry = 0.0;
        if let Some(s) = &mut self.stretch {
            s.reset();
        }
    }

    /// Takes interleaved samples with the file's channels; returns interleaved
    /// samples with the device's channels and rate.
    pub fn process(&mut self, input: &[f32]) -> &[f32] {
        let frames = input.len() / self.in_ch;
        self.mapped.clear();
        for f in input.chunks_exact(self.in_ch) {
            for c in 0..self.out_ch {
                let v = match (self.in_ch, self.out_ch) {
                    // Stereo (or more) to mono: average the front pair.
                    (2.., 1) => (f[0] + f[1]) * 0.5,
                    _ => f[c.min(self.in_ch - 1)],
                };
                self.mapped.push(v);
            }
        }
        let ratio = self.ratio();
        let Some(stretch) = &mut self.stretch else {
            return &self.mapped;
        };
        let want = self.carry + frames as f64 * ratio;
        // The tolerance stops 0.99999… from losing a frame to float rounding.
        let n = (want + 1e-6).floor() as usize;
        self.carry = (want - n as f64).max(0.0);
        self.out.resize(n * self.out_ch, 0.0);
        stretch.process(&self.mapped, &mut self.out);
        &self.out
    }
}

/// Maps frames the device has played to a position in the book. Each chunk
/// sent to the device leaves a mark: the output frame it starts at, its
/// chapter, the chapter time it starts at, and the time one output frame stands for.
#[derive(Default)]
pub struct Clock {
    marks: VecDeque<(u64, usize, f64, f64)>,
}

impl Clock {
    pub fn clear(&mut self) {
        self.marks.clear();
    }

    pub fn mark(&mut self, at_frame: u64, chapter: usize, secs: f64, per_frame: f64) {
        self.marks.push_back((at_frame, chapter, secs, per_frame));
    }

    /// (chapter, position) after `played` output frames. Marks already passed are dropped.
    pub fn position(&mut self, played: u64) -> Option<(usize, f64)> {
        while self.marks.len() > 1 && self.marks[1].0 <= played {
            self.marks.pop_front();
        }
        let &(at, chapter, secs, per) = self.marks.front()?;
        Some((chapter, secs + played.saturating_sub(at) as f64 * per))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::frequency;

    fn sine(rate: u32, ch: usize, secs: f64, freq: f64) -> Vec<f32> {
        let n = (rate as f64 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (i as f64 / rate as f64 * freq * std::f64::consts::TAU).sin() as f32 * 0.5;
                std::iter::repeat_n(v, ch)
            })
            .collect()
    }

    /// Runs `input` through in 1024-frame chunks, as the player does.
    fn run(p: &mut Pipeline, input: &[f32], in_ch: usize) -> Vec<f32> {
        input.chunks(1024 * in_ch).flat_map(|c| p.process(c).to_vec()).collect()
    }

    #[test]
    fn same_rate_at_1x_passes_through_and_maps_channels() {
        let mut p = Pipeline::new(48_000, 1, 48_000, 2, 1.0);
        assert_eq!(p.process(&[0.1, 0.2]), [0.1, 0.1, 0.2, 0.2]);
        let mut p = Pipeline::new(48_000, 2, 48_000, 1, 1.0);
        assert_eq!(p.process(&[0.2, 0.4]), [0.3_f32]);
        let mut p = Pipeline::new(48_000, 6, 48_000, 2, 1.0);
        assert_eq!(p.process(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), [1.0, 2.0]);
    }

    #[test]
    fn rate_change_keeps_length_and_pitch() {
        let input = sine(44_100, 2, 2.0, 1_000.0);
        let mut p = Pipeline::new(44_100, 2, 48_000, 2, 1.0);
        let out = run(&mut p, &input, 2);
        assert_eq!(out.len() / 2, 96_000, "2 s at 48 kHz");
        // Skip the stretcher's start-up latency before measuring.
        let f = frequency(&out[2 * 10_000..], 2, 48_000);
        assert!((f - 1_000.0).abs() < 15.0, "pitch moved to {f} Hz");
    }

    #[test]
    fn faster_speed_is_shorter_with_the_same_pitch() {
        let input = sine(48_000, 1, 3.0, 500.0);
        let mut p = Pipeline::new(48_000, 1, 48_000, 1, 1.5);
        let out = run(&mut p, &input, 1);
        assert_eq!(out.len(), 96_000, "3 s at 1.5x is 2 s");
        let f = frequency(&out[10_000..], 1, 48_000);
        assert!((f - 500.0).abs() < 10.0, "pitch moved to {f} Hz");
        assert!((p.secs_per_output_frame() - 1.5 / 48_000.0).abs() < 1e-12);
    }

    #[test]
    fn speed_changes_mid_stream() {
        let input = sine(48_000, 1, 4.0, 500.0);
        let (first, rest) = input.split_at(48_000 * 2);
        let mut p = Pipeline::new(48_000, 1, 48_000, 1, 1.0);
        assert_eq!(run(&mut p, first, 1).len(), 96_000, "1x passes through");
        p.set_speed(2.0);
        let out = run(&mut p, rest, 1);
        assert_eq!(out.len(), 48_000, "2 s at 2x is 1 s");
        let f = frequency(&out[10_000..], 1, 48_000);
        assert!((f - 500.0).abs() < 10.0, "pitch moved to {f} Hz");
        p.set_speed(1.0);
        assert_eq!(p.process(&[0.25, 0.5]), [0.25, 0.5], "back to passthrough");
        p.set_speed(10.0);
        assert_eq!(p.speed, MAX_SPEED);
    }

    #[test]
    fn clock_follows_marks() {
        let mut c = Clock::default();
        assert_eq!(c.position(0), None);
        c.mark(0, 0, 10.0, 0.001);
        c.mark(1_000, 0, 11.0, 0.002);
        c.mark(2_000, 1, 0.0, 0.002);
        assert_eq!(c.position(500), Some((0, 10.5)));
        assert_eq!(c.position(1_500), Some((0, 12.0)));
        // A late mark doesn't move time backwards for frames before it.
        assert_eq!(c.position(1_000), Some((0, 11.0)));
        assert_eq!(c.position(2_500), Some((1, 1.0)), "into the next chapter");
    }
}
