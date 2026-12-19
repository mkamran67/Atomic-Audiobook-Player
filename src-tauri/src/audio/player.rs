//! The player thread. It owns the file being played, the pipeline and the
//! output device; commands arrive over a channel. Samples reach the device
//! through a lock-free ring buffer, so the device callback never waits.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;

use super::decode::Source;
use super::effects::{Effects, Settings};
use super::pipeline::{Clock, Pipeline};
use crate::error::{Error, Result};

/// About half a second of audio waits for the device.
const BUFFER_SECS: f64 = 0.5;
const STATE_EVERY: Duration = Duration::from_millis(250);

pub enum Cmd {
    Load { path: PathBuf, start: f64 },
    Play,
    Pause,
    Seek(f64),
    SetSpeed(f64),
    SetEffects(Settings),
    DeviceFailed(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub path: Option<String>,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
}

pub enum Event {
    State(Status),
    Ended,
    Error(String),
}

/// The handle commands go through; the thread stops when it is dropped.
pub struct Player {
    tx: Sender<Cmd>,
}

impl Player {
    pub fn spawn(emit: impl Fn(Event) + Send + 'static) -> Player {
        let (tx, rx) = mpsc::channel();
        let device_tx = tx.clone();
        std::thread::Builder::new()
            .name("player".into())
            .spawn(move || Thread::new(device_tx, Box::new(emit)).run(rx))
            .expect("could not start the player thread");
        Player { tx }
    }

