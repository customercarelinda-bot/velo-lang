use super::{Note, PINK, SAW, SINE, SQUARE, TRIANGLE, WHITE};
use std::f32::consts::TAU;

pub(super) struct Oscillator {
    phase: f64,
    filtered: f32,
    seed: u32,
    // Voss-McCartney pink noise. Row k updates once every 2^(k+1)
    // samples, with a full-rate white component to fill the spectral notches.
    counter: u32,
    rows: [f32; 12],
    sum: f64,
}

impl Default for Oscillator {
    fn default() -> Self {
        Self {
            phase: 0.,
            filtered: 0.,
            seed: 0x9e37_79b9,
            counter: 0,
            rows: [0.; 12],
            sum: 0.,
        }
    }
}

// A polynomial correction on the two samples straddling a discontinuity.
// This limits the harsh aliasing of high, rapidly sliding saw/square tones.
fn blep(t: f32, step: f32) -> f32 {
    if t < step {
        -(1. - t / step).powi(2)
    } else if t > 1. - step {
        (1. + (t - 1.) / step).powi(2)
    } else {
        0.
    }
}

impl Oscillator {
    pub(super) fn reset(&mut self) {
        self.phase = 0.;
        self.filtered = 0.;
    }

    fn white(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as i32) as f32 / 2147483648.
    }

    fn pink(&mut self) -> f32 {
        self.counter = self.counter.wrapping_add(1);
        let k = self.counter.trailing_zeros() as usize;
        if k < self.rows.len() {
            let r = self.white();
            self.sum += f64::from(r) - f64::from(self.rows[k]);
            self.rows[k] = r;
        }
        ((self.sum as f32 + self.white()) * 0.21).clamp(-1., 1.)
    }

    pub(super) fn sample(&mut self, note: &Note, frame: u32) -> f32 {
        let step = note.step + note.slide * frame as f32;
        let t = self.phase as f32;
        let x = match note.wave {
            SINE => (t * TAU).sin(),
            SQUARE => {
                let (raw, shifted) = if t < 0.5 {
                    (1., t + 0.5)
                } else {
                    (-1., t - 0.5)
                };
                raw + blep(t, step) - blep(shifted, step)
            }
            SAW => 2. * t - 1. - blep(t, step),
            TRIANGLE => 1. - 4. * (t - 0.5).abs(),
            WHITE => self.white(),
            PINK => self.pink(),
            _ => unreachable!("wave validated by Recipe::compile"),
        };
        self.phase += f64::from(step);
        if self.phase >= 1. {
            self.phase -= 1.;
        }
        self.filtered += note.filter * (x - self.filtered);
        self.filtered
    }
}
