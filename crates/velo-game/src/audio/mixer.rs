use super::{
    decode::{Clip, Music, Stream},
    output::Output,
    synth::Synth,
};
use crossbeam_queue::ArrayQueue;
use glam::Vec3;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    task::Poll,
};

type Stereo = [f32; 2];
pub type Position = [f32; 3];
const POLYPHONY: usize = 128;
const COMMANDS: usize = 1024;
#[cfg(test)]
pub(crate) mod soak;
#[cfg(test)]
mod tests;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Master,
    Music,
    Sfx,
}

#[derive(Clone, Copy)]
pub struct Listener {
    pub position: Position,
    pub right: Position,
    pub range: f32,
}
impl Default for Listener {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            right: [1., 0., 0.],
            range: 1.,
        }
    }
}
impl Listener {
    fn pan_gain(self, point: Position) -> (f32, f32) {
        let d = Vec3::from(point) - Vec3::from(self.position);
        let distance = d.length();
        // Let near-field motion cross the center smoothly. At one reference
        // distance, the volume is halved and left/right reach full separation.
        let pan = d.dot(Vec3::from(self.right)) / distance.max(self.range);
        (pan.clamp(-1., 1.), self.range / (self.range + distance))
    }
}

#[derive(Clone, Copy)]
pub struct Play {
    pub bus: Bus,
    pub volume: f32,
    pub pan: f32,
    pub position: Option<Position>,
    pub fade: f32,
}
impl Default for Play {
    fn default() -> Self {
        Self {
            bus: Bus::Sfx,
            volume: 1.,
            pan: 0.,
            position: None,
            fade: 0.,
        }
    }
}

enum Samples {
    Clip {
        audio: Arc<Clip>,
        cursor: usize,
        repeat: bool,
    },
    Music(Stream),
}
impl Samples {
    fn poll(&mut self) -> Poll<Option<Stereo>> {
        match self {
            Self::Clip {
                audio,
                cursor,
                repeat,
            } => {
                if *cursor >= audio.frames.len() && *repeat {
                    *cursor = 0
                }
                let sample = audio.frames.get(*cursor).copied();
                *cursor += 1;
                Poll::Ready(sample)
            }
            Self::Music(s) => s.next_frame(),
        }
    }
}

struct Resampler {
    source: Samples,
    step: f64,
    unit: f64,
    phase: f64,
    a: Option<Stereo>,
    b: Option<Stereo>,
    end: bool,
}
impl Resampler {
    fn new(source: Samples, src_rate: u32, dst_rate: u32, pitch: f32) -> Self {
        // Accumulate in output-clock ticks to avoid a one-frame rounding
        // drift for e.g. exactly one second of 44.1 kHz on a 48 kHz device.
        Self {
            source,
            step: src_rate as f64 * pitch as f64,
            unit: dst_rate as f64,
            phase: 0.,
            a: None,
            b: None,
            end: false,
        }
    }
    fn next(&mut self) -> Poll<Option<Stereo>> {
        // Preserve the left sample and fractional phase across decoder stalls.
        if self.a.is_none() {
            let Poll::Ready(first) = self.source.poll() else {
                return Poll::Pending;
            };
            self.a = first;
        }
        loop {
            let Some(a) = self.a else {
                return Poll::Ready(None);
            };
            if self.b.is_none() && !self.end {
                let Poll::Ready(next) = self.source.poll() else {
                    return Poll::Pending;
                };
                self.b = next;
                self.end = self.b.is_none();
            }
            if self.phase < self.unit {
                let b = self.b.unwrap_or(a);
                let t = (self.phase / self.unit) as f32;
                self.phase += self.step;
                if t == 0. {
                    return Poll::Ready(Some(a));
                }
                return Poll::Ready(Some([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]));
            }
            self.phase -= self.unit;
            self.a = self.b.take();
        }
    }
}
enum Source {
    Pcm(Resampler),
    Tone(Synth),
}
impl Source {
    fn next(&mut self) -> Poll<Option<Stereo>> {
        match self {
            Self::Pcm(r) => r.next(),
            Self::Tone(s) => Poll::Ready(s.next_sample().map(|v| [v, v])),
        }
    }
}

