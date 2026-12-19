//! Opens one audio file and decodes it to interleaved `f32` samples.

use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use crate::error::{Error, Result};

/// Symphonia's codecs plus libopus, which Symphonia lacks.
fn codecs() -> &'static CodecRegistry {
    static REG: OnceLock<CodecRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        r
    })
}

fn audio_err(path: &Path, e: impl std::fmt::Display) -> Error {
    Error::Other(format!("can't play {}: {e}", path.display()))
}

pub struct Source {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    pub rate: u32,
    pub channels: usize,
    /// Seconds; 0 when the file doesn't say.
    pub duration: f64,
    /// After an accurate seek, samples before this time (seconds) are dropped.
    skip_until: f64,
    buf: Vec<f32>,
    /// A chunk decoded by `open` to learn the format, returned by the first `next`.
    first: Option<f64>,
}

impl Source {
    pub fn open(path: &Path) -> Result<Source> {
        let file = File::open(path).map_err(|e| audio_err(path, e))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(x) = path.extension().and_then(|x| x.to_str()) {
            hint.with_extension(x);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| audio_err(path, e))?;
        let (track_id, time_base, rate, channels, duration, decoder) = {
            let track =
                format.default_track(TrackType::Audio).ok_or_else(|| audio_err(path, "no audio track"))?;
            let params = track
                .codec_params
                .as_ref()
                .and_then(|p| p.audio())
                .ok_or_else(|| audio_err(path, "no audio track"))?;
            let decoder = codecs()
                .make_audio_decoder(params, &AudioDecoderOptions::default())
                .map_err(|e| audio_err(path, e))?;
            let rate = params.sample_rate.unwrap_or(0);
            let duration = match (track.num_frames, track.duration, track.time_base) {
                (Some(n), _, _) if rate > 0 => n as f64 / rate as f64,
                (_, Some(d), Some(tb)) => d.get() as f64 * tb.numer.get() as f64 / tb.denom.get() as f64,
                _ => 0.0,
            };
            let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
            (track.id, track.time_base, rate, channels, duration, decoder)
        };
        let mut src = Source {
            format,
            decoder,
            track_id,
            time_base,
            rate,
            channels,
            duration,
            skip_until: 0.0,
            buf: Vec::new(),
            first: None,
        };
        // The decoder knows the real rate and channels (HE-AAC can differ from
        // the container), so decode one chunk now and keep it.
        let start = src.decode_next().map_err(|e| audio_err(path, e))?;
        if src.rate == 0 || src.channels == 0 {
            return Err(audio_err(path, "unknown sample rate or channels"));
        }
        src.first = start;
        Ok(src)
    }

    fn secs(&self, ts: Timestamp) -> f64 {
        match self.time_base {
            Some(tb) => ts.get() as f64 * tb.numer.get() as f64 / tb.denom.get() as f64,
            None => ts.get() as f64 / self.rate.max(1) as f64,
        }
    }

    /// Decodes the next packet into `buf`; returns its start time, or `None` at the end.
    fn decode_next(&mut self) -> Result<Option<f64>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(None),
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(Error::Other(e.to_string())),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let start = self.secs(packet.pts);
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    if buf.frames() == 0 {
                        continue;
                    }
                    self.rate = buf.spec().rate();
                    self.channels = buf.spec().channels().count();
                    buf.copy_to_vec_interleaved(&mut self.buf);
                    return Ok(Some(start));
                }
                // A damaged packet is skipped, as players do.
                Err(SymError::DecodeError(_)) => continue,
                Err(e) => return Err(Error::Other(e.to_string())),
            }
        }
    }

    /// The next chunk: its start time in seconds and interleaved samples.
    /// `None` at the end of the file.
    pub fn next(&mut self) -> Result<Option<(f64, &[f32])>> {
        loop {
            let start = match self.first.take() {
                Some(s) => s,
                None => match self.decode_next()? {
                    Some(s) => s,
                    None => return Ok(None),
                },
            };
            let frames = self.buf.len() / self.channels;
            let end = start + frames as f64 / self.rate as f64;
            if end <= self.skip_until {
                continue;
            }
            let drop = ((self.skip_until - start).max(0.0) * self.rate as f64) as usize;
            let drop = drop.min(frames);
            self.skip_until = 0.0;
            let begin = start + drop as f64 / self.rate as f64;
            return Ok(Some((begin, &self.buf[drop * self.channels..])));
        }
    }

    /// Moves to `secs`; the next chunk starts there.
    pub fn seek(&mut self, secs: f64) -> Result<()> {
        let secs = secs.max(0.0);
        let time = Time::try_from_secs_f64(secs).unwrap_or(Time::ZERO);
        self.format
            .seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track_id) })
            .map_err(|e| Error::Other(format!("seek failed: {e}")))?;
        self.decoder.reset();
        self.first = None;
        self.skip_until = secs;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{frequency, wav_tone};

    fn decode_all(src: &mut Source) -> (Option<f64>, Vec<f32>) {
        let mut out = Vec::new();
        let mut first = None;
        while let Some((t, s)) = src.next().unwrap() {
            first.get_or_insert(t);
            out.extend_from_slice(s);
        }
        (first, out)
    }

    #[test]
    fn decodes_a_whole_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.wav");
        wav_tone(&p, 44_100, 2, 2.0, 441.0);
        let mut src = Source::open(&p).unwrap();
        assert_eq!((src.rate, src.channels), (44_100, 2));
        assert!((src.duration - 2.0).abs() < 1e-6);
        let (first, samples) = decode_all(&mut src);
        assert_eq!(first, Some(0.0));
        assert_eq!(samples.len(), 44_100 * 2 * 2);
        assert!((frequency(&samples, 2, 44_100) - 441.0).abs() < 2.0);
    }

    #[test]
    fn seek_lands_on_the_time_asked() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.wav");
        wav_tone(&p, 8_000, 1, 3.0, 0.0);
        let mut src = Source::open(&p).unwrap();
        src.seek(1.25).unwrap();
        let (first, samples) = decode_all(&mut src);
        assert!((first.unwrap() - 1.25).abs() < 0.01, "started at {first:?}");
        let left = samples.len() as f64 / 8_000.0;
        assert!((left - 1.75).abs() < 0.01, "{left} s left");
    }

    #[test]
    fn junk_is_an_error_not_a_panic() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.mp3");
        std::fs::write(&p, b"not audio at all").unwrap();
        assert!(Source::open(&p).is_err());
        assert!(Source::open(&d.path().join("missing.mp3")).is_err());
    }
}
