//! The player thread. It owns the book being played, the pipeline and the
//! output device; commands arrive over a channel. Samples reach the device
//! through a lock-free ring buffer, so the device callback never waits.
//! Chapters follow each other with no gap, and the thread reports where the
//! listener is (`Event::Save`) so it can be stored.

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
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// A book to play: its chapter files with their expected durations (seconds),
/// and where to start.
pub struct Book {
    pub id: String,
    pub chapters: Vec<(PathBuf, f64)>,
    pub chapter: usize,
    pub position: f64,
}

pub enum Cmd {
    Open(Book),
    Play,
    Pause,
    Seek(f64),
    Chapter(usize),
    Finish,
    Save(Sender<()>),
    SetSpeed(f64),
    SetEffects(Settings),
    DeviceFailed(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub book_id: Option<String>,
    pub chapter: usize,
    pub playing: bool,
    /// Position and duration of the chapter being heard.
    pub position: f64,
    pub duration: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    State(Status),
    /// Where the listener is in a book, to be stored. `progress` is 0–100.
    Save { book_id: String, chapter: usize, position: f64, progress: f64, finished: bool },
    Ended,
    Error(String),
}

/// Book progress in percent from time listened.
pub fn book_progress(durations: &[f64], chapter: usize, position: f64) -> f64 {
    let total: f64 = durations.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let chapter = chapter.min(durations.len());
    let before: f64 = durations[..chapter].iter().sum();
    let here = durations.get(chapter).map_or(0.0, |&d| position.clamp(0.0, d));
    ((before + here) / total * 100.0).clamp(0.0, 100.0)
}

type Opener = Box<dyn FnMut(Sender<Cmd>, Settings) -> Result<Output> + Send>;

/// The handle commands go through; the thread stops when it is dropped.
pub struct Player {
    tx: Sender<Cmd>,
}

impl Player {
    pub fn spawn(emit: impl Fn(Event) + Send + 'static) -> Player {
        Self::spawn_with(Box::new(Output::open), emit)
    }

    fn spawn_with(opener: Opener, emit: impl Fn(Event) + Send + 'static) -> Player {
        let (tx, rx) = mpsc::channel();
        let device_tx = tx.clone();
        std::thread::Builder::new()
            .name("player".into())
            .spawn(move || Thread::new(device_tx, opener, Box::new(emit)).run(rx))
            .expect("could not start the player thread");
        Player { tx }
    }

    pub fn send(&self, cmd: Cmd) -> Result<()> {
        self.tx.send(cmd).map_err(|_| Error::Other("the player has stopped".into()))
    }

