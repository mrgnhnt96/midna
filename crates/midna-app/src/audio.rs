//! Audio for the attach sheet (`annotate/clip.rs`): reading a file's waveform, playing it,
//! recording the microphone, and writing a transcript. All of it happens on this Mac.
//!
//! Playing and recording use AVFAudio; whatever macOS can read works (m4a, mp3, wav, aiff,
//! caf, flac, …). The transcript comes from Apple's `SpeechTranscriber`, which only Swift can
//! call, so a small program beside the app does it (`packaging/transcribe/Transcribe.swift`,
//! built by `packaging/build-app.sh`). It needs macOS 26 and no permission.
//!
//! A `cargo run` build has no such program beside it and must never ask for the microphone, so
//! `MIDNA_TRANSCRIBE=<path>` names the program, and `MIDNA_FAKE_TRANSCRIPT` (a file of its
//! output, or `writing`, `none`, `failed`) and `MIDNA_FAKE_MIC` (`on`, `off`) stand in for both
//! in tests and screenshots.
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{AnyThread, class, msg_send};
use objc2_avf_audio::{AVAudioFile, AVAudioPCMBuffer, AVAudioPlayer, AVAudioRecorder, AVFormatIDKey, AVNumberOfChannelsKey, AVSampleRateKey};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// AVCaptureDevice (the microphone's permission and name) lives here; AVFAudio has the rest.
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

fn url(p: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))
}

// ------------------------------------------------------------------ the waveform

/// Whether the attach sheet takes audio (off macOS it doesn't: `nonmac/audio.rs`).
pub const AVAILABLE: bool = true;

/// Peaks kept for each second of a clip: enough for every bar at the closest zoom.
pub const PEAKS_PER_SEC: f64 = 100.;

/// How loud a clip is over time, 0..1 of its loudest moment.
#[derive(Debug, Default, PartialEq)]
pub struct Peaks {
    each: Vec<f32>,
    /// The loudest of every `BLOCK` peaks. An hour is 360,000 peaks, and drawing all of it reads
    /// them on every frame.
    blocks: Vec<f32>,
}

const BLOCK: usize = 64;

fn loudest(p: &[f32]) -> f32 {
    p.iter().copied().fold(0., f32::max)
}

impl Peaks {
    /// Scaled so the loudest moment is 1. Near-silence stays near-silence.
    fn new(mut each: Vec<f32>) -> Peaks {
        let top = loudest(&each).max(0.02);
        each.iter_mut().for_each(|p| *p /= top);
        let blocks = each.chunks(BLOCK).map(loudest).collect();
        Peaks { each, blocks }
    }

    /// The loudest moment from `t0` to `t1` seconds.
    pub fn over(&self, t0: f64, t1: f64) -> f32 {
        let n = self.each.len();
        let a = ((t0 * PEAKS_PER_SEC).floor().max(0.) as usize).min(n);
        let b = ((t1 * PEAKS_PER_SEC).ceil().max(0.) as usize).clamp(a, n);
        // Whole blocks, and the peaks on either side of them.
        let (from, to) = (a.div_ceil(BLOCK), b / BLOCK);
        if from >= to {
            return loudest(&self.each[a..b]);
        }
        loudest(&self.each[a..from * BLOCK]).max(loudest(&self.blocks[from..to])).max(loudest(&self.each[to * BLOCK..b]))
    }
}

/// Whether macOS can read `p` as audio.
pub fn is_audio_file(p: &Path) -> bool {
    open_file(p).is_some()
}

fn open_file(p: &Path) -> Option<Retained<AVAudioFile>> {
    let f = unsafe { AVAudioFile::initForReading_error(AVAudioFile::alloc(), &url(p)) }.ok()?;
    (unsafe { f.length() } > 0).then_some(f)
}

/// How long `p` is, in seconds, without reading it all.
pub fn length(p: &Path) -> Option<f64> {
    let f = open_file(p)?;
    Some(unsafe { f.length() as f64 / f.processingFormat().sampleRate() })
}

