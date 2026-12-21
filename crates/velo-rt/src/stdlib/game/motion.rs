//! Camera and animation handles index the current session. No borrowed Velo
//! values survive the call that creates an animation clip.
use super::*;
use velo_game::motion::{Animator, Camera2D};

fn camera(g: &mut Session, id: i64) -> Result<&mut Camera2D, RtError> {
    let index = usize::try_from(id).ok().and_then(|n| n.checked_sub(1));
    index
        .and_then(|i| g.graphics.cameras.get_mut(i))
        .ok_or_else(|| invalid("unknown Camera2D handle"))
}

fn animator(g: &mut Session, id: i64) -> Result<&mut Animator, RtError> {
    let index = usize::try_from(id).ok().and_then(|n| n.checked_sub(1));
    index
        .and_then(|i| g.graphics.animations.get_mut(i))
        .ok_or_else(|| invalid("unknown Animator handle"))
}

fn scalar(word: i64) -> Result<f32, RtError> {
    let x = real(word) as f32;
    if !x.is_finite() {
        return Err(invalid("expected a finite number in f32 range"));
    }
    Ok(x)
}

fn magnification(word: i64) -> Result<f32, RtError> {
    let x = scalar(word)?;
    // The inverse matrix used for picking divides by the squared zoom.
    if x <= 0. || !(x * x).is_normal() {
        return Err(invalid("Camera2D requires a positive invertible zoom"));
    }
    Ok(x)
}

std_exports! {
    fn velo_game_camera_new(x, y, zoom, rotation) {
        session(|g| {
            let center = Vec2::new(scalar(x)?, scalar(y)?);
            let cam = Camera2D::new(center, magnification(zoom)?, scalar(rotation)?);
            g.graphics.cameras.push(cam);
            Ok(g.graphics.cameras.len() as i64)
        })
    }
    fn velo_game_camera_follow(id, x, y, smooth) {
        session(|g| {
            let dt = g.clock.dt() as f32;
            camera(g, id)?.follow(Vec2::new(scalar(x)?, scalar(y)?), scalar(smooth)?, dt);
            Ok(0)
        })
    }
    fn velo_game_camera_shake(id, intensity, duration) {
        session(|g| {
            camera(g, id)?.shake(scalar(intensity)?, scalar(duration)?);
            Ok(0)
        })
    }
    fn velo_game_camera_set_zoom(id, zoom) {
        session(|g| {
            camera(g, id)?.zoom = magnification(zoom)?;
            Ok(0)
        })
    }
    fn velo_game_camera_set_rotation(id, rotation) {
        session(|g| {
            camera(g, id)?.rotation = scalar(rotation)?;
            Ok(0)
        })
    }
    fn velo_game_camera_axis(id, x, y, inverse, axis) {
        session(|g| {
            let viewport = g.graphics.viewport();
            let view = camera(g, id)?.transform(viewport);
            let transform = if inverse != 0 { view.inverse() } else { view };
            axis_value(transform.transform_point2(Vec2::new(scalar(x)?, scalar(y)?)), axis)
        })
    }
    fn velo_game_camera_apply(id) {
        session(|g| {
            let viewport = g.graphics.viewport();
            let view = camera(g, id)?.transform(viewport);
            g.graphics.camera(view);
            Ok(0)
        })
    }
    fn velo_game_camera_reset() {
        session(|g| {
            g.graphics.reset_camera();
            Ok(0)
        })
    }
    fn velo_game_animator_new() {
        session(|g| {
            g.graphics.animations.push(Animator::default());
            Ok(g.graphics.animations.len() as i64)
        })
    }
    fn velo_game_animator_add(id, name, frames, fps, repeat) {
        session(|g| {
            animator(g, id)?.add(game_str!(name), game_items!(frames), scalar(fps)?, repeat != 0)
                .map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_animator_play(id, name, restart) {
        session(|g| {
            animator(g, id)?.play(game_str!(name), restart != 0).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_animator_advance(id, dt) {
        session(|g| {
            animator(g, id)?.advance(scalar(dt)?);
            Ok(0)
        })
    }
    fn velo_game_animator_frame(id) {
        session(|g| Ok(i64::from(animator(g, id)?.frame())))
    }
    fn velo_game_animator_finished(id) {
        session(|g| Ok(i64::from(animator(g, id)?.finished())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_handles_and_zoom_are_checked() {
        let mut g = Session::default();
        g.graphics.cameras.push(Camera2D::new(Vec2::ZERO, 1., 0.));
        g.graphics.animations.push(Animator::default());
        for id in [i64::MIN, -1, 0, 2, i64::MAX] {
            assert!(camera(&mut g, id).is_err());
            assert!(animator(&mut g, id).is_err());
        }
        for z in [-1., 0., 1e-30, 1e30, f64::NAN, f64::INFINITY] {
            assert!(magnification(bits(z)).is_err());
        }
        assert_eq!(magnification(bits(1.5)).unwrap(), 1.5);
        g.close();
        assert!(camera(&mut g, 1).is_err());
        assert!(animator(&mut g, 1).is_err());
    }
}
