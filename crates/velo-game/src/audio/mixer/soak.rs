//! Synchronous callback probe, independent of the host sound card.
use super::*;
use crate::audio::synth::Recipe;
use std::time::{Duration, Instant};

pub(crate) struct AudioProbe {
    mixer: Mixer,
    last: f32,
    pub peak: f32,
    pub delta: f32,
    pub retired: usize,
    pub over_budget: usize,
}

impl AudioProbe {
    pub fn new() -> Self {
        Self {
            mixer: Mixer::new(Arc::new(Shared::default())),
            last: 0.,
            peak: 0.,
            delta: 0.,
            retired: 0,
            over_budget: 0,
        }
    }

    pub fn tick(&mut self, frame: usize) {
        const RATE: u32 = 48_000;
        if frame % 10 == 0 {
            let tone = Synth::new(
                Recipe {
                    start: 220. + (frame % 400) as f32,
                    end: 880.,
                    dur: 0.125,
                    ..Default::default()
                },
                RATE,
            )
            .unwrap();
            let voice = Playing {
                id: frame as u64 + 1,
                settings: Play::default(),
                source: Source::Tone(tone),
                gains: [0.; 2],
                level: 1.,
                remaining: 0,
                stopping: false,
                paused: false,
            };
            assert!(
                self.mixer
                    .shared
                    .commands
                    .push(Command::Start(Box::new(voice), None))
                    .is_ok()
            );
        }
        let start = Instant::now();
        self.mixer.render(800, |_, [left, right]| {
            assert!(left.is_finite() && right.is_finite());
            self.peak = self.peak.max(left.abs()).max(right.abs());
            self.delta = self.delta.max((left - self.last).abs());
            self.last = left;
        });
        self.over_budget += usize::from(start.elapsed() > Duration::from_secs_f64(1.0 / 60.));
        while self.mixer.shared.retired.pop().is_some() {
            self.retired += 1;
        }
        if frame % 10 == 9 {
            assert!(self.mixer.voices.is_empty());
            assert_eq!(self.retired, (frame + 1) / 10);
        }
    }
}