struct Playing {
    id: u64,
    source: Source,
    settings: Play,
    gains: Stereo,
    level: f32,
    remaining: u64,
    stopping: bool,
    paused: bool,
}
impl Playing {
    fn spatialize(&mut self, listener: Listener) {
        let p = self.settings;
        let (pan, gain) = p.position.map_or((p.pan, 1.), |v| listener.pan_gain(v));
        let (r, l) = ((pan + 1.) * std::f32::consts::FRAC_PI_4).sin_cos();
        self.gains = [l * p.volume * gain, r * p.volume * gain];
    }
    fn stop(&mut self, frames: u64) {
        self.remaining = frames;
        self.stopping = true;
        self.paused = false;
    }
    fn mix(&mut self, sum: &mut Stereo, volume: f32) -> bool {
        if self.stopping && self.remaining == 0 {
            return false;
        }
        if self.paused {
            return true;
        }
        if self.remaining != 0 {
            let target = if self.stopping { 0. } else { 1. };
            self.level += (target - self.level) / self.remaining as f32;
            self.remaining -= 1;
        }
        match self.source.next() {
            Poll::Pending => true,
            Poll::Ready(None) => false,
            Poll::Ready(Some([l, r])) => {
                let gain = self.level * volume;
                sum[0] += l * self.gains[0] * gain;
                sum[1] += r * self.gains[1] * gain;
                true
            }
        }
    }
}
enum Command {
    Start(Box<Playing>, Option<u64>),
    Stop(u64, u64),
    Pause(u64, bool),
    Place(u64, Position),
    Listen(Listener),
    Volume(Bus, f32),
    Mute(bool),
}
pub(super) struct Shared {
    commands: ArrayQueue<Command>,
    retired: ArrayQueue<Box<Playing>>,
    pub failed: AtomicBool,
    suspended: AtomicBool,
    peak: AtomicU32,
}
impl Default for Shared {
    fn default() -> Self {
        Self {
            commands: ArrayQueue::new(COMMANDS),
            retired: ArrayQueue::new(COMMANDS + POLYPHONY),
            failed: AtomicBool::new(false),
            suspended: AtomicBool::new(false),
            peak: AtomicU32::new(0),
        }
    }
}
pub(super) struct Mixer {
    shared: Arc<Shared>,
    // Storage and voice resources are allocated and reclaimed by the control thread.
    #[allow(clippy::vec_box)]
    voices: Vec<Box<Playing>>,
    levels: [f32; 3],
    muted: bool,
    listener: Listener,
}
impl Mixer {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            voices: Vec::with_capacity(POLYPHONY),
            levels: [1.; 3],
            muted: false,
            listener: Listener::default(),
        }
    }
    fn retire(&mut self, i: usize) {
        let old = self.voices.swap_remove(i);
        // A producer reaps before each enqueue. Capacity covers every active
        // voice plus one full queue of play commands.
        let _ = self.shared.retired.push(old);
    }
    fn controls(&mut self) {
        for _ in 0..self.shared.commands.len() {
            let Some(cmd) = self.shared.commands.pop() else {
                break;
            };
            match cmd {
                Command::Start(mut v, previous) => {
                    if let Some(id) = previous {
                        if let Some(old) = self.voices.iter_mut().find(|s| s.id == id) {
                            old.stop(v.remaining)
                        }
                    }
                    if self.voices.len() == POLYPHONY {
                        let oldest = self
                            .voices
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, s)| (s.settings.bus == Bus::Music, s.id))
                            .unwrap()
                            .0;
                        self.retire(oldest);
                    }
                    v.spatialize(self.listener);
                    self.voices.push(v);
                }
                Command::Stop(id, n) => {
                    for v in &mut self.voices {
                        if v.id == id || id == 0 {
                            v.stop(n)
                        }
                    }
                }
                Command::Pause(id, p) => {
                    for v in &mut self.voices {
                        if v.id == id {
                            v.paused = p
                        }
                    }
                }
                Command::Place(id, pos) => {
                    for v in &mut self.voices {
                        if v.id == id {
                            v.settings.position = Some(pos);
                            v.spatialize(self.listener)
                        }
                    }
                }
                Command::Listen(l) => {
                    self.listener = l;
                    for v in &mut self.voices {
                        v.spatialize(l)
                    }
                }
                Command::Volume(bus, level) => self.levels[bus as usize] = level,
                Command::Mute(m) => self.muted = m,
            }
        }
    }
    pub(super) fn render(&mut self, frames: usize, mut write: impl FnMut(usize, Stereo)) {
        self.controls();
        // Keep processing control commands, but freeze both playback cursors
        // and fades. Manual pause and mute states remain independent.
        if self.shared.suspended.load(Ordering::Relaxed) {
            for i in (0..self.voices.len()).rev() {
                let v = &self.voices[i];
                if v.stopping && v.remaining == 0 {
                    self.retire(i);
                }
            }
            self.shared.peak.store(0, Ordering::Relaxed);
            for i in 0..frames {
                write(i, [0.; 2]);
            }
            return;
        }
        let mut peak = 0.0_f32;
        for frame in 0..frames {
            let mut sum = [0.; 2];
            let mut i = 0;
            while i < self.voices.len() {
                let v = &mut self.voices[i];
                if v.mix(&mut sum, self.levels[v.settings.bus as usize]) {
                    i += 1
                } else {
                    self.retire(i)
                }
            }
            for ch in &mut sum {
                *ch = if self.muted || !ch.is_finite() {
                    0.
                } else {
                    (*ch * self.levels[0]).clamp(-1., 1.)
                };
                peak = peak.max(ch.abs());
            }
            write(frame, sum);
        }
        self.shared.peak.store(peak.to_bits(), Ordering::Relaxed);
    }
}