    pub fn send(&self, cmd: Cmd) -> Result<()> {
        self.tx.send(cmd).map_err(|_| Error::Other("the player has stopped".into()))
    }
}

/// What the device callback shares with the player thread.
struct Output {
    _stream: cpal::Stream,
    producer: rtrb::Producer<f32>,
    played: Arc<AtomicU64>,
    flush: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    /// EQ, volume and boost changes for the callback, which applies them at once.
    settings: rtrb::Producer<Settings>,
    rate: u32,
    channels: usize,
}

impl Output {
    /// Opens the default output device. shortcut: f32 devices only (every
    /// macOS device is); other formats wait for the Linux and Windows catch-up.
    fn open(tx: Sender<Cmd>, initial: Settings) -> Result<Output> {
        let fail = |e: &dyn std::fmt::Display| Error::Other(format!("audio output: {e}"));
        let device = cpal::default_host().default_output_device().ok_or_else(|| fail(&"no output device"))?;
        let config = device.default_output_config().map_err(|e| fail(&e))?;
        if config.sample_format() != cpal::SampleFormat::F32 {
            return Err(fail(&format!("unsupported sample format {}", config.sample_format())));
        }
        let config: cpal::StreamConfig = config.into();
        let rate = config.sample_rate;
        let channels = config.channels as usize;
        let (producer, mut consumer) =
            rtrb::RingBuffer::new((rate as f64 * BUFFER_SECS) as usize * channels);
        let played = Arc::new(AtomicU64::new(0));
        let flush = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(true));
        let (p, f, z) = (played.clone(), flush.clone(), paused.clone());
        let (settings, mut settings_rx) = rtrb::RingBuffer::new(8);
        let mut effects = Effects::new(rate, channels, initial);
        let stream = device
            .build_output_stream(
                config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    let mut frames = 0;
                    let mut latest = None;
                    while let Ok(s) = settings_rx.pop() {
                        latest = Some(s);
                    }
                    if let Some(s) = latest {
                        effects.set(s);
                    }
                    if f.load(Ordering::Acquire) {
                        while consumer.pop().is_ok() {
                            frames += 1;
                        }
                        frames /= channels as u64;
                        f.store(false, Ordering::Release);
                    }
                    if z.load(Ordering::Relaxed) {
                        data.fill(0.0);
                    } else {
                        for frame in data.chunks_mut(channels) {
                            // Whole frames only, so channels never swap.
                            if consumer.slots() < channels {
                                frame.fill(0.0);
                                continue;
                            }
                            for s in frame {
                                *s = consumer.pop().unwrap_or(0.0);
                            }
                            frames += 1;
                        }
                        effects.process(data);
                    }
                    p.fetch_add(frames, Ordering::Relaxed);
                },
                move |e| {
                    let _ = tx.send(Cmd::DeviceFailed(e.to_string()));
                },
                None,
            )
            .map_err(|e| fail(&e))?;
        stream.play().map_err(|e| fail(&e))?;
        Ok(Output { _stream: stream, producer, played, flush, paused, settings, rate, channels })
    }

    /// Drops what is waiting for the device; returns once the device has done so.
    fn flush(&self) {
        self.flush.store(true, Ordering::Release);
        let until = Instant::now() + Duration::from_millis(200);
        while self.flush.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

struct Thread {
    device_tx: Sender<Cmd>,
    emit: Box<dyn Fn(Event) + Send>,
    out: Option<Output>,
    src: Option<Source>,
    path: Option<String>,
    pipe: Option<Pipeline>,
    clock: Clock,
    /// Processed samples not yet in the ring buffer.
    pending: Vec<f32>,
    pending_at: usize,
    /// Output frames handed to the pipeline so far (they reach the device in order).
    queued: u64,
    pushed: u64,
    eof: bool,
    playing: bool,
    speed: f64,
    /// Kept here so they apply to a device opened later, before anything plays.
    effects: Settings,
    last_state: Instant,
    last_position: f64,
}

impl Thread {
    fn new(device_tx: Sender<Cmd>, emit: Box<dyn Fn(Event) + Send>) -> Self {
        Thread {
            device_tx,
            emit,
            out: None,
            src: None,
            path: None,
            pipe: None,
            clock: Clock::default(),
            pending: Vec::new(),
            pending_at: 0,
            queued: 0,
            pushed: 0,
            eof: false,
            playing: false,
            speed: 1.0,
            effects: Settings::default(),
            last_state: Instant::now(),
            last_position: 0.0,
        }
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            let wait = if self.playing { Duration::from_millis(10) } else { Duration::from_millis(100) };
            match rx.recv_timeout(wait) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(cmd) = rx.try_recv() {
                self.handle(cmd);
            }
            if let Err(e) = self.fill() {
                self.fail(e.to_string());
            }
            self.tick();
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        let result = match cmd {
            Cmd::Load { path, start } => self.load(path, start),
            Cmd::Play => self.set_playing(true),
            Cmd::Pause => self.set_playing(false),
            Cmd::Seek(secs) => self.seek(secs),
            Cmd::SetSpeed(speed) => self.set_speed(speed),
            Cmd::SetEffects(s) => {
                self.effects = s;
                if let Some(out) = &mut self.out {
                    // Full only if the callback has stopped; the next device gets `self.effects`.
                    let _ = out.settings.push(s);
                }
                Ok(())
            }
            Cmd::DeviceFailed(e) => {
                // shortcut: playback stops; step 4d reopens the new device and carries on.
                self.out = None;
                self.playing = false;
                Err(Error::Other(format!("audio output stopped: {e}")))
            }
        };
        if let Err(e) = result {
            self.fail(e.to_string());
        }
        self.send_state();
    }

    fn fail(&mut self, message: String) {
        eprintln!("[player] {message}");
        (self.emit)(Event::Error(message));
    }

    fn output(&mut self) -> Result<&Output> {
        if self.out.is_none() {
            self.out = Some(Output::open(self.device_tx.clone(), self.effects)?);
        }
        Ok(self.out.as_ref().expect("just opened"))
    }

    fn load(&mut self, path: PathBuf, start: f64) -> Result<()> {
        self.playing = false;
        self.src = None;
        self.path = None;
        let src = Source::open(&path)?;
        let out = self.output()?;
        out.paused.store(true, Ordering::Relaxed);
        let (rate, channels) = (out.rate, out.channels);
        self.pipe = Some(Pipeline::new(src.rate, src.channels, rate, channels, self.speed));
        self.src = Some(src);
        self.path = Some(path.to_string_lossy().into_owned());
        self.restart_at(start)
    }

    fn seek(&mut self, secs: f64) -> Result<()> {
        if self.src.is_none() {
            return Ok(());
        }
        self.restart_at(secs)
    }

    /// Audio already buffered was made at the old speed, so it is dropped and
    /// playback continues from where the listener is.
    fn set_speed(&mut self, speed: f64) -> Result<()> {
        self.speed = speed;
        if self.src.is_none() {
            return Ok(());
        }
        let at = self.position();
        if let Some(p) = &mut self.pipe {
            p.set_speed(speed);
        }
        self.restart_at(at)
    }

    /// Empties every buffer and continues from `secs`.
    fn restart_at(&mut self, secs: f64) -> Result<()> {
        let Some(src) = &mut self.src else { return Ok(()) };
        let secs = if src.duration > 0.0 { secs.clamp(0.0, src.duration) } else { secs.max(0.0) };
        src.seek(secs)?;
        if let Some(p) = &mut self.pipe {
            p.reset();
        }
        self.pending.clear();
        self.pending_at = 0;
        self.eof = false;
        self.clock.clear();
        if let Some(out) = &self.out {
            out.flush();
            self.queued = out.played.load(Ordering::Relaxed);
            self.pushed = self.queued;
        }
        self.last_position = secs;
        Ok(())
    }

    fn set_playing(&mut self, on: bool) -> Result<()> {
        if self.src.is_none() {
            return Ok(());
        }
        if on && self.eof && self.drained() {
            // Play after the end starts the file again.
            self.restart_at(0.0)?;
        }
        self.output()?;
        self.playing = on;
        if let Some(out) = &self.out {
            out.paused.store(!on, Ordering::Relaxed);
        }
        Ok(())
    }

    fn drained(&self) -> bool {
        self.pending_at >= self.pending.len()
            && self.out.as_ref().is_none_or(|o| o.played.load(Ordering::Relaxed) >= self.pushed)
    }

    /// Tops up the ring buffer from the pipeline, decoding as needed.
    fn fill(&mut self) -> Result<()> {
        let (Some(out), Some(src), Some(pipe)) = (&mut self.out, &mut self.src, &mut self.pipe) else {
            return Ok(());
        };
        let ch = out.channels;
        loop {
            while self.pending_at < self.pending.len() {
                if out.producer.slots() < ch {
                    return Ok(());
                }
                for &s in &self.pending[self.pending_at..self.pending_at + ch] {
                    let _ = out.producer.push(s);
                }
                self.pending_at += ch;
                self.pushed += 1;
            }
            if self.eof {
                return Ok(());
            }
            match src.next()? {
                None => self.eof = true,
                Some((start, samples)) => {
                    let per_frame = pipe.secs_per_output_frame();
                    let processed = pipe.process(samples);
                    self.clock.mark(self.queued, start, per_frame);
                    self.queued += (processed.len() / ch) as u64;
                    self.pending.clear();
                    self.pending.extend_from_slice(processed);
                    self.pending_at = 0;
                }
            }
        }
    }

    fn position(&mut self) -> f64 {
        if let Some(out) = &self.out
            && let Some(p) = self.clock.position(out.played.load(Ordering::Relaxed))
        {
            self.last_position = p;
        }
        let dur = self.src.as_ref().map_or(0.0, |s| s.duration);
        if dur > 0.0 { self.last_position.min(dur) } else { self.last_position }
    }

    fn tick(&mut self) {
        if self.playing && self.eof && self.drained() {
            self.playing = false;
            if let Some(out) = &self.out {
                out.paused.store(true, Ordering::Relaxed);
            }
            self.send_state();
            (self.emit)(Event::Ended);
            return;
        }
        if self.playing && self.last_state.elapsed() >= STATE_EVERY {
            self.send_state();
        }
    }

    fn send_state(&mut self) {
        self.last_state = Instant::now();
        let status = Status {
            path: self.path.clone(),
            playing: self.playing,
            position: self.position(),
            duration: self.src.as_ref().map_or(0.0, |s| s.duration),
        };
        (self.emit)(Event::State(status));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::wav_tone;
    use std::sync::Mutex;

    /// Plays through the real output device, so it is not run by default:
    /// `cargo test -- --ignored player_on_the_real_device`.
    #[test]
    #[ignore]
    fn player_on_the_real_device() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("silence.wav");
        wav_tone(&p, 44_100, 2, 2.0, 0.0);

        let states = Arc::new(Mutex::new(Vec::<Status>::new()));
        let ended = Arc::new(AtomicBool::new(false));
        let errors = Arc::new(Mutex::new(Vec::<String>::new()));
        let (s, e, x) = (states.clone(), ended.clone(), errors.clone());
        let player = Player::spawn(move |ev| match ev {
            Event::State(st) => s.lock().unwrap().push(st),
            Event::Ended => e.store(true, Ordering::SeqCst),
            Event::Error(m) => x.lock().unwrap().push(m),
        });

        player.send(Cmd::Load { path: p.clone(), start: 0.5 }).unwrap();
        player.send(Cmd::Play).unwrap();
        std::thread::sleep(Duration::from_millis(600));
        let mid = states.lock().unwrap().last().cloned().unwrap();
        assert!(mid.playing, "{mid:?}");
        assert!((mid.duration - 2.0).abs() < 0.01);
        assert!(mid.position > 0.7 && mid.position < 1.4, "position {}", mid.position);

        player.send(Cmd::Pause).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let paused = states.lock().unwrap().last().cloned().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!paused.playing);

        // At 2x, position moves twice as fast as the clock.
        player.send(Cmd::SetEffects(Settings { bands: [6.0; 5], volume: 0.5, boost: true })).unwrap();
        player.send(Cmd::Seek(0.2)).unwrap();
        player.send(Cmd::SetSpeed(2.0)).unwrap();
        player.send(Cmd::Play).unwrap();
        let wait_for_state = || {
            let n = states.lock().unwrap().len();
            while states.lock().unwrap().len() == n {
                std::thread::sleep(Duration::from_millis(1));
            }
            (Instant::now(), states.lock().unwrap().last().cloned().unwrap())
        };
        std::thread::sleep(Duration::from_millis(100));
        let (t0, a) = wait_for_state();
        std::thread::sleep(Duration::from_millis(300));
        let (t1, b) = wait_for_state();
        assert!(a.playing && b.playing);
        let rate = (b.position - a.position) / (t1 - t0).as_secs_f64();
        assert!((rate - 2.0).abs() < 0.4, "moved {rate}x");
        player.send(Cmd::Pause).unwrap();
        player.send(Cmd::SetSpeed(1.0)).unwrap();

        player.send(Cmd::Seek(1.5)).unwrap();
        player.send(Cmd::Play).unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        while !ended.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ended.load(Ordering::SeqCst), "never ended");
        let last = states.lock().unwrap().last().cloned().unwrap();
        assert!(!last.playing && (last.position - 2.0).abs() < 0.1, "{last:?}");
        assert!(errors.lock().unwrap().is_empty(), "{:?}", errors.lock().unwrap());
    }
}
