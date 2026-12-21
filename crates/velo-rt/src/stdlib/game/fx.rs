//! Scalar ABI for std.game.fx. No pointers or borrowed Velo objects are stored.
use super::*;
use velo_game::fx::{Ease, Effects, ParticleEmitter};

fn effects(f: impl FnOnce(&mut Effects) -> Result<(), String>) -> Result<i64, RtError> {
    session(|g| {
        f(&mut g.fx).map_err(invalid)?;
        Ok(0)
    })
}
fn vec2(x: i64, y: i64) -> Vec2 {
    Vec2::new(real(x) as f32, real(y) as f32)
}
fn quantity(n: i64) -> Result<u64, RtError> {
    u64::try_from(n).map_err(|_| invalid("negative particle count"))
}

std_exports! {
    fn velo_game_fx_tween(start, end, progress, curve) {
        let [a, b, t] = [start, end, progress].map(real);
        if ![a, b, t].iter().all(|x| x.is_finite()) {
            return Err(invalid("non-finite Tween input"));
        }
        let ease = Ease::from_code(curve).map_err(invalid)?;
        Ok(bits(ease.value(a, b, t)))
    }
    fn velo_game_fx_new(
        x, y, rate, gx, gy, color, end_color, size, end_size, curve, life,
        speed, direction, spread, blend
    ) {
        let p = ParticleEmitter {
            origin: vec2(x, y),
            rate: real(rate) as f32,
            gravity: vec2(gx, gy),
            color: color as u32,
            end_color: if end_color == -1 { color as u32 & !255 } else { end_color as u32 },
            size: real(size) as f32,
            end_size: real(end_size) as f32,
            curve: Ease::from_code(curve).map_err(invalid)?,
            life: real(life) as f32,
            speed: real(speed) as f32,
            direction: real(direction) as f32,
            spread: real(spread) as f32,
            blend: u32::try_from(blend).map_err(|_| invalid("invalid particle blend mode"))?,
        };
        session(|g| g.fx.create(p).map_err(invalid))
    }
    fn velo_game_fx_position(id, x, y) {
        effects(|e| e.position(id, vec2(x, y)))
    }
    fn velo_game_fx_rate(id, rate) {
        effects(|e| e.set_rate(id, real(rate) as f32))
    }
    fn velo_game_fx_enable(id, enabled) {
        effects(|e| e.enable(id, enabled != 0))
    }
    fn velo_game_fx_remove(id) {
        effects(|e| e.remove(id))
    }
    fn velo_game_fx_emit(id, count) {
        let n = quantity(count)?;
        effects(|e| e.emit(id, n))
    }
    fn velo_game_fx_burst(x, y, color, count, speed, life) {
        let n = quantity(count)?;
        effects(|e| e.burst(vec2(x, y), color as u32, n, real(speed) as f32, real(life) as f32))
    }
    fn velo_game_fx_smoke(x, y, count, size, life, color) {
        let n = quantity(count)?;
        effects(|e| e.smoke(vec2(x, y), n, real(size) as f32, real(life) as f32, color as u32))
    }
    fn velo_game_fx_trail(x, y, color, size, life, channel) {
        effects(|e| e.trail(vec2(x, y), color as u32, real(size) as f32, real(life) as f32, channel))
    }
    fn velo_game_fx_count() {
        session(|g| Ok(g.fx.count() as i64))
    }
    fn velo_game_fx_clear() {
        session(|g| {
            g.fx.clear();
            Ok(0)
        })
    }
    fn velo_game_fx_update(dt) {
        let seconds = real(dt) as f32;
        if !seconds.is_finite() || seconds < 0. {
            return Err(invalid("expected non-negative particle update time"));
        }
        session(|g| {
            g.fx.advance(seconds);
            Ok(0)
        })
    }
    fn velo_game_fx_draw() {
        session(|g| {
            g.fx.draw(&mut g.graphics).map_err(invalid)?;
            Ok(0)
        })
    }
}
