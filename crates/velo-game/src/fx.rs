//! Ordered, bounded particle storage. The same state can run from a native
//! window clock or be stepped explicitly in a headless simulation.
mod ease;
mod render;
#[cfg(test)]
mod tests;
pub use ease::Ease;

use crate::Vec2;
use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, TAU},
};

/// Pool pressure drops new particles, never changes game time or evicts a
/// running emitter. Memory is allocated lazily and reused after expiration.
pub const MAX_PARTICLES: usize = 65_536;

#[derive(Debug, Clone, Copy)]
pub struct ParticleEmitter {
    pub origin: Vec2,
    pub rate: f32,
    pub gravity: Vec2,
    pub color: u32,
    pub end_color: u32,
    pub size: f32,
    pub end_size: f32,
    pub curve: Ease,
    pub life: f32,
    pub speed: f32,
    pub direction: f32,
    pub spread: f32,
    pub blend: u32,
}

impl Default for ParticleEmitter {
    fn default() -> Self {
        Self {
            origin: Vec2::ZERO,
            rate: 30.,
            gravity: Vec2::ZERO,
            color: 0xffffffff,
            end_color: 0xffffff00,
            size: 8.,
            end_size: 0.,
            curve: Ease::Linear,
            life: 0.8,
            speed: 90.,
            direction: -FRAC_PI_2,
            spread: TAU,
            blend: 0,
        }
    }
}

fn valid_origin(pos: Vec2) -> Result<(), String> {
    if pos.is_finite() {
        Ok(())
    } else {
        Err("particle position must be finite".into())
    }
}

fn valid_rate(rate: f32) -> Result<(), String> {
    if rate.is_finite() && rate >= 0. {
        Ok(())
    } else {
        Err("emission rate must be finite and non-negative".into())
    }
}