/// Read all of `p`: its length in seconds and its waveform. Slow for a long clip, so run it off
/// the UI thread.
pub fn read(p: &Path) -> Option<(f64, Peaks)> {
    let f = open_file(p)?;
    let format = unsafe { f.processingFormat() };
    let rate = unsafe { format.sampleRate() };
    let channels = unsafe { format.channelCount() } as usize;
    const FRAMES: u32 = 1 << 16;
    let buf = unsafe { AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), &format, FRAMES) }?;
    let mut peaks: Vec<f32> = Vec::with_capacity((unsafe { f.length() } as f64 / rate * PEAKS_PER_SEC) as usize + 1);
    let mut at = 0u64;
    while unsafe { f.readIntoBuffer_error(&buf) }.is_ok() {
        let n = unsafe { buf.frameLength() } as usize;
        let data = unsafe { buf.floatChannelData() };
        if n == 0 || data.is_null() {
            break;
        }
        for c in 0..channels {
            // One pointer per channel, each to `frameLength` samples (the processing format is
            // always separate float channels).
            let samples = unsafe { std::slice::from_raw_parts((*data.add(c)).as_ptr(), n) };
            for (i, s) in samples.iter().enumerate() {
                let k = ((at + i as u64) as f64 / rate * PEAKS_PER_SEC) as usize;
                if k >= peaks.len() {
                    peaks.resize(k + 1, 0.);
                }
                peaks[k] = peaks[k].max(s.abs());
            }
        }
        at += n as u64;
    }
    (at > 0).then(|| (at as f64 / rate, Peaks::new(peaks)))
}

// ------------------------------------------------------------------ playing

pub struct Player(Retained<AVAudioPlayer>);

impl Player {
    pub fn open(p: &Path) -> Option<Player> {
        let player = unsafe { AVAudioPlayer::initWithContentsOfURL_error(AVAudioPlayer::alloc(), &url(p)) }.ok()?;
        unsafe {
            player.setEnableRate(true);
            player.prepareToPlay();
        }
        Some(Player(player))
    }

    pub fn at(&self) -> f64 {
        unsafe { self.0.currentTime() }
    }

    pub fn playing(&self) -> bool {
        unsafe { self.0.isPlaying() }
    }

    pub fn seek(&self, t: f64) {
        unsafe { self.0.setCurrentTime(t) }
    }

    pub fn play(&self, rate: f32) -> bool {
        unsafe {
            self.0.setRate(rate);
            self.0.play()
        }
    }

    pub fn pause(&self) {
        unsafe { self.0.pause() }
    }

    pub fn set_rate(&self, rate: f32) {
        unsafe { self.0.setRate(rate) }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe { self.0.stop() }
    }
}

/// The sound of a clip being scrubbed. Moving a player takes 12 ms or more and pausing it 40, too
/// long for every move of the pointer, so a thread with a player of its own does it. Dropping
/// this ends the sound.
pub struct Scrubber(Sender<f64>);

/// Each place sounds for at least this long, so it can be heard. Places passed meanwhile are skipped.
const SCRUB_BIT: Duration = Duration::from_millis(80);
/// The sound goes on this much longer when the pointer stops.
const SCRUB_TAIL: Duration = Duration::from_millis(60);

impl Scrubber {
    pub fn new(p: &Path) -> Scrubber {
        let (tx, rx) = channel();
        let p = p.to_path_buf();
        std::thread::spawn(move || {
            objc2::rc::autoreleasepool(|_| {
                let Some(player) = Player::open(&p) else { return };
                scrub(rx, |t| match t {
                    Some(t) => {
                        player.seek(t);
                        player.play(1.);
                    }
                    None => player.pause(),
                });
            })
        });
        Scrubber(tx)
    }

    /// Sound the clip at `t` seconds. Returns at once.
    pub fn at(&self, t: f64) {
        let _ = self.0.send(t);
    }
}

/// Give `sound` the newest place each time it's ready for one, and None when they stop coming.
fn scrub(places: Receiver<f64>, mut sound: impl FnMut(Option<f64>)) {
    let mut next = places.recv().ok();
    while let Some(t) = next {
        sound(Some(places.try_iter().last().unwrap_or(t)));
        let since = Instant::now();
        let mut newest = None;
        loop {
            let wait = if newest.is_some() { SCRUB_BIT } else { SCRUB_BIT + SCRUB_TAIL };
            match places.recv_timeout(wait.saturating_sub(since.elapsed())) {
                Ok(t) => newest = Some(t),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if since.elapsed() >= SCRUB_BIT {
                break;
            }
        }
        next = newest.or_else(|| {
            sound(None);
            places.recv().ok()
        });
    }
}

// ------------------------------------------------------------------ the microphone

fn fake_mic() -> Option<bool> {
    std::env::var("MIDNA_FAKE_MIC").ok().map(|v| v != "off")
}

/// Whether Midna may use the microphone; None when macOS hasn't asked yet.
pub fn mic_allowed() -> Option<bool> {
    if let Some(on) = fake_mic() {
        return Some(on);
    }
    let status: isize = unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: &*NSString::from_str("soun")] };
    match status {
        0 => None,
        3 => Some(true),
        _ => Some(false),
    }
}