/// Control side of one mixer. No decoder, file or device API runs in render().
pub struct Audio {
    output: Output,
    shared: Arc<Shared>,
    rate: u32,
    next: u64,
    active: HashSet<u64>,
    muted: bool,
    listener: Listener,
    levels: [f32; 3],
    error: Option<String>,
}
impl Audio {
    pub fn open() -> Self {
        let shared = Arc::new(Shared::default());
        let (output, rate) = Output::open(shared.clone());
        Self {
            shared,
            output,
            rate,
            next: 1,
            active: HashSet::new(),
            muted: false,
            listener: Listener::default(),
            levels: [1.; 3],
            error: None,
        }
    }
    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn set_focused(&self, focused: bool) {
        self.shared.suspended.store(!focused, Ordering::Relaxed);
    }
    pub fn available(&self) -> bool {
        self.output.available() && !self.shared.failed.load(Ordering::Relaxed)
    }
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.shared.peak.load(Ordering::Relaxed))
    }
    pub fn error(&mut self) -> Option<&str> {
        self.reap();
        self.error.as_deref().or_else(|| self.output.error())
    }
    pub fn reap(&mut self) {
        if self.shared.failed.swap(false, Ordering::Relaxed) {
            self.output.disconnect();
            // Discard pending starts for the disconnected device. The new
            // sink must not unexpectedly play a queued infinite stream.
            while self.shared.commands.pop().is_some() {}
            self.shared.peak.store(0, Ordering::Relaxed);
            for bus in [Bus::Master, Bus::Music, Bus::Sfx] {
                let _ = self
                    .shared
                    .commands
                    .push(Command::Volume(bus, self.levels[bus as usize]));
            }
            let _ = self.shared.commands.push(Command::Mute(self.muted));
            let _ = self.shared.commands.push(Command::Listen(self.listener));
            self.output = Output::silent(
                self.shared.clone(),
                self.rate,
                "output device disconnected".into(),
            );
            self.active.clear();
        }
        while let Some(old) = self.shared.retired.pop() {
            self.active.remove(&old.id);
            if let Source::Pcm(Resampler {
                source: Samples::Music(s),
                ..
            }) = &old.source
            {
                if let Some(e) = s.error() {
                    self.error = Some(e)
                }
            }
        }
    }
    pub fn playing(&mut self, id: u64) -> bool {
        self.reap();
        self.active.contains(&id)
    }
    fn send(&mut self, c: Command) -> Result<(), String> {
        self.reap();
        self.shared
            .commands
            .push(c)
            .map_err(|_| "audio command queue full".to_owned())
    }
    fn fade(&self, seconds: f32) -> Result<u64, String> {
        if !(0.0..=86400.).contains(&seconds) {
            return Err("fade duration must be in 0..86400 seconds".into());
        }
        Ok((seconds * self.rate as f32).round() as u64)
    }
    fn start(&mut self, source: Source, p: Play, replace: Option<u64>) -> Result<u64, String> {
        if !(0.0..=1.).contains(&p.volume)
            || !(-1.0..=1.).contains(&p.pan)
            || p.position.is_some_and(|v| !Vec3::from(v).is_finite())
        {
            return Err("invalid voice gain, pan or source position".into());
        }
        let remaining = self.fade(p.fade)?;
        let id = self.next;
        self.next += 1;
        let v = Playing {
            id,
            source,
            settings: p,
            gains: [0.; 2],
            level: if remaining == 0 { 1. } else { 0. },
            remaining,
            stopping: false,
            paused: false,
        };
        self.send(Command::Start(Box::new(v), replace))?;
        self.active.insert(id);
        Ok(id)
    }
    pub fn sound(
        &mut self,
        audio: Arc<Clip>,
        pitch: f32,
        repeat: bool,
        p: Play,
    ) -> Result<u64, String> {
        if !(0.01..=16.).contains(&pitch) || audio.frames.is_empty() || audio.rate == 0 {
            return Err("empty clip or invalid pitch (0.01..16)".into());
        }
        let rate = audio.rate;
        self.start(
            Source::Pcm(Resampler::new(
                Samples::Clip {
                    audio,
                    cursor: 0,
                    repeat,
                },
                rate,
                self.rate,
                pitch,
            )),
            p,
            None,
        )
    }
    pub fn music(
        &mut self,
        music: &Music,
        points: Option<(f64, f64)>,
        p: Play,
        replace: Option<u64>,
    ) -> Result<u64, String> {
        let stream = music.stream(points)?;
        let rate = stream.rate();
        self.start(
            Source::Pcm(Resampler::new(Samples::Music(stream), rate, self.rate, 1.)),
            Play {
                bus: Bus::Music,
                ..p
            },
            replace,
        )
    }
    pub fn synth(&mut self, synth: Synth, p: Play, replace: Option<u64>) -> Result<u64, String> {
        self.start(Source::Tone(synth), p, replace)
    }
    pub fn stop(&mut self, id: u64, fade: f32) -> Result<(), String> {
        self.send(Command::Stop(id, self.fade(fade)?))
    }
    pub fn pause(&mut self, id: u64, paused: bool) -> Result<(), String> {
        self.send(Command::Pause(id, paused))
    }
    pub fn place(&mut self, id: u64, pos: Position) -> Result<(), String> {
        if !Vec3::from(pos).is_finite() {
            return Err("invalid sound position".into());
        }
        self.send(Command::Place(id, pos))
    }
    pub fn listen(&mut self, mut l: Listener) -> Result<(), String> {
        if !Vec3::from(l.position).is_finite() || !l.range.is_finite() || l.range <= 0. {
            return Err("invalid listener position or reference distance".into());
        }
        l.right = Vec3::from(l.right)
            .try_normalize()
            .ok_or("invalid listener right vector")?
            .into();
        self.send(Command::Listen(l))?;
        self.listener = l;
        Ok(())
    }
    pub fn volume(&self, b: Bus) -> f32 {
        self.levels[b as usize]
    }
    pub fn set_volume(&mut self, b: Bus, level: f32) -> Result<(), String> {
        if !level.is_finite() {
            return Err("invalid volume".into());
        }
        let level = level.clamp(0., 1.);
        self.send(Command::Volume(b, level))?;
        self.levels[b as usize] = level;
        Ok(())
    }
    pub fn mute(&mut self, m: bool) -> Result<(), String> {
        self.send(Command::Mute(m))?;
        self.muted = m;
        Ok(())
    }
}
