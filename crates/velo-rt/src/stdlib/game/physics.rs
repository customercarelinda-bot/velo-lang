//! All shape data is copied from borrowed Velo words. World, body and grid
//! handles are checked before dispatch, including the world of each joint end.
use super::*;
use velo_game::physics::{Form, Hit, Kind, Physics, Ray, Shape, World};

fn f(x: i64) -> f32 {
    real(x) as f32
}
fn point(x: i64, y: i64) -> Vec2 {
    Vec2::new(f(x), f(y))
}
fn shape(kind: i64, data: i64) -> Result<Shape, RtError> {
    match (kind, game_items!(data)) {
        (0, &[x, y, w, h]) => Shape::rect(point(x, y), point(w, h)),
        (1, &[x, y, r]) => Shape::circle(point(x, y), f(r)),
        (2, p) if p.len() % 2 == 0 => {
            let points = p
                .chunks_exact(2)
                .map(|v| point(v[0], v[1]))
                .collect::<Vec<_>>();
            Shape::polygon(&points)
        }
        _ => Err("invalid shape or odd number of polygon coordinates".into()),
    }
    .map_err(invalid)
}
fn physics(op: impl FnOnce(&mut Physics) -> Result<i64, String>) -> Result<i64, RtError> {
    session(|s| op(&mut s.physics).map_err(invalid))
}
fn world(id: i64, op: impl FnOnce(&mut World) -> Result<i64, String>) -> Result<i64, RtError> {
    physics(|p| op(p.world(id)?))
}
fn cast(hit: Option<Hit>) -> Result<i64, RtError> {
    physics(|p| {
        p.last_ray = hit;
        Ok(hit.is_some() as i64)
    })
}
fn check(expected: i64, a: i64, b: i64) -> Result<(), RtError> {
    if expected != a || expected != b {
        return Err(invalid("bodies belong to different worlds"));
    }
    Ok(())
}
std_exports! {
    fn velo_game_shape_hits(ak, ap, bk, bp) {
        Ok(shape(ak, ap)?.hits(&shape(bk, bp)?) as i64)
    }
    fn velo_game_shape_overlap(ak, ap, bk, bp) {
        let p = shape(ak, ap)?.overlap(&shape(bk, bp)?);
        words(vec![bits(p.x as f64), bits(p.y as f64)], false)
    }
    fn velo_game_shape_ray(kind, data, x, y, dx, dy, distance) {
        let ray = Ray::new(point(x, y), point(dx, dy), f(distance)).map_err(invalid)?;
        cast(shape(kind, data)?.raycast(ray))
    }
    fn velo_game_ray_id() {
        physics(|p| Ok(p.last_ray.map_or(0, |hit| hit.id)))
    }
    fn velo_game_ray_value(index) {
        physics(|p| {
            let Some(hit) = p.last_ray else { return Ok(0) };
            match index {
                1 => Ok(bits(hit.distance as f64)),
                2 => Ok(bits(hit.point.x as f64)),
                3 => Ok(bits(hit.point.y as f64)),
                4 => Ok(bits(hit.normal.x as f64)),
                5 => Ok(bits(hit.normal.y as f64)),
                _ => Err("invalid ray field".into()),
            }
        })
    }
    fn velo_game_grid_new(size) {
        physics(|p| p.create_grid(f(size)))
    }
    fn velo_game_grid_insert(grid, id, kind, data) {
        let s = shape(kind, data)?;
        physics(|p| {
            p.grid(grid)?.insert(id, s)?;
            Ok(0)
        })
    }
    fn velo_game_grid_remove(grid, id) {
        physics(|p| Ok(p.grid(grid)?.remove(id) as i64))
    }
    fn velo_game_grid_query(grid, kind, data) {
        let s = shape(kind, data)?;
        session(|g| words(g.physics.grid(grid).map_err(invalid)?.query(&s), false))
    }
    fn velo_game_grid_ray(grid, x, y, dx, dy, distance) {
        let ray = Ray::new(point(x, y), point(dx, dy), f(distance)).map_err(invalid)?;
        physics(|p| {
            p.last_ray = p.grid(grid)?.raycast(ray);
            Ok(p.last_ray.is_some() as i64)
        })
    }
    fn velo_game_physics_release(id) {
        physics(|p| {
            p.release(id);
            Ok(0)
        })
    }
    fn velo_game_physics_world(x, y) {
        physics(|p| p.create(point(x, y)))
    }
    fn velo_game_physics_step(id, dt) {
        world(id, |w| {
            w.step(f(dt))?;
            Ok(0)
        })
    }
    fn velo_game_physics_count(id) {
        world(id, |w| Ok(w.len() as i64))
    }
    fn velo_game_body_add(id, kind, x, y, circle, width, height, restitution, friction) {
        let kind = match kind {
            0 => Kind::Dynamic,
            1 => Kind::Static,
            2 => Kind::Kinematic,
            3 => Kind::Sensor,
            _ => return Err(invalid("unknown body kind")),
        };
        let form = if circle != 0 {
            Form::Ball(f(width))
        } else {
            Form::Box(point(width, height))
        };
        world(id, |w| {
            w.add(kind, point(x, y), form, f(restitution), f(friction))
        })
    }
    fn velo_game_body_remove(id, body) {
        physics(|p| {
            p.remove(id, body)?;
            Ok(0)
        })
    }
    fn velo_game_body_read(id, body, index) {
        world(id, |w| {
            let x = match index {
                0 => w.position(body)?.x,
                1 => w.position(body)?.y,
                2 => w.velocity(body)?.x,
                3 => w.velocity(body)?.y,
                4 => w.rotation(body)?,
                _ => return Err("invalid body field".into()),
            };
            Ok(bits(x as f64))
        })
    }
    fn velo_game_body_write(id, body, index, x, y) {
        world(id, |w| {
            match index {
                0 => w.set_position(body, point(x, y))?,
                1 => w.set_velocity(body, point(x, y))?,
                2 => w.set_rotation(body, f(x))?,
                3 => w.impulse(body, point(x, y))?,
                _ => return Err("invalid body command".into()),
            }
            Ok(0)
        })
    }
    fn velo_game_physics_hinge(id, wa, a, wb, b, x, y) {
        check(id, wa, wb)?;
        world(id, |w| w.hinge(a, b, point(x, y)))
    }
    fn velo_game_physics_spring(id, wa, a, wb, b, length, stiffness, damping) {
        check(id, wa, wb)?;
        world(id, |w| w.spring(a, b, f(length), f(stiffness), f(damping)))
    }
    fn velo_game_physics_remove_joint(id, joint) {
        world(id, |w| {
            w.remove_joint(joint)?;
            Ok(0)
        })
    }
    fn velo_game_physics_entered(id, wa, a, wb, b) {
        check(id, wa, wb)?;
        world(id, |w| Ok(w.triggers().contains(&(a, b)) as i64))
    }
    fn velo_game_physics_triggers(id) {
        session(|g| {
            let entries = g.physics.world(id).map_err(invalid)?.triggers();
            words(entries.iter().flat_map(|&(a, b)| [a, b]).collect(), false)
        })
    }
    fn velo_game_physics_debug(id) {
        session(|g| {
            g.physics
                .world(id)
                .map_err(invalid)?
                .debug_draw(&mut g.graphics)
                .map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_physics_ray(id, x, y, dx, dy, distance, sensors) {
        physics(|p| {
            p.last_ray =
                p.world(id)?
                    .raycast(point(x, y), point(dx, dy), f(distance), sensors != 0)?;
            Ok(p.last_ray.is_some() as i64)
        })
    }
}
