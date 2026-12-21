//! Build the coverage masks once, then let the ordinary Canvas renderer
//! instance them. Particle positions are world coordinates like any sprite.
use super::{Effects, Kind};
use crate::{
    Vec2,
    canvas::{Graphics, Material, Upload},
};

const CELL: u32 = 32;
fn coverage(g: &mut Graphics) -> Result<u32, String> {
    if let Some(id) = g.particle_atlas {
        return Ok(id);
    }
    let size = [CELL * 3, CELL];
    let mut bytes = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    let unit = |i: u32| (i as f32 + 0.5) * 2. / CELL as f32 - 1.;
    for y in 0..size[1] {
        for x in 0..size[0] {
            let r2 = unit(x % CELL).powi(2) + unit(y).powi(2);
            let a = match x / CELL {
                0 => ((1. - r2) * 6.).clamp(0., 1.),    // solid dot
                1 => (1. - r2).max(0.).powi(2),         // diffuse smoke
                _ => ((1. - r2).max(0.) * 1.5).min(1.), // bright core
            };
            bytes.extend([255, 255, 255, (a * 255.).round() as u8]);
        }
    }
    let id = g.allocate(size, false)?;
    g.updates.push(Upload {
        id,
        xy: [0; 2],
        size,
        bytes,
    });
    g.particle_atlas = Some(id);
    Ok(id)
}
impl Effects {
    pub fn draw(&self, g: &mut Graphics) -> Result<(), String> {
        if self.particles.is_empty() {
            return Ok(());
        }
        let texture = coverage(g)?;
        for p in &self.particles {
            let (size, tint) = p.appearance();
            if size <= 0. || tint & 255 == 0 {
                continue;
            }
            let (cell, extent, rotation) = match p.kind {
                Kind::Dot => (0., Vec2::splat(size), 0.),
                Kind::Smoke => (1., Vec2::splat(size), 0.),
                Kind::Trail => (2., Vec2::splat(size), 0.),
                Kind::Spark => {
                    let v = p.velocity + p.gravity * p.age as f32;
                    (2., Vec2::new(size * 2.8, size * 0.64), v.y.atan2(v.x))
                }
            };
            let m = Material {
                texture,
                linear: true,
                blend: p.blend,
                shader: 0,
            };
            g.sprite(
                m,
                p.position(),
                extent,
                [cell / 3., 0., 1. / 3., 1.],
                tint,
                1.,
                rotation,
                Vec2::splat(0.5),
                0.,
            )?;
        }
        Ok(())
    }
}