    /// Stores the position now and waits (up to a second) until it is stored.
    pub fn save_and_wait(&self) {
        let (tx, rx) = mpsc::channel();
        if self.send(Cmd::Save(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    }
}

/// What the device callback shares with the player thread.
struct Output {
    /// Keeps the stream (or the test stand-in) running.
    _keep: Box<dyn std::any::Any>,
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
        Ok(Output { _keep: Box::new(stream), producer, played, flush, paused, settings, rate, channels })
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
    opener: Opener,
    emit: Box<dyn Fn(Event) + Send>,
    out: Option<Output>,
    book_id: Option<String>,
    files: Vec<PathBuf>,
    durations: Vec<f64>,
    /// The chapter being decoded; the one being heard comes from `clock`.
    decoding: usize,
    src: Option<Source>,
    pipe: Option<Pipeline>,
    clock: Clock,
    /// Processed samples not yet in the ring buffer.
    pending: Vec<f32>,
    pending_at: usize,
    /// Output frames handed to the pipeline so far (they reach the device in order).
    queued: u64,
    pushed: u64,
    /// No chapters left to decode.
    eof: bool,
    playing: bool,
    speed: f64,
    /// Kept here so they apply to a device opened later, before anything plays.
    effects: Settings,
    last_state: Instant,
    last_save: Instant,
    last_position: (usize, f64),
    heard_chapter: usize,
    /// Something was played or moved since the book was opened, so it is worth saving.
    touched: bool,
}

impl Thread {
    fn new(device_tx: Sender<Cmd>, opener: Opener, emit: Box<dyn Fn(Event) + Send>) -> Self {
        Thread {
            device_tx,
            opener,
            emit,
            out: None,
            book_id: None,
            files: Vec::new(),
            durations: Vec::new(),
            decoding: 0,
            src: None,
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
            last_save: Instant::now(),
            last_position: (0, 0.0),
            heard_chapter: 0,
            touched: false,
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
            self.fill();
            self.tick();
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        let result = match cmd {
            Cmd::Open(book) => self.open(book),
            Cmd::Play => self.set_playing(true),
            Cmd::Pause => self.set_playing(false),
            Cmd::Seek(secs) => {
                let (ch, _) = self.position();
                self.touched |= self.book_id.is_some();
                self.restart_at(ch, secs).map(|_| self.save(false))
            }
            Cmd::Chapter(ch) => {
                self.touched |= self.book_id.is_some();
                self.restart_at(ch, 0.0).map(|_| self.save(false))
            }
            Cmd::Finish => {
                let r = self.set_playing(false);
                self.finish();
                r
            }
            Cmd::Save(reply) => {
                self.save(false);
                let _ = reply.send(());
                Ok(())
            }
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
                self.save(false);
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
            self.out = Some((self.opener)(self.device_tx.clone(), self.effects)?);
        }
        Ok(self.out.as_ref().expect("just opened"))
    }

    fn open(&mut self, book: Book) -> Result<()> {
        // The book being left keeps its place.
        self.save(false);
        self.playing = false;
        self.src = None;
        self.pipe = None;
        self.book_id = None;
        let out = self.output()?;
        out.paused.store(true, Ordering::Relaxed);
        if book.chapters.is_empty() {
            return Err(Error::Other("this book has no chapters".into()));
        }
        (self.files, self.durations) = book.chapters.into_iter().unzip();
        self.book_id = Some(book.id);
        self.touched = false;
        self.restart_at(book.chapter, book.position)
    }

    /// Opens the first chapter from `from` on that can be opened, reporting
    /// the ones that can't. Returns false when none is left.
    fn open_source(&mut self, from: usize) -> bool {
        for ch in from..self.files.len() {
            match Source::open(&self.files[ch]) {
                Ok(src) => {
                    if src.duration > 0.0 {
                        self.durations[ch] = src.duration;
                    }
                    let (rate, channels) =
                        self.out.as_ref().map_or((src.rate, src.channels), |o| (o.rate, o.channels));
                    // Same format: the pipeline carries on, so there is no gap.
                    // shortcut: the stretcher's tail is lost when the format changes between
                    // chapters (rare in one book); flush it if it is audible.
                    if self.pipe.as_ref().is_none_or(|p| p.input() != (src.rate, src.channels)) {
                        self.pipe = Some(Pipeline::new(src.rate, src.channels, rate, channels, self.speed));
                    }
                    self.src = Some(src);
                    self.decoding = ch;
                    return true;
                }
                Err(e) => self.fail(format!("skipping chapter {}: {e}", ch + 1)),
            }
        }
        self.src = None;
        false
    }

    /// Drops everything waiting for the device.
    fn drop_buffered(&mut self) {
        self.pending.clear();
        self.pending_at = 0;
        self.clock.clear();
        if let Some(out) = &self.out {
            out.flush();
            self.queued = out.played.load(Ordering::Relaxed);
            self.pushed = self.queued;
        }
    }

    /// Empties every buffer and continues from `secs` into chapter `ch`.
    fn restart_at(&mut self, ch: usize, secs: f64) -> Result<()> {
        if self.book_id.is_none() {
            return Ok(());
        }
        let ch = ch.min(self.files.len() - 1);
        self.drop_buffered();
        if !(self.src.is_some() && self.decoding == ch) {
            self.src = None;
            if !self.open_source(ch) {
                self.eof = true;
                return Err(Error::Other("no chapter of this book could be opened".into()));
            }
        }
        let ch = self.decoding;
        let src = self.src.as_mut().expect("opened above");
        let secs = if src.duration > 0.0 { secs.clamp(0.0, src.duration) } else { secs.max(0.0) };
        if let Err(e) = src.seek(secs) {
            self.src = None;
            self.eof = true;
            return Err(e);
        }
        if let Some(p) = &mut self.pipe {
            p.reset();
        }
        self.eof = false;
        self.last_position = (ch, secs);
        self.heard_chapter = ch;
        Ok(())
    }

    fn set_speed(&mut self, speed: f64) -> Result<()> {
        self.speed = speed;
        let (ch, at) = self.position();
        if let Some(p) = &mut self.pipe {
            p.set_speed(speed);
        }
        if self.src.is_none() {
            return Ok(());
        }
        self.restart_at(ch, at)
    }

    fn set_playing(&mut self, on: bool) -> Result<()> {
        if self.book_id.is_none() {
            return Ok(());
        }
        if on && self.eof && self.drained() {
            // Play after the end starts the book again.
            self.restart_at(0, 0.0)?;
        }
        self.output()?;
        let was = self.playing;
        self.playing = on;
        if let Some(out) = &self.out {
            out.paused.store(!on, Ordering::Relaxed);
        }
        if on {
            self.touched = true;
        } else if was {
            self.save(false);
        }
        Ok(())
    }

    fn drained(&self) -> bool {
        self.pending_at >= self.pending.len()
            && self.out.as_ref().is_none_or(|o| o.played.load(Ordering::Relaxed) >= self.pushed)
    }

    /// Tops up the ring buffer from the pipeline, decoding as needed and
    /// moving on to the next chapter when one runs out.
    fn fill(&mut self) {
        let Some(ch) = self.out.as_ref().map(|o| o.channels) else { return };
        loop {
            {
                let out = self.out.as_mut().expect("checked above");
                while self.pending_at < self.pending.len() {
                    if out.producer.slots() < ch {
                        return;
                    }
                    for &s in &self.pending[self.pending_at..self.pending_at + ch] {
                        let _ = out.producer.push(s);
                    }
                    self.pending_at += ch;
                    self.pushed += 1;
                }
            }
            if self.eof {
                return;
            }
            let (Some(src), Some(pipe)) = (&mut self.src, &mut self.pipe) else {
                self.eof = true;
                return;
            };
            let failed = match src.next() {
                Ok(Some((start, samples))) => {
                    let per_frame = pipe.secs_per_output_frame();
                    let processed = pipe.process(samples);
                    self.clock.mark(self.queued, self.decoding, start, per_frame);
                    self.queued += (processed.len() / ch) as u64;
                    self.pending.clear();
                    self.pending.extend_from_slice(processed);
                    self.pending_at = 0;
                    continue;
                }
                Ok(None) => None,
                Err(e) => Some(e.to_string()),
            };
            if let Some(e) = failed {
                self.fail(format!("chapter {}: {e}", self.decoding + 1));
            }
            let next = self.decoding + 1;
            self.src = None;
            if !self.open_source(next) {
                self.eof = true;
            }
        }
    }

    fn position(&mut self) -> (usize, f64) {
        if let Some(out) = &self.out
            && let Some(p) = self.clock.position(out.played.load(Ordering::Relaxed))
        {
            self.last_position = p;
        }
        let (ch, secs) = self.last_position;
        match self.durations.get(ch) {
            Some(&d) if d > 0.0 => (ch, secs.min(d)),
            _ => (ch, secs),
        }
    }

    fn save(&mut self, finished: bool) {
        let Some(id) = self.book_id.clone() else { return };
        if !finished && !self.touched {
            return;
        }
        self.last_save = Instant::now();
        let (chapter, position) = self.position();
        let progress = if finished { 100.0 } else { book_progress(&self.durations, chapter, position) };
        (self.emit)(Event::Save { book_id: id, chapter, position, progress, finished });
    }

    /// The book is done: stored as finished, and Play starts it again.
    fn finish(&mut self) {
        if self.book_id.is_none() {
            return;
        }
        self.save(true);
        self.touched = false;
        self.drop_buffered();
        self.src = None;
        self.eof = true;
    }

    fn tick(&mut self) {
        if self.playing && self.eof && self.drained() {
            self.playing = false;
            if let Some(out) = &self.out {
                out.paused.store(true, Ordering::Relaxed);
            }
            self.finish();
            self.send_state();
            (self.emit)(Event::Ended);
            return;
        }
        if !self.playing {
            return;
        }
        let (ch, _) = self.position();
        if ch != self.heard_chapter {
            self.heard_chapter = ch;
            self.send_state();
            self.save(false);
        }
        if self.last_state.elapsed() >= STATE_EVERY {
            self.send_state();
        }
        if self.last_save.elapsed() >= SAVE_EVERY {
            self.save(false);
        }
    }

    fn send_state(&mut self) {
        self.last_state = Instant::now();
        let (chapter, position) = self.position();
        let status = Status {
            book_id: self.book_id.clone(),
            chapter,
            playing: self.playing,
            position,
            duration: self.durations.get(chapter).copied().unwrap_or(0.0),
        };
        (self.emit)(Event::State(status));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::wav_tone;
    use std::sync::Mutex;

    struct StopOnDrop(Arc<AtomicBool>);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    impl Output {
        /// Stands in for the device: plays as fast as it can and keeps what it played.
        fn fake(rate: u32, channels: usize, heard: Arc<Mutex<Vec<f32>>>) -> Output {
            let (producer, mut consumer) = rtrb::RingBuffer::new((rate as f64 * BUFFER_SECS) as usize * channels);
            let (settings, _) = rtrb::RingBuffer::new(8);
            let played = Arc::new(AtomicU64::new(0));
            let flush = Arc::new(AtomicBool::new(false));
            let paused = Arc::new(AtomicBool::new(true));
            let stop = Arc::new(AtomicBool::new(false));
            let (p, f, z, s) = (played.clone(), flush.clone(), paused.clone(), stop.clone());
            std::thread::spawn(move || {
                while !s.load(Ordering::Relaxed) {
                    if f.load(Ordering::Acquire) {
                        let mut n = 0;
                        while consumer.pop().is_ok() {
                            n += 1;
                        }
                        p.fetch_add(n / channels as u64, Ordering::Relaxed);
                        f.store(false, Ordering::Release);
                    }
                    let frames = consumer.slots() / channels;
                    if z.load(Ordering::Relaxed) || frames == 0 {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    let mut h = heard.lock().unwrap();
                    for _ in 0..frames * channels {
                        h.push(consumer.pop().unwrap());
                    }
                    drop(h);
                    p.fetch_add(frames as u64, Ordering::Relaxed);
                }
            });
            Output { _keep: Box::new(StopOnDrop(stop)), producer, played, flush, paused, settings, rate, channels }
        }
    }

    struct Rig {
        player: Player,
        events: Arc<Mutex<Vec<Event>>>,
        heard: Arc<Mutex<Vec<f32>>>,
    }

    impl Rig {
        fn new(rate: u32, channels: usize) -> Rig {
            let events = Arc::new(Mutex::new(Vec::new()));
            let heard = Arc::new(Mutex::new(Vec::new()));
            let (e, h) = (events.clone(), heard.clone());
            let player = Player::spawn_with(
                Box::new(move |_, _| Ok(Output::fake(rate, channels, h.clone()))),
                move |ev| e.lock().unwrap().push(ev),
            );
            Rig { player, events, heard }
        }

        fn wait_for(&self, what: impl Fn(&Event) -> bool) {
            self.wait_after(0, what);
        }

        /// Waits for an event, looking only past the first `skip`.
        fn wait_after(&self, skip: usize, what: impl Fn(&Event) -> bool) {
            let until = Instant::now() + Duration::from_secs(5);
            while !self.events.lock().unwrap().iter().skip(skip).any(&what) {
                assert!(Instant::now() < until, "timed out; events: {:?}", self.events.lock().unwrap());
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn saves(&self) -> Vec<Event> {
            self.events.lock().unwrap().iter().filter(|e| matches!(e, Event::Save { .. })).cloned().collect()
        }

        fn errors(&self) -> Vec<String> {
            let ev = self.events.lock().unwrap();
            ev.iter().filter_map(|e| if let Event::Error(m) = e { Some(m.clone()) } else { None }).collect()
        }

        fn chapters_heard(&self) -> Vec<usize> {
            let mut out: Vec<usize> = Vec::new();
            for e in self.events.lock().unwrap().iter() {
                if let Event::State(s) = e
                    && out.last() != Some(&s.chapter)
                {
                    out.push(s.chapter);
                }
            }
            out
        }
    }

    fn read_wav(path: &std::path::Path) -> Vec<f32> {
        let bytes = std::fs::read(path).unwrap();
        bytes[44..].as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b) as f32 / 32768.0).collect()
    }

    fn book(chapters: &[(PathBuf, f64)], chapter: usize, position: f64) -> Book {
        Book { id: "b1".into(), chapters: chapters.to_vec(), chapter, position }
    }

    #[test]
    fn chapters_join_with_no_gap_and_the_book_ends() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("1.wav"), d.path().join("2.wav"));
        // 1 kHz for 0.5 s is whole cycles, so the joined tone is continuous.
        wav_tone(&a, 44_100, 2, 0.5, 1_000.0);
        wav_tone(&b, 44_100, 2, 0.5, 1_000.0);
        let rig = Rig::new(44_100, 2);
        rig.player.send(Cmd::Open(book(&[(a.clone(), 0.5), (b.clone(), 0.5)], 0, 0.0))).unwrap();
        rig.player.send(Cmd::Play).unwrap();
        rig.wait_for(|e| *e == Event::Ended);

        let mut want = read_wav(&a);
        want.extend(read_wav(&b));
        let heard = rig.heard.lock().unwrap().clone();
        assert_eq!(heard.len(), want.len(), "every frame, nothing extra");
        let worst = heard.iter().zip(&want).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
        assert!(worst < 1e-4, "joined audio differs by {worst}");

        assert_eq!(rig.chapters_heard(), [0, 1]);
        let last = rig.saves().pop().unwrap();
        assert!(
            matches!(last, Event::Save { chapter: 1, position, progress: 100.0, finished: true, .. } if (position - 0.5).abs() < 1e-3),
            "{last:?}"
        );
        assert!(rig.errors().is_empty(), "{:?}", rig.errors());
    }

    #[test]
    fn opens_where_it_left_off_and_moves_between_chapters() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("1.wav"), d.path().join("2.wav"));
        wav_tone(&a, 8_000, 1, 1.0, 0.0);
        wav_tone(&b, 8_000, 1, 1.0, 0.0);
        let rig = Rig::new(8_000, 1);
        rig.player.send(Cmd::Open(book(&[(a, 1.0), (b, 1.0)], 1, 0.25))).unwrap();
        rig.wait_for(|e| matches!(e, Event::State(s) if s.chapter == 1 && s.position == 0.25));
        // Opening alone isn't listening, so nothing is saved yet.
        assert!(rig.saves().is_empty());

        rig.player.send(Cmd::Chapter(0)).unwrap();
        rig.wait_for(|e| matches!(e, Event::Save { chapter: 0, position: 0.0, progress: 0.0, finished: false, .. }));
        rig.player.send(Cmd::Seek(0.5)).unwrap();
        rig.wait_for(|e| matches!(e, Event::Save { chapter: 0, position: 0.5, progress: 25.0, .. }));

        let before = rig.events.lock().unwrap().len();
        rig.player.send(Cmd::Play).unwrap();
        std::thread::sleep(Duration::from_millis(5));
        rig.player.send(Cmd::Pause).unwrap();
        rig.wait_after(before, |e| matches!(e, Event::State(s) if !s.playing));
        let Event::Save { progress, finished, .. } = rig.saves().pop().unwrap() else { unreachable!() };
        assert!(progress > 25.0 && !finished, "pause saves where it is: {progress}");
    }

    #[test]
    fn a_missing_chapter_is_skipped() {
        let d = tempfile::tempdir().unwrap();
        let (a, c) = (d.path().join("1.wav"), d.path().join("3.wav"));
        wav_tone(&a, 8_000, 1, 0.2, 0.0);
        wav_tone(&c, 8_000, 1, 0.2, 0.0);
        let rig = Rig::new(8_000, 1);
        let chapters = [(a, 0.2), (d.path().join("gone.wav"), 0.2), (c, 0.2)];
        rig.player.send(Cmd::Open(book(&chapters, 0, 0.0))).unwrap();
        rig.player.send(Cmd::Play).unwrap();
        rig.wait_for(|e| *e == Event::Ended);
        assert_eq!(rig.chapters_heard(), [0, 2]);
        assert_eq!(rig.errors().len(), 1, "{:?}", rig.errors());
        assert!(rig.errors()[0].contains("chapter 2"));
        assert_eq!(rig.heard.lock().unwrap().len(), 2 * 1_600);
    }

    #[test]
    fn finish_marks_the_book_done_and_play_starts_over() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("1.wav");
        wav_tone(&a, 8_000, 1, 1.0, 0.0);
        let rig = Rig::new(8_000, 1);
        rig.player.send(Cmd::Open(book(&[(a, 1.0)], 0, 0.6))).unwrap();
        rig.player.send(Cmd::Finish).unwrap();
        rig.wait_for(|e| matches!(e, Event::Save { finished: true, progress: 100.0, .. }));
        rig.player.send(Cmd::Play).unwrap();
        rig.wait_for(|e| matches!(e, Event::State(s) if s.playing && s.position < 0.5));
    }

    #[test]
    fn progress_comes_from_time_listened() {
        let d = [60.0, 120.0, 20.0];
        assert_eq!(book_progress(&d, 0, 0.0), 0.0);
        assert_eq!(book_progress(&d, 1, 40.0), 50.0);
        assert_eq!(book_progress(&d, 2, 20.0), 100.0);
        assert_eq!(book_progress(&d, 2, 99.0), 100.0, "past the end");
        assert_eq!(book_progress(&d, 9, 0.0), 100.0);
        assert_eq!(book_progress(&[], 0, 5.0), 0.0);
    }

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
            Event::Save { .. } => {}
        });

        player.send(Cmd::Open(book(&[(p.clone(), 2.0)], 0, 0.5))).unwrap();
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
