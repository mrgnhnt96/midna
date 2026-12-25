//! `audio.rs` where there is no AVFAudio: the attach sheet takes images only ([`AVAILABLE`]), so
//! nothing here reads, plays or records. A dropped audio file goes into the terminal as a path.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Whether the attach sheet takes audio.
pub const AVAILABLE: bool = false;
pub const PEAKS_PER_SEC: f64 = 100.;
pub const LEVELS_PER_SEC: f64 = 20.;

#[derive(Debug, Default, PartialEq)]
pub struct Peaks;

impl Peaks {
    pub fn over(&self, _t0: f64, _t1: f64) -> f32 {
        0.
    }
}

pub fn is_audio_file(_p: &Path) -> bool {
    false
}

pub fn length(_p: &Path) -> Option<f64> {
    None
}

pub fn read(_p: &Path) -> Option<(f64, Peaks)> {
    None
}

/// Never made: no file opens.
pub enum Player {}

impl Player {
    pub fn open(_p: &Path) -> Option<Player> {
        None
    }
    pub fn at(&self) -> f64 {
        match *self {}
    }
    pub fn playing(&self) -> bool {
        match *self {}
    }
    pub fn seek(&self, _t: f64) {
        match *self {}
    }
    pub fn play(&self, _rate: f32) -> bool {
        match *self {}
    }
    pub fn pause(&self) {
        match *self {}
    }
    pub fn set_rate(&self, _rate: f32) {
        match *self {}
    }
}

pub struct Scrubber;

impl Scrubber {
    pub fn new(_p: &Path) -> Scrubber {
        Scrubber
    }
    pub fn at(&self, _t: f64) {}
}

pub fn mic_allowed() -> Option<bool> {
    Some(false)
}

pub fn ask_for_mic(done: impl Fn(bool) + Send + 'static) {
    done(false)
}

/// Never started: there's no way to record.
pub struct Recorder {
    pub path: PathBuf,
    pub mic: String,
    pub levels: Vec<f32>,
}

impl Recorder {
    pub fn start(_path: PathBuf) -> Result<Recorder, String> {
        Err("Midna can't record here.".into())
    }
    pub fn secs(&self) -> f64 {
        0.
    }
    pub fn sample(&mut self) {}
    pub fn peaks(&self) -> Peaks {
        Peaks
    }
    pub fn stop(self) -> f64 {
        0.
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub t0: f64,
    pub t1: f64,
    pub text: String,
}

/// As in `audio.rs`. Nothing writes one here.
#[derive(Clone, Debug, PartialEq)]
pub enum Transcript {
    Writing,
    Lines(Arc<Vec<Vec<Word>>>),
    NoSpeech,
    Failed,
    TooOld,
}

pub struct Transcriber;

impl Transcriber {
    pub fn new(_p: &Path) -> (Transcriber, impl FnOnce() -> Transcript + Send + 'static) {
        (Transcriber, || Transcript::Failed)
    }
}
