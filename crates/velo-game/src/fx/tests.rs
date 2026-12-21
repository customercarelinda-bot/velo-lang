use super::*;
use crate::canvas::Graphics;

#[test]
fn every_public_curve_has_a_stable_code_and_exact_endpoints() {
    let module = include_str!("../../../../stdlib/game/fx.vl");
    assert_eq!(Ease::ALL.len(), 31);
    for (code, &curve) in Ease::ALL.iter().enumerate() {
        let declaration = format!("pub const {curve:?}: Int = {code}");
        assert!(
            module.lines().any(|line| line == declaration),
            "{declaration}"
        );
        assert_eq!(Ease::from_code(code as i64).unwrap(), curve);
        for t in [-1., 0., 1., 2.] {
            assert_eq!(curve.value(3., -4., t), if t <= 0. { 3. } else { -4. });
        }
        for i in 0..=100 {
            assert!(curve.sample(i as f64 / 100.).is_finite());
        }
    }
    assert!(Ease::from_code(-1).is_err());
    assert!(Ease::from_code(31).is_err());
}

#[test]
fn easing_symmetries_bounce_and_overshoot() {
    for group in Ease::ALL[1..].chunks_exact(3) {
        for t in [0.125, 0.25, 0.5, 0.75] {
            assert!((group[0].sample(t) + group[1].sample(1. - t) - 1.).abs() < 1e-12);
            assert!((group[2].sample(t) + group[2].sample(1. - t) - 1.).abs() < 1e-12);
        }
    }
    assert_eq!(Ease::EaseOutQuad.sample(0.5), 0.75);
    assert!(Ease::EaseOutBack.sample(0.7) > 1.);
    assert!(Ease::EaseInOutElastic.sample(0.4) < 0.);
    assert!((Ease::EaseOutBounce.sample(1. / 2.75) - 1.).abs() < 1e-12);
    assert_eq!(Ease::EaseOutBounce.sample(1.5 / 2.75), 0.75);
}

#[test]
fn acceleration_tint_and_size_track_lifetime() {
    let mut fx = Effects::default();
    let id = fx
        .create(ParticleEmitter {
            origin: Vec2::new(1., 2.),
            rate: 0.,
            speed: 0.,
            gravity: Vec2::new(0., 20.),
            life: 1.,
            size: 10.,
            end_size: 2.,
            curve: Ease::EaseOutQuad,
            color: 0xff0000ff,
            end_color: 0x0000ff00,
            ..Default::default()
        })
        .unwrap();
    fx.emit(id, 1).unwrap();
    fx.advance(0.5);
    let p = fx.particles[0];
    assert_eq!(p.position(), Vec2::new(1., 4.5));
    assert_eq!(p.appearance(), (4., 0x80008080));
    fx.advance(0.5);
    assert_eq!(fx.count(), 0);
}

#[test]
fn staggered_births_and_motion_are_frame_rate_independent() {
    let step = |frames: u32| {
        let mut fx = Effects::default();
        fx.create(ParticleEmitter {
            rate: 16.,
            life: 2.,
            gravity: Vec2::Y * 20.,
            ..Default::default()
        })
        .unwrap();
        for _ in 0..frames {
            fx.advance(1. / frames as f32);
        }
        fx.particles
    };
    let (long, short) = (step(1), step(32));
    assert_eq!((long.len(), short.len()), (16, 16));
    for (i, (a, b)) in long.iter().zip(&short).enumerate() {
        assert_eq!(a.age, (15 - i) as f64 / 16.);
        assert_eq!(a.age, b.age);
        assert_eq!(a.position(), b.position());
        assert_eq!(a.appearance(), b.appearance());
    }
}

#[test]
fn frame_longer_than_life_culls_expired_births() {
    let mut fx = Effects::default();
    fx.create(ParticleEmitter {
        rate: 16.,
        life: 0.25,
        ..Default::default()
    })
    .unwrap();
    fx.advance(8.);
    assert_eq!(fx.count(), 4);
    assert_eq!(fx.particles[0].age, 3. / 16.);
    fx.advance(0.);
    assert_eq!(fx.particles[0].age, 3. / 16.);
}

#[test]
fn pause_restart_and_retire_preserve_live_particles() {
    let mut fx = Effects::default();
    let id = fx
        .create(ParticleEmitter {
            rate: 2.,
            life: 1.,
            ..Default::default()
        })
        .unwrap();
    fx.advance(0.25);
    fx.enable(id, false).unwrap();
    fx.advance(1.);
    assert_eq!(fx.count(), 0);
    fx.emit(id, 1).unwrap();
    fx.position(id, Vec2::X).unwrap();
    fx.set_rate(id, 4.).unwrap();
    fx.enable(id, true).unwrap();
    fx.advance(0.125);
    assert_eq!(fx.count(), 2);
    assert_eq!(fx.particles[0].origin, Vec2::ZERO);
    assert_eq!(fx.particles[1].origin, Vec2::X);
    fx.remove(id).unwrap();
    assert!(fx.emit(id, 1).is_err());
    assert_ne!(
        fx.create(ParticleEmitter {
            rate: 0.,
            ..Default::default()
        })
        .unwrap(),
        id
    );
    fx.advance(1.);
    assert_eq!(fx.count(), 0);
}

