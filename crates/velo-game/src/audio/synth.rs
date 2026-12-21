//! Compile notes, preset layers and envelope coefficients on the game thread.
//! The mixer pulls mono samples directly from the oscillators at device rate.

mod oscillator;
mod score;
#[cfg(test)]
mod tests;

use oscillator::Oscillator;
use std::f32::consts::TAU;

const SINE: u32 = 0;
const SQUARE: u32 = 1;
const SAW: u32 = 2;
const TRIANGLE: u32 = 3;
const WHITE: u32 = 4;
const PINK: u32 = 5;

/// Frequencies and cutoff in Hz, times in seconds. Duration includes release.
/// A zero cutoff bypasses the filter. Sustain is a gain in [0, 1].
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    pub wave: u32,
    pub start: f32,
    pub end: f32,
    pub dur: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub cutoff: f32,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            wave: SINE,
            start: 440.,
            end: 440.,
            dur: 0.15,
            attack: 0.005,
            decay: 0.,
            sustain: 1.,
            release: 0.03,
            cutoff: 0.,
        }
    }
}

struct Note {
    wave: u32,
    frames: u32,
    step: f32,
    slide: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    filter: f32,
}

impl Recipe {
    fn compile(self, rate: u32, frames: u32) -> Result<Note, String> {
        validate(rate, self.wave)?;
        let hz = rate as f32;
        if !(self.dur > 0. && self.dur <= 3840.) || frames < 2 {
            return Err(
                "Synth duration must span at least two samples and at most 3840 seconds".into(),
            );
        }
        if ![self.start, self.end]
            .into_iter()
            .all(|v| v > 0. && v < hz * 0.5)
        {
            return Err(format!(
                "Synth frequencies must be positive and below {} Hz",
                hz * 0.5
            ));
        }
        let times = [self.attack, self.decay, self.release];
        if !times.into_iter().all(|t| t.is_finite() && t >= 0.)
            || !(0.0..=1.0).contains(&self.sustain)
            || !(self.cutoff.is_finite() && self.cutoff >= 0.)
        {
            return Err(
                "Synth requires finite nonnegative ADSR times and cutoff, sustain in 0..1".into(),
            );
        }
        // Fit even an overlong envelope into the requested sound. Preserve
        // proportions and land exactly on zero on the last release sample.
        let sum = times.into_iter().map(f64::from).sum::<f64>();
        let last = f64::from(frames - 1);
        let scale = last / sum.max(f64::from(self.dur));
        let [attack, decay, release] = times.map(|t| (f64::from(t) * scale) as f32);
        let filter = if self.cutoff == 0. || self.cutoff >= hz * 0.5 {
            1.
        } else {
            -(-TAU * self.cutoff / hz).exp_m1()
        };
        Ok(Note {
            wave: self.wave,
            frames,
            step: self.start / hz,
            slide: (self.end - self.start) / hz / last as f32,
            attack,
            decay,
            sustain: self.sustain,
            release,
            filter,
        })
    }
}

fn validate(rate: u32, wave: u32) -> Result<(), String> {
    if !(8000..=768000).contains(&rate) {
        return Err("Synth requires an output rate of 8000..768000 Hz".into());
    }
    if wave > PINK {
        return Err(format!("unknown Wave {wave}"));
    }
    Ok(())
}

impl Note {
    fn envelope(&self, frame: u32) -> f32 {
        let remaining = (self.frames - 1 - frame) as f32;
        let t = frame as f32;
        if remaining < self.release {
            self.sustain * (remaining / self.release)
        } else if t < self.attack {
            t / self.attack
        } else if t - self.attack < self.decay {
            1. - (1. - self.sustain) * ((t - self.attack) / self.decay)
        } else {
            self.sustain
        }
    }
}

struct Track {
    notes: Box<[Note]>,
    index: usize,
    frame: u32,
    oscillator: Oscillator,
    gain: f32,
}

impl Track {
    fn new(notes: Vec<Note>, gain: f32) -> Self {
        Self {
            notes: notes.into_boxed_slice(),
            index: 0,
            frame: 0,
            oscillator: Oscillator::default(),
            gain,
        }
    }

    fn next(&mut self, repeat: bool) -> Option<f32> {
        let note = self.notes.get(self.index)?;
        let sample =
            self.oscillator.sample(note, self.frame) * note.envelope(self.frame) * self.gain;
        self.frame += 1;
        if self.frame == note.frames {
            self.frame = 0;
            self.index += 1;
            self.oscillator.reset();
            if repeat && self.index == self.notes.len() {
                self.index = 0;
            }
        }
        Some(sample)
    }
}

