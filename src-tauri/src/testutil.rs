//! Audio files generated for tests, so no binary fixtures are committed.

use std::path::Path;

/// A 16-bit PCM WAV of `secs` seconds: a sine at `freq` Hz (0 for silence),
/// the same on every channel.
pub fn wav_tone(path: &Path, rate: u32, channels: u16, secs: f64, freq: f64) {
    let frames = (rate as f64 * secs) as u32;
    let data_len = frames * channels as u32 * 2;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(channels * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v = (i as f64 / rate as f64 * freq * std::f64::consts::TAU).sin() * 0.5;
        let s = (v * i16::MAX as f64) as i16;
        for _ in 0..channels {
            b.extend_from_slice(&s.to_le_bytes());
        }
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

/// A silent mono WAV of `secs` seconds.
pub fn wav(path: &Path, secs: u32) {
    wav_tone(path, 8000, 1, secs as f64, 0.0);
}

/// Counts upward zero crossings of channel 0 to estimate the main frequency.
pub fn frequency(samples: &[f32], channels: usize, rate: u32) -> f64 {
    let ch0: Vec<f32> = samples.iter().step_by(channels).copied().collect();
    let ups = ch0.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f64 * rate as f64 / ch0.len() as f64
}