#[test]
fn invalid_values_are_rejected_before_mutation() {
    let mut fx = Effects::default();
    let good = ParticleEmitter::default();
    for params in [
        ParticleEmitter {
            origin: Vec2::NAN,
            ..good
        },
        ParticleEmitter { rate: -1., ..good },
        ParticleEmitter { life: 0., ..good },
        ParticleEmitter {
            gravity: Vec2::INFINITY,
            ..good
        },
        ParticleEmitter {
            end_size: -1.,
            ..good
        },
        ParticleEmitter {
            spread: TAU + 1.,
            ..good
        },
        ParticleEmitter {
            speed: f32::NAN,
            ..good
        },
        ParticleEmitter { blend: 3, ..good },
    ] {
        assert!(fx.create(params).is_err());
    }
    assert!(fx.emitters.is_empty());
    assert!(fx.trail(Vec2::ZERO, 0, 1., -1., 0).is_err());
    assert!(fx.trails.is_empty());
    assert!(fx.smoke(Vec2::ZERO, 1, f32::NAN, 1., 0).is_err());
    assert!(fx.burst(Vec2::ZERO, 0, 1, -1., 1.).is_err());
    assert_eq!(fx.count(), 0);
}

#[test]
fn pool_caps_huge_bursts_and_reuses_capacity() {
    let mut fx = Effects::default();
    let id = fx.create(ParticleEmitter::default()).unwrap();
    fx.emit(id, u64::MAX).unwrap();
    fx.emit(id, 1).unwrap();
    assert_eq!(fx.count(), MAX_PARTICLES);
    let ptr = fx.particles.as_ptr();
    fx.clear();
    fx.emit(id, 2).unwrap();
    assert_eq!(fx.count(), 2);
    assert_eq!(ptr, fx.particles.as_ptr());
}

#[test]
fn trails_interpolate_per_channel_and_reset_after_gaps_and_teleports() {
    let mut fx = Effects::default();
    let point =
        |fx: &mut Effects, x, channel| fx.trail(Vec2::X * x, 0xffffffff, 10., 1., channel).unwrap();
    point(&mut fx, 0., 1);
    point(&mut fx, 0., 1);
    point(&mut fx, 10., 2);
    assert_eq!(fx.count(), 2);
    fx.advance(0.125);
    point(&mut fx, 10., 1);
    assert_eq!(fx.count(), 5);
    assert_eq!(fx.particles[4].position(), Vec2::X * 10.);
    point(&mut fx, 1000., 1);
    assert_eq!(fx.count(), 6);
    fx.advance(0.125);
    fx.advance(0.125);
    point(&mut fx, 1010., 1);
    assert_eq!(fx.count(), 7);
    fx.clear();
    assert!(fx.trails.is_empty());
}

#[test]
fn smoke_rises_grows_and_fades_while_sparks_fall() {
    let mut fx = Effects::default();
    fx.smoke(Vec2::ZERO, 4, 12., 1., 0xffffffff).unwrap();
    fx.burst(Vec2::ZERO, 0xffffffff, 1, 0., 1.).unwrap();
    let start = fx.particles[0].appearance();
    fx.advance(0.5);
    for p in &fx.particles[..4] {
        let (size, color) = p.appearance();
        assert!(p.position().y < 0.);
        assert!(size > start.0 && (color & 255) < (start.1 & 255));
    }
    assert_eq!(fx.particles[4].position().y, 22.5);
}

#[test]
fn thousands_of_particles_share_one_atlas_and_preserve_blend_order() {
    let mut fx = Effects::default();
    let mut g = Graphics::default();
    g.resize(640, 480);
    fx.draw(&mut g).unwrap();
    assert!(g.images.is_empty());
    let id = fx.create(ParticleEmitter::default()).unwrap();
    fx.emit(id, 5000).unwrap();
    fx.smoke(Vec2::ZERO, 5, 12., 1., 0xffffffff).unwrap();
    fx.draw(&mut g).unwrap();
    assert_eq!((g.instances(), g.draw_calls()), (5005, 1));
    assert_eq!((g.images.len(), g.updates.len()), (1, 1));
    g.finish();
    g.updates.clear();
    fx.burst(Vec2::ZERO, 0xffffffff, 10, 30., 1.).unwrap();
    fx.emit(id, 1).unwrap();
    fx.draw(&mut g).unwrap();
    assert_eq!((g.instances(), g.draw_calls()), (5016, 3));
    assert_eq!(g.batches[1].material.blend, 1);
    assert_eq!(g.batches[2].material.blend, 0);
    assert_eq!((g.images.len(), g.updates.len()), (1, 0));
}