/// Have macOS ask the human for the microphone. `done` gets their answer, on any thread.
pub fn ask_for_mic(done: impl Fn(bool) + Send + 'static) {
    // macOS ends a program that asks without a usage string, which only the packaged app has.
    let bundle = objc2_foundation::NSBundle::mainBundle();
    if bundle.objectForInfoDictionaryKey(&NSString::from_str("NSMicrophoneUsageDescription")).is_none() {
        return done(false);
    }
    let block = block2::RcBlock::new(move |ok: Bool| done(ok.as_bool()));
    unsafe { msg_send![class!(AVCaptureDevice), requestAccessForMediaType: &*NSString::from_str("soun"), completionHandler: &*block] }
}

fn mic_name() -> Option<String> {
    if fake_mic().is_some() {
        return Some("MacBook Pro Microphone".into());
    }
    let dev: Option<Retained<AnyObject>> = unsafe { msg_send![class!(AVCaptureDevice), defaultDeviceWithMediaType: &*NSString::from_str("soun")] };
    let name: Retained<NSString> = unsafe { msg_send![&*dev?, localizedName] };
    Some(name.to_string())
}

/// A recording under way, to an AAC `.m4a`.
pub struct Recorder {
    pub path: PathBuf,
    pub mic: String,
    started: Instant,
    /// How loud it has been, 0..1, [`LEVELS_PER_SEC`] a second.
    pub levels: Vec<f32>,
    /// None for the fake microphone.
    rec: Option<Retained<AVAudioRecorder>>,
}

pub const LEVELS_PER_SEC: f64 = 20.;

impl Recorder {
    pub fn start(path: PathBuf) -> Result<Recorder, String> {
        let mic = mic_name().ok_or("No microphone is connected.")?;
        let started = Instant::now();
        if fake_mic().is_some() {
            return Ok(Recorder { path, mic, started, levels: vec![], rec: None });
        }
        let (Some(format), Some(rate), Some(channels)) = (unsafe { (AVFormatIDKey, AVSampleRateKey, AVNumberOfChannelsKey) }) else {
            return Err("This Mac can't record.".into());
        };
        let aac = NSNumber::new_u32(u32::from_be_bytes(*b"aac "));
        let (hz, one) = (NSNumber::new_f64(44_100.), NSNumber::new_i32(1));
        let vals: [&AnyObject; 3] = [&aac, &hz, &one];
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(&[format, rate, channels], &vals);
        let rec = unsafe { AVAudioRecorder::initWithURL_settings_error(AVAudioRecorder::alloc(), &url(&path), &settings) }.map_err(|e| e.localizedDescription().to_string())?;
        unsafe { rec.setMeteringEnabled(true) };
        if !unsafe { rec.record() } {
            return Err("The microphone didn't start.".into());
        }
        Ok(Recorder { path, mic, started, levels: vec![], rec: Some(rec) })
    }

    pub fn secs(&self) -> f64 {
        match &self.rec {
            Some(r) => unsafe { r.currentTime() },
            None => self.started.elapsed().as_secs_f64(),
        }
    }

    /// Note how loud it is now, filling in any moments missed since the last call.
    pub fn sample(&mut self) {
        let want = (self.secs() * LEVELS_PER_SEC) as usize;
        if want <= self.levels.len() {
            return;
        }
        let level = match &self.rec {
            Some(r) => unsafe {
                r.updateMeters();
                // -50 dB and below is silence.
                (1. + r.averagePowerForChannel(0) / 50.).clamp(0., 1.)
            },
            None => (0.35 + 0.35 * (want as f32 * 0.9).sin() * (want as f32 * 0.23).cos()).abs(),
        };
        self.levels.resize(want, level);
    }