impl ParticleEmitter {
    fn validate(&self) -> Result<(), String> {
        valid_origin(self.origin)?;
        valid_rate(self.rate)?;
        if !self.gravity.is_finite()
            || !self.direction.is_finite()
            || !(0.0..=TAU).contains(&self.spread)
        {
            return Err("expected finite gravity and direction, spread in 0..2π radians".into());
        }
        if !self.life.is_finite()
            || self.life <= 0.
            || [self.size, self.end_size, self.speed]
                .iter()
                .any(|&s| !s.is_finite() || s < 0.)
        {
            return Err(
                "particle duration must be positive, sizes and speed non-negative and finite"
                    .into(),
            );
        }
        if self.blend > 2 {
            return Err("unknown particle blend mode".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Dot,
    Smoke,
    Spark,
    Trail,
}

#[derive(Clone, Copy)]
struct Particle {
    origin: Vec2,
    velocity: Vec2,
    gravity: Vec2,
    age: f64,
    life: f32,
    color: u32,
    end_color: u32,
    size: f32,
    end_size: f32,
    curve: Ease,
    blend: u32,
    kind: Kind,
}

impl Particle {
    fn new(params: ParticleEmitter, kind: Kind, velocity: Vec2, age: f64) -> Self {
        Self {
            origin: params.origin,
            velocity,
            gravity: params.gravity,
            age,
            life: params.life,
            color: params.color,
            end_color: params.end_color,
            size: params.size,
            end_size: params.end_size,
            curve: params.curve,
            blend: params.blend,
            kind,
        }
    }
    /// Evaluate constant acceleration analytically. No Euler drift when frame
    /// times vary, or when a frame contains multiple staggered births.
    fn position(&self) -> Vec2 {
        let t = self.age as f32;
        self.origin + (self.velocity + self.gravity * (0.5 * t)) * t
    }
    fn appearance(&self) -> (f32, u32) {
        let t = self.age / self.life as f64;
        let size = self.curve.value(self.size as f64, self.end_size as f64, t) as f32;
        let tint = crate::geometry::lerp(self.color, self.end_color, t as f32);
        (size.max(0.), tint)
    }
}

struct Emitter {
    params: ParticleEmitter,
    enabled: bool,
    fraction: f64,
    next: u64,
}

// Counter-based noise makes a skipped prefix of a burst O(1) and keeps the
// trajectories of one emitter independent of the number of other emitters.
fn noise(mut state: u64) -> f32 {
    state = state.wrapping_add(0x9e3779b97f4a7c15);
    state = (state ^ (state >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((state ^ (state >> 31)) >> 40) as f32 / 16_777_216.
}

impl Emitter {
    fn spawn(&mut self, pool: &mut Vec<Particle>, kind: Kind, n: u64, continuous: bool) {
        let p = self.params;
        let first = self.next;
        self.next = self.next.wrapping_add(n);
        let keep = n.min((MAX_PARTICLES - pool.len()) as u64);
        for i in n - keep..n {
            let age = if continuous {
                ((n - 1 - i) as f64 + self.fraction) / p.rate as f64
            } else {
                0.
            };
            if age >= p.life as f64 {
                continue;
            }
            let seed = first.wrapping_add(i).wrapping_mul(2);
            let angle = p.direction + p.spread * (noise(seed) - 0.5);
            let velocity = Vec2::from_angle(angle) * (p.speed * (0.45 + noise(seed | 1) * 0.55));
            pool.push(Particle::new(p, kind, velocity, age));
        }
    }
}

struct Trail {
    position: Vec2,
    fresh: bool,
}

#[derive(Default)]
pub struct Effects {
    emitters: BTreeMap<i64, Emitter>,
    next_id: i64,
    particles: Vec<Particle>,
    one_shot: u64,
    trails: BTreeMap<i64, Trail>,
}

impl Effects {
    pub fn create(&mut self, params: ParticleEmitter) -> Result<i64, String> {
        params.validate()?;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or("particle handle overflow")?;
        self.emitters.insert(
            self.next_id,
            Emitter {
                params,
                enabled: true,
                fraction: 0.,
                next: (self.next_id as u64).rotate_left(32),
            },
        );
        Ok(self.next_id)
    }
    fn get(&mut self, id: i64) -> Result<&mut Emitter, String> {
        self.emitters
            .get_mut(&id)
            .ok_or_else(|| "unknown ParticleEmitter".into())
    }
    pub fn position(&mut self, id: i64, origin: Vec2) -> Result<(), String> {
        valid_origin(origin)?;
        self.get(id)?.params.origin = origin;
        Ok(())
    }
    pub fn set_rate(&mut self, id: i64, rate: f32) -> Result<(), String> {
        valid_rate(rate)?;
        self.get(id)?.params.rate = rate;
        Ok(())
    }
    pub fn enable(&mut self, id: i64, enabled: bool) -> Result<(), String> {
        self.get(id)?.enabled = enabled;
        Ok(())
    }
    /// Existing particles own their simulation data and finish naturally.
    pub fn remove(&mut self, id: i64) -> Result<(), String> {
        self.emitters
            .remove(&id)
            .map(|_| ())
            .ok_or_else(|| "unknown ParticleEmitter".into())
    }
    pub fn emit(&mut self, id: i64, count: u64) -> Result<(), String> {
        let e = self
            .emitters
            .get_mut(&id)
            .ok_or("unknown ParticleEmitter")?;
        e.spawn(&mut self.particles, Kind::Dot, count, false);
        Ok(())
    }
    pub fn count(&self) -> usize {
        self.particles.len()
    }
    /// Remove live particles and trail history without invalidating emitters.
    pub fn clear(&mut self) {
        self.particles.clear();
        self.trails.clear();
        for e in self.emitters.values_mut() {
            e.fraction = 0.;
        }
    }
    pub fn advance(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        self.particles.retain_mut(|p| {
            p.age += dt as f64;
            p.age < p.life as f64
        });
        self.trails
            .retain(|_, tail| std::mem::take(&mut tail.fresh));
        for e in self.emitters.values_mut() {
            if !e.enabled || e.params.rate == 0. {
                continue;
            }
            let total = e.fraction + e.params.rate as f64 * dt as f64;
            e.fraction = total.fract();
            e.spawn(&mut self.particles, Kind::Dot, total as u64, true);
        }
    }
    fn preset(&mut self, params: ParticleEmitter, kind: Kind, n: u64) -> Result<(), String> {
        params.validate()?;
        let mut transient = Emitter {
            params,
            enabled: false,
            fraction: 0.,
            next: self.one_shot,
        };
        transient.spawn(&mut self.particles, kind, n, false);
        self.one_shot = transient.next;
        Ok(())
    }
    pub fn burst(
        &mut self,
        at: Vec2,
        color: u32,
        count: u64,
        speed: f32,
        life: f32,
    ) -> Result<(), String> {
        self.preset(
            ParticleEmitter {
                origin: at,
                gravity: Vec2::new(0., 180.),
                color,
                end_color: color & !255,
                size: 5.,
                curve: Ease::EaseInQuad,
                speed,
                life,
                blend: 1,
                ..Default::default()
            },
            Kind::Spark,
            count,
        )
    }
    pub fn smoke(
        &mut self,
        at: Vec2,
        count: u64,
        size: f32,
        life: f32,
        color: u32,
    ) -> Result<(), String> {
        self.preset(
            ParticleEmitter {
                origin: at,
                gravity: Vec2::new(0., -12.),
                color,
                end_color: color & !255,
                size: size * 0.4,
                end_size: size * 1.8,
                curve: Ease::EaseOutQuad,
                speed: 42.,
                spread: 1.35,
                life,
                ..Default::default()
            },
            Kind::Smoke,
            count,
        )
    }
    /// Call once per moving object per frame. Interpolate between adjacent
    /// frames; stale tracks and teleports start a new trail.
    pub fn trail(
        &mut self,
        at: Vec2,
        color: u32,
        size: f32,
        life: f32,
        channel: i64,
    ) -> Result<(), String> {
        let params = ParticleEmitter {
            origin: at,
            color,
            end_color: color & !255,
            size,
            speed: 0.,
            life,
            curve: Ease::EaseInQuad,
            blend: 1,
            ..Default::default()
        };
        params.validate()?;
        let prev = self.trails.insert(
            channel,
            Trail {
                position: at,
                fresh: true,
            },
        );
        let mut start = at;
        let mut steps = 1;
        if let Some(last) = prev {
            if last.fresh && last.position == at {
                return Ok(());
            }
            let gap = last.position.distance(at) / (size * 0.35).max(1.);
            if gap <= 64. {
                start = last.position;
                steps = (gap.ceil() as i32).max(1);
            }
        }
        let keep = (MAX_PARTICLES - self.particles.len()).min(steps as usize);
        for i in steps - keep as i32 + 1..=steps {
            let origin = start.lerp(at, i as f32 / steps as f32);
            self.particles.push(Particle::new(
                ParticleEmitter { origin, ..params },
                Kind::Trail,
                Vec2::ZERO,
                0.,
            ));
        }
        Ok(())
    }
}