/// A finite sound or a looping score. Storage is proportional to note count,
/// independent of the duration, sample rate and number of repetitions.
pub struct Synth {
    tracks: Box<[Track]>,
    repeat: bool,
}

impl Synth {
    pub fn new(recipe: Recipe, rate: u32) -> Result<Self, String> {
        let frames = (f64::from(recipe.dur) * f64::from(rate)).round() as u32;
        let note = recipe.compile(rate, frames)?;
        Ok(Self {
            tracks: Box::new([Track::new(vec![note], 1.)]),
            repeat: false,
        })
    }

    /// Names and ids follow the sfx functions in std.game.
    pub fn preset(id: u32, rate: u32) -> Result<Self, String> {
        let mut tracks = Vec::with_capacity(2);
        // wave, pitch sweep (Hz), total duration, release and low-pass (Hz).
        let mut layer = |gain, sequence: &[(u32, f32, f32, f32, f32, f32)]| -> Result<(), String> {
            let mut notes = Vec::with_capacity(sequence.len());
            for &(wave, start, end, dur, release, cutoff) in sequence {
                let recipe = Recipe {
                    wave,
                    start,
                    end,
                    dur,
                    release,
                    cutoff,
                    attack: 0.002,
                    decay: dur * 0.2,
                    sustain: 0.68,
                };
                notes.push(recipe.compile(rate, (dur * rate as f32).round() as u32)?);
            }
            tracks.push(Track::new(notes, gain));
            Ok(())
        };
        match id {
            0 => {
                // Jump
                layer(0.77, &[(TRIANGLE, 275., 825., 0.18, 0.095, 0.)])?;
                layer(0.20, &[(SINE, 550., 1650., 0.14, 0.11, 0.)])?;
            }
            1 => {
                // Coin
                layer(
                    0.69,
                    &[
                        (SINE, 1319., 1319., 0.063, 0.012, 0.),
                        (SINE, 1976., 1976., 0.29, 0.23, 0.),
                    ],
                )?;
                layer(0.23, &[(TRIANGLE, 2637., 2637., 0.15, 0.12, 0.)])?;
            }
            2 => {
                // Laser
                layer(0.67, &[(SAW, 1730., 85., 0.26, 0.17, 3900.)])?;
                layer(0.30, &[(SQUARE, 1715., 130., 0.21, 0.13, 2700.)])?;
            }
            3 => {
                // Explosion
                layer(0.6, &[(PINK, 440., 440., 0.88, 0.68, 1700.)])?;
                layer(0.4, &[(SINE, 124., 30., 0.39, 0.29, 0.)])?;
            }
            4 => {
                // Hit
                layer(0.45, &[(WHITE, 440., 440., 0.062, 0.05, 4300.)])?;
                layer(0.53, &[(TRIANGLE, 268., 53., 0.135, 0.1, 0.)])?;
            }
            5 => {
                // Power up
                layer(
                    0.82,
                    &[
                        (SQUARE, 330., 330., 0.065, 0.01, 2200.),
                        (SQUARE, 440., 440., 0.065, 0.01, 2400.),
                        (SQUARE, 660., 660., 0.065, 0.01, 2600.),
                        (SQUARE, 880., 1320., 0.31, 0.2, 3000.),
                    ],
                )?;
            }
            6 => {
                // Click
                layer(0.70, &[(SINE, 1530., 780., 0.038, 0.03, 0.)])?;
                layer(0.30, &[(WHITE, 440., 440., 0.016, 0.012, 5500.)])?;
            }
            7 => {
                // Game over
                layer(
                    0.82,
                    &[
                        (SAW, 330., 330., 0.16, 0.04, 1600.),
                        (SAW, 294., 294., 0.16, 0.04, 1500.),
                        (SAW, 262., 262., 0.16, 0.04, 1400.),
                        (SAW, 247., 247., 0.22, 0.06, 1300.),
                        (SAW, 196., 73., 0.64, 0.35, 900.),
                    ],
                )?;
            }
            _ => return Err(format!("unknown sfx preset {id}")),
        }
        Ok(Self {
            tracks: tracks.into_boxed_slice(),
            repeat: false,
        })
    }

    /// A space-separated sequence such as "C4 E4 G4 C5:2" or "1 3 5 1':2".
    pub fn melody(
        notes: &str,
        bpm: f32,
        wave: u32,
        repeat: bool,
        rate: u32,
    ) -> Result<Self, String> {
        let notes = score::compile(notes, bpm, wave, rate)?;
        Ok(Self {
            tracks: Box::new([Track::new(notes, 0.75)]),
            repeat,
        })
    }

    pub fn next_sample(&mut self) -> Option<f32> {
        self.tracks
            .iter_mut()
            .filter_map(|t| t.next(self.repeat))
            .reduce(|a, b| a + b)
    }
}