    /// The waveform so far, from the levels.
    pub fn peaks(&self) -> Peaks {
        let each = (PEAKS_PER_SEC / LEVELS_PER_SEC) as usize;
        Peaks::new(self.levels.iter().flat_map(|l| std::iter::repeat_n(*l, each)).collect())
    }

    /// Stop, and keep the file. Returns how long it is.
    pub fn stop(self) -> f64 {
        let secs = self.secs();
        match &self.rec {
            Some(r) => unsafe { r.stop() },
            None => {
                let _ = std::fs::write(&self.path, tone(secs));
            }
        }
        secs
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(r) = &self.rec {
            unsafe { r.stop() }
        }
    }
}

/// A WAV of `secs` seconds that rises and falls, for the fake microphone and tests.
pub fn tone(secs: f64) -> Vec<u8> {
    const RATE: u32 = 8000;
    let n = (secs * RATE as f64) as u32;
    let mut v = Vec::with_capacity(44 + 2 * n as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + 2 * n).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    v.extend_from_slice(&RATE.to_le_bytes());
    v.extend_from_slice(&(2 * RATE).to_le_bytes());
    v.extend_from_slice(b"\x02\0\x10\0data");
    v.extend_from_slice(&(2 * n).to_le_bytes());
    for i in 0..n {
        let t = i as f64 / RATE as f64;
        let loud = (0.5 + 0.5 * (t * 5.3).sin()) * (0.55 + 0.45 * (t * 0.9).cos());
        v.extend_from_slice(&(((t * 220. * std::f64::consts::TAU).sin() * loud * 12_000.) as i16).to_le_bytes());
    }
    v
}

// ------------------------------------------------------------------ the transcript

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub t0: f64,
    pub t1: f64,
    pub text: String,
}

/// What a clip says, a line for each thing said.
#[derive(Clone, Debug, PartialEq)]
pub enum Transcript {
    Writing,
    Lines(Arc<Vec<Vec<Word>>>),
    NoSpeech,
    Failed,
    /// This Mac's macOS is older than the one that can write it.
    TooOld,
}

/// Writes `p`'s transcript. Dropping it stops the work.
pub struct Transcriber(Arc<Mutex<Work>>);

#[derive(Default)]
struct Work {
    child: Option<std::process::Child>,
    stopped: bool,
}

impl Drop for Transcriber {
    fn drop(&mut self) {
        let mut w = self.0.lock().unwrap();
        w.stopped = true;
        if let Some(c) = &mut w.child {
            let _ = c.kill();
        }
    }
}

impl Transcriber {
    /// The work, and what does it: run that off the UI thread.
    pub fn new(p: &Path) -> (Transcriber, impl FnOnce() -> Transcript + Send + 'static) {
        let work = Arc::new(Mutex::new(Work::default()));
        let (w, p) = (work.clone(), p.to_path_buf());
        (Transcriber(work), move || transcribe(&p, &w))
    }
}

fn transcribe(p: &Path, work: &Mutex<Work>) -> Transcript {
    use std::io::Read;
    match std::env::var("MIDNA_FAKE_TRANSCRIPT").ok().as_deref() {
        Some("writing") => loop {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if work.lock().unwrap().stopped {
                return Transcript::Failed;
            }
        },
        Some("none") => return Transcript::NoSpeech,
        Some("failed") => return Transcript::Failed,
        Some(file) => return std::fs::read_to_string(file).map_or(Transcript::Failed, |s| parse(&s)),
        None => {}
    }
    let Some(program) = std::env::var_os("MIDNA_TRANSCRIBE").map(PathBuf::from).or_else(|| Some(std::env::current_exe().ok()?.with_file_name("midna-transcribe"))) else {
        return Transcript::Failed;
    };
    let mut out = {
        let mut w = work.lock().unwrap();
        if w.stopped {
            return Transcript::Failed;
        }
        let child = std::process::Command::new(program).arg(p).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn();
        let Ok(mut child) = child else { return Transcript::Failed };
        let out = child.stdout.take().expect("stdout is piped");
        w.child = Some(child);
        out
    };
    let mut text = String::new();
    let read = out.read_to_string(&mut text);
    let child = work.lock().unwrap().child.take();
    if let Some(mut c) = child {
        let _ = c.wait();
    }
    if read.is_ok() { parse(&text) } else { Transcript::Failed }
}

