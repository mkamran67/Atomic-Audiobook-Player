//! What the device callback does to every sample: the 5-band EQ, volume with
//! the 2x boost, then a peak limiter so boost and EQ never clip.

pub const BANDS_HZ: [f64; 5] = [60.0, 250.0, 1_000.0, 4_000.0, 16_000.0];
const Q: f64 = 1.4;
const MAX_DB: f32 = 12.0;
const CEILING: f32 = 0.98;
const RAMP_SECS: f64 = 0.01;
const RELEASE_SECS: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Gain of each band in dB.
    pub bands: [f32; 5],
    pub volume: f32,
    pub boost: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { bands: [0.0; 5], volume: 1.0, boost: false }
    }
}

impl Settings {
    fn gain(&self) -> f32 {
        self.volume.clamp(0.0, 1.0) * if self.boost { 2.0 } else { 1.0 }
    }
}

/// RBJ peaking filter coefficients, normalised by a0.
#[derive(Clone, Copy)]
struct Coeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coeffs {
    fn peaking(rate: u32, freq: f64, db: f64) -> Coeffs {
        let a = 10f64.powf(db / 40.0);
        let w0 = std::f64::consts::TAU * freq / rate as f64;
        let alpha = w0.sin() / (2.0 * Q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha / a;
        Coeffs {
            b0: (1.0 + alpha * a) / a0,
            b1: -2.0 * cos / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }
}

pub struct Effects {
    rate: u32,
    channels: usize,
    /// The bands in use: (band index, coefficients). Flat bands are left out.
    filters: Vec<(usize, Coeffs)>,
    /// Transposed direct form II state, two values per band per channel.
    state: Vec<[f64; 2]>,
    gain: f32,
    target: f32,
    ramp_step: f32,
    limit: f32,
    release: f32,
}

impl Effects {
    pub fn new(rate: u32, channels: usize, settings: Settings) -> Self {
        let mut e = Effects {
            rate,
            channels,
            filters: Vec::with_capacity(5),
            state: vec![[0.0; 2]; 5 * channels],
            gain: settings.gain(),
            target: 0.0,
            ramp_step: (1.0 / (RAMP_SECS * rate as f64)) as f32,
            limit: 1.0,
            release: (1.0 - (-1.0 / (RELEASE_SECS * rate as f64)).exp()) as f32,
        };
        e.set(settings);
        e
    }

    /// Runs in the device callback, so it doesn't allocate.
    pub fn set(&mut self, s: Settings) {
        self.target = s.gain();
        self.filters.clear();
        for (i, (&db, &freq)) in s.bands.iter().zip(&BANDS_HZ).enumerate() {
            let db = if db.is_finite() { db.clamp(-MAX_DB, MAX_DB) } else { 0.0 };
            if db.abs() < 0.01 || freq >= self.rate as f64 / 2.0 {
                continue;
            }
            self.filters.push((i, Coeffs::peaking(self.rate, freq, db as f64)));
        }
        // Bands no longer in use start from silence if they come back.
        for (i, st) in self.state.iter_mut().enumerate() {
            if !self.filters.iter().any(|&(b, _)| b == i % 5) {
                *st = [0.0; 2];
            }
        }
    }

    /// Processes interleaved samples in place.
    pub fn process(&mut self, data: &mut [f32]) {
        for frame in data.chunks_exact_mut(self.channels) {
            if self.gain != self.target {
                let d = self.target - self.gain;
                self.gain += d.clamp(-self.ramp_step, self.ramp_step);
            }
            let mut peak = 0f32;
            for (c, s) in frame.iter_mut().enumerate() {
                let mut x = *s as f64;
                for &(b, k) in &self.filters {
                    let st = &mut self.state[c * 5 + b];
                    let y = k.b0 * x + st[0];
                    st[0] = k.b1 * x - k.a1 * y + st[1];
                    st[1] = k.b2 * x - k.a2 * y;
                    x = y;
                }
                *s = x as f32 * self.gain;
                peak = peak.max(s.abs());
            }
            // shortcut: no look-ahead, so the attack is hard; add look-ahead if it sounds harsh.
            let need = if peak > CEILING { CEILING / peak } else { 1.0 };
            self.limit = (self.limit + (1.0 - self.limit) * self.release).min(need);
            if self.limit < 1.0 {
                for s in frame {
                    *s *= self.limit;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn sine(freq: f64, amp: f32, secs: f64) -> Vec<f32> {
        let n = (RATE as f64 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (i as f64 / RATE as f64 * freq * std::f64::consts::TAU).sin() as f32 * amp;
                [v, v]
            })
            .collect()
    }

    /// RMS of the second half, past the filters settling.
    fn rms(x: &[f32]) -> f64 {
        let tail = &x[x.len() / 2..];
        (tail.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt()
    }

    fn db_change(settings: Settings, freq: f64) -> f64 {
        let input = sine(freq, 0.1, 1.0);
        let mut out = input.clone();
        Effects::new(RATE, 2, settings).process(&mut out);
        20.0 * (rms(&out) / rms(&input)).log10()
    }

    fn band(i: usize, db: f32) -> Settings {
        let mut s = Settings::default();
        s.bands[i] = db;
        s
    }

    #[test]
    fn flat_settings_change_nothing() {
        let input = sine(1_000.0, 0.5, 0.2);
        let mut out = input.clone();
        Effects::new(RATE, 2, Settings::default()).process(&mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn each_band_boosts_and_cuts_at_its_centre() {
        for (i, &f) in BANDS_HZ.iter().enumerate() {
            let up = db_change(band(i, 6.0), f);
            assert!((up - 6.0).abs() < 0.3, "band {f} Hz +6 gave {up:.2} dB");
            let down = db_change(band(i, -6.0), f);
            assert!((down + 6.0).abs() < 0.3, "band {f} Hz -6 gave {down:.2} dB");
        }
    }

    #[test]
    fn a_far_band_leaves_other_frequencies_alone() {
        let d = db_change(band(4, 12.0), 1_000.0);
        assert!(d.abs() < 0.3, "16 kHz band moved 1 kHz by {d:.2} dB");
    }

    #[test]
    fn boost_and_eq_never_clip() {
        let mut s = band(2, 12.0);
        s.boost = true;
        let mut out = sine(1_000.0, 0.9, 0.5);
        Effects::new(RATE, 2, s).process(&mut out);
        let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak <= CEILING + 1e-6, "peak {peak}");
        assert!(peak > 0.9, "the limiter shouldn't crush it: peak {peak}");
    }

    #[test]
    fn volume_ramps_to_its_new_level() {
        let input = sine(1_000.0, 0.5, 0.5);
        let mut out = input.clone();
        let mut e = Effects::new(RATE, 2, Settings::default());
        e.set(Settings { volume: 0.5, ..Settings::default() });
        e.process(&mut out);
        // Mid-ramp at frame 60 (a peak of the tone): between the two levels.
        let i = 2 * 60;
        assert!(out[i].abs() < input[i].abs() && out[i].abs() > input[i].abs() * 0.5);
        let ratio = rms(&out) / rms(&input);
        assert!((ratio - 0.5).abs() < 1e-3, "ratio {ratio}");
    }
}
