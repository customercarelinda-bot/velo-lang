//! Frame timing independent of the window/backend. Scale applies to simulation,
//! never to the FPS counter or the window's presentation deadline.
use std::time::Duration;

pub const FIXED_DT: f64 = 1.0 / 60.0;

#[derive(Debug)]
pub struct Clock {
    dt: f64,
    elapsed: f64,
    scale: f64,
    // Units of 1e-9 ticks. Whole nanosecond inputs at normal speed are exact.
    remainder: f64,
    pending: u32,
    sample: Duration,
    frames: u64,
    fps: f64,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            dt: 0.,
            elapsed: 0.,
            scale: 1.,
            remainder: 0.,
            pending: 0,
            sample: Duration::ZERO,
            frames: 0,
            fps: 0.,
        }
    }
}

impl Clock {
    pub fn set_scale(&mut self, scale: f64) -> Result<(), String> {
        if !(0.0..=16.0).contains(&scale) {
            return Err("time.scale must be finite and in 0..=16".into());
        }
        self.scale = scale;
        Ok(())
    }
    pub fn scale(&self) -> f64 {
        self.scale
    }
    pub fn dt(&self) -> f64 {
        self.dt
    }
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }
    pub fn fps(&self) -> f64 {
        self.fps
    }
    pub fn alpha(&self) -> f64 {
        self.remainder / 1e9
    }
    pub fn advance(&mut self, wall: Duration) {
        self.sample = self.sample.saturating_add(wall);
        self.frames += 1;
        if self.sample >= Duration::from_millis(250) {
            self.fps = self.frames as f64 / self.sample.as_secs_f64();
            self.frames = 0;
            self.sample = Duration::ZERO;
        }
        // Bound catch-up after window dragging, debugger stops and suspend.
        self.dt = wall.as_secs_f64().min(0.25) * self.scale;
        self.elapsed += self.dt;
        let ticks = self.remainder + (wall.as_nanos().min(250_000_000) * 60) as f64 * self.scale;
        self.pending = (ticks / 1e9) as u32;
        self.remainder = ticks % 1e9;
    }
    pub fn fixed_step(&mut self) -> bool {
        if self.pending == 0 {
            return false;
        }
        self.pending -= 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn steps(c: &mut Clock) -> usize {
        std::iter::from_fn(|| c.fixed_step().then_some(())).count()
    }
    #[test]
    fn variable_render_rate_preserves_sixty_ticks() {
        let mut c = Clock::default();
        let mut n = 0;
        for i in 0..120 {
            c.advance(Duration::from_nanos(if i % 3 == 0 {
                8333334
            } else {
                8333333
            }));
            n += steps(&mut c);
            assert!((0.0..1.0).contains(&c.alpha()));
        }
        assert_eq!(n, 60);
        assert!((c.fps() - 120.0).abs() < 1e-5);
        assert!((c.elapsed() - 1.0).abs() < 1e-9);
    }
    #[test]
    fn pause_and_slow_motion_keep_fraction_and_wall_fps() {
        let mut c = Clock::default();
        c.set_scale(0.5).unwrap();
        c.advance(Duration::from_millis(50));
        assert_eq!(steps(&mut c), 1);
        c.set_scale(0.).unwrap();
        for _ in 0..4 {
            c.advance(Duration::from_millis(50));
        }
        assert_eq!(steps(&mut c), 0);
        assert_eq!(c.dt(), 0.);
        assert_eq!(c.fps(), 20.);
        assert!((c.alpha() - 0.5).abs() < 1e-9);
        c.set_scale(0.5).unwrap();
        c.advance(Duration::from_millis(50));
        assert_eq!(steps(&mut c), 2);
    }
    #[test]
    fn suspend_does_not_create_unbounded_physics_work() {
        let mut c = Clock::default();
        assert!(c.set_scale(-1.).is_err());
        assert!(c.set_scale(f64::NAN).is_err());
        c.advance(Duration::from_secs(3600));
        assert_eq!(steps(&mut c), 15);
    }
}