/// The helper's output: a line of JSON for each thing said, `[[start, end, "word"], …]`, then
/// `"done"`, or `"too old"` when macOS can't do it. Anything else is a failure.
fn parse(out: &str) -> Transcript {
    let mut lines = vec![];
    for l in out.lines().filter(|l| !l.trim().is_empty()) {
        match serde_json::from_str::<serde_json::Value>(l) {
            Ok(serde_json::Value::String(s)) if s == "done" => {
                return if lines.is_empty() { Transcript::NoSpeech } else { Transcript::Lines(Arc::new(lines)) };
            }
            Ok(serde_json::Value::String(s)) if s == "too old" => return Transcript::TooOld,
            Ok(v) => {
                let Ok(words) = serde_json::from_value::<Vec<(f64, f64, String)>>(v) else { return Transcript::Failed };
                let words: Vec<Word> = words.into_iter().map(|(t0, t1, w)| Word { t0, t1, text: w.trim().to_string() }).filter(|w| !w.text.is_empty()).collect();
                if !words.is_empty() {
                    lines.push(words);
                }
            }
            Err(_) => return Transcript::Failed,
        }
    }
    Transcript::Failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_clip() {
        let dir = std::env::temp_dir().join(format!("midna-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (clip, text) = (dir.join("a.wav"), dir.join("b.wav"));
        std::fs::write(&clip, tone(2.5)).unwrap();
        std::fs::write(&text, "not audio").unwrap();
        let (dur, peaks) = read(&clip).unwrap();
        assert!((dur - 2.5).abs() < 0.01, "{dur}");
        assert_eq!(peaks.each.len(), 250);
        assert_eq!(peaks.over(0., 2.5), 1.);
        assert!(peaks.over(0.86, 0.9) < 0.1, "the tone dips: {}", peaks.over(0.86, 0.9));
        assert!(is_audio_file(&clip) && !is_audio_file(&text) && !is_audio_file(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn long_stretches_are_as_loud_as_their_peaks() {
        let each: Vec<f32> = (0..1000).map(|i| (i * 37 % 101) as f32 / 100.).collect();
        let peaks = Peaks::new(each.clone());
        for (a, b) in [(0, 1000), (0, 64), (1, 64), (63, 129), (64, 128), (65, 127), (10, 500), (900, 1000), (960, 1000), (500, 500)] {
            assert_eq!(peaks.over(a as f64 / PEAKS_PER_SEC, b as f64 / PEAKS_PER_SEC), loudest(&each[a..b]), "{a}..{b}");
        }
    }

    #[test]
    fn scrubbing_sounds_the_newest_place() {
        let (tx, rx) = channel();
        let (heard, hears) = channel();
        let thread = std::thread::spawn(move || {
            scrub(rx, |t| {
                // As slow as a real player.
                std::thread::sleep(Duration::from_millis(12));
                heard.send(t).unwrap();
            })
        });
        for i in 0..=100 {
            tx.send(i as f64).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut first = vec![];
        while first.last() != Some(&100.) {
            first.extend(hears.recv().unwrap());
        }
        assert!(first.is_sorted() && first.len() < 50, "most places are skipped: {first:?}");
        // It stops once the pointer rests, and starts again when it moves on.
        assert_eq!(hears.recv().unwrap(), None);
        tx.send(7.).unwrap();
        assert_eq!(hears.recv().unwrap(), Some(7.));
        drop(tx);
        thread.join().unwrap();
    }

    #[test]
    fn reads_the_helpers_output() {
        let Transcript::Lines(l) = parse("[[0.0,0.2,\"The \"],[0.2,0.6,\"save\"]]\n[[2.1,2.7,\" I\"]]\n\"done\"\n") else { panic!() };
        assert_eq!(l.len(), 2);
        assert_eq!(l[0][1], Word { t0: 0.2, t1: 0.6, text: "save".into() });
        assert_eq!(parse("\"done\""), Transcript::NoSpeech);
        assert_eq!(parse("\"too old\""), Transcript::TooOld);
        // Cut short: what's there isn't the whole transcript.
        assert_eq!(parse("[[0.0,0.2,\"The\"]]\n"), Transcript::Failed);
        assert_eq!(parse(""), Transcript::Failed);
    }
}
