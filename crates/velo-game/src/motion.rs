//! Camera and sprite state independent of the renderer and its frame rate.
use glam::{Affine2, Vec2};

#[derive(Debug, Clone, Copy)]
pub struct Camera2D {
    pub center: Vec2,
    /// Physical pixels per world unit.
    pub zoom: f32,
    /// Clockwise in radians, as in Input::mouse_world.
    pub rotation: f32,
    shake_amplitude: f32,
    shake_duration: f32,
    shake_elapsed: f32,
}

impl Camera2D {
    pub fn new(center: Vec2, zoom: f32, rotation: f32) -> Self {
        Self {
            center,
            zoom,
            rotation,
            shake_amplitude: 0.,
            shake_duration: 0.,
            shake_elapsed: 0.,
        }
    }

    /// Exponential convergence in seconds. Zero smoothing snaps to the target.
    pub fn follow(&mut self, target: Vec2, smooth: f32, dt: f32) {
        if !target.is_finite() || !smooth.is_finite() || !dt.is_finite() || dt <= 0. {
            return;
        }
        self.center = if smooth <= 0. {
            target
        } else {
            self.center.lerp(target, -(-smooth * dt).exp_m1())
        };
    }

    /// Restart a shake, measured in screen pixels. Zero duration cancels it.
    pub fn shake(&mut self, intensity: f32, duration: f32) {
        self.shake_elapsed = 0.;
        self.shake_duration = if intensity.is_finite() && duration.is_finite() {
            duration.max(0.)
        } else {
            0.
        };
        self.shake_amplitude = intensity.max(0.);
    }

    pub fn advance(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0. {
            self.shake_elapsed = (self.shake_elapsed + dt).min(self.shake_duration);
        }
    }

    fn offset(&self) -> Vec2 {
        if self.shake_elapsed >= self.shake_duration {
            return Vec2::ZERO;
        }
        // Two counter-rotating waves keep the displacement bounded. Evaluating
        // by time makes repeated draws and pointer picking agree within a frame.
        let t = self.shake_elapsed * std::f32::consts::TAU;
        let decay = 1. - self.shake_elapsed / self.shake_duration;
        (Vec2::from_angle(17. * t) + Vec2::from_angle(-23. * t))
            * (0.5 * self.shake_amplitude * decay * decay)
    }

    /// World to screen, with the camera center at the viewport midpoint.
    pub fn transform(&self, viewport: Vec2) -> Affine2 {
        let zoom = if self.zoom.is_finite() && self.zoom > 0. {
            self.zoom
        } else {
            1.
        };
        let angle = if self.rotation.is_finite() {
            -self.rotation
        } else {
            0.
        };
        let mut view = Affine2::from_scale_angle_translation(
            Vec2::splat(zoom),
            angle,
            viewport * 0.5 + self.offset(),
        );
        view.translation -= view.matrix2 * self.center;
        view
    }
}

#[derive(Debug, Clone)]
struct Clip {
    name: String,
    frames: Vec<u32>,
    fps: f32,
    repeat: bool,
}

/// The first clip starts automatically. Playback indexes the active clip
/// directly, so sampling a sprite never allocates or searches by name.
#[derive(Debug, Clone, Default)]
pub struct Animator {
    clips: Vec<Clip>,
    current: usize,
    phase: f64,
}

impl Animator {
    pub fn add(
        &mut self,
        name: &str,
        frames: &[i64],
        fps: f32,
        repeat: bool,
    ) -> Result<(), String> {
        if name.is_empty() || frames.is_empty() || !fps.is_finite() || fps <= 0. {
            return Err("Animator.add requires a name, frames and a positive finite fps".into());
        }
        if self.clips.iter().any(|clip| clip.name == name) {
            return Err(format!("Animator.add: duplicate clip '{name}'"));
        }
        let frames = frames
            .iter()
            .map(|&f| u32::try_from(f).map_err(|_| format!("invalid sprite frame {f}")))
            .collect::<Result<_, _>>()?;
        self.clips.push(Clip {
            name: name.into(),
            frames,
            fps,
            repeat,
        });
        Ok(())
    }

    /// Calling play every update only changes the phase on a state transition
    /// or when restart is explicitly requested.
    pub fn play(&mut self, name: &str, restart: bool) -> Result<(), String> {
        let index = self
            .clips
            .iter()
            .position(|clip| clip.name == name)
            .ok_or_else(|| format!("Animator.play: unknown clip '{name}'"))?;
        if restart || self.current != index {
            self.current = index;
            self.phase = 0.;
        }
        Ok(())
    }

    pub fn advance(&mut self, dt: f32) {
        let Some(clip) = self.clips.get(self.current) else {
            return;
        };
        if dt.is_finite() && dt > 0. {
            let end = clip.frames.len() as f64;
            self.phase += dt as f64 * clip.fps as f64;
            if self.phase >= end {
                self.phase = if clip.repeat { self.phase % end } else { end };
            }
        }
    }

    pub fn frame(&self) -> u32 {
        self.clips.get(self.current).map_or(0, |clip| {
            clip.frames[(self.phase as usize).min(clip.frames.len() - 1)]
        })
    }

    pub fn finished(&self) -> bool {
        self.clips
            .get(self.current)
            .is_some_and(|clip| self.phase >= clip.frames.len() as f64)
    }
}

/// Return normalized (u, v, width, height) in row-major order. A flip starts
/// on the opposite edge and negates the corresponding extent.
pub fn grid(
    cols: u32,
    rows: u32,
    frame: u32,
    flip_x: bool,
    flip_y: bool,
) -> Result<[f32; 4], String> {
    if cols == 0 || rows == 0 || frame / cols >= rows {
        return Err(format!(
            "frame {frame} outside {cols} x {rows} sprite sheet"
        ));
    }
    let w = 1. / cols as f32;
    let h = 1. / rows as f32;
    Ok([
        (frame % cols + u32::from(flip_x)) as f32 * w,
        (frame / cols + u32::from(flip_y)) as f32 * h,
        if flip_x { -w } else { w },
        if flip_y { -h } else { h },
    ])
}

// When the destination is smaller than both borders together, share all
// available space in proportion to their source sizes. Never overlap corners.
fn cuts(src: f32, dst: f32, first: f32, last: f32) -> ([f32; 4], [f32; 4]) {
    let fixed = first + last;
    let positions = if fixed > 0. && (dst <= fixed || src == fixed) {
        let seam = dst * (first / fixed);
        [0., seam, seam, dst]
    } else {
        [0., first, dst - last, dst]
    };
    (positions, [0., first / src, (src - last) / src, 1.])
}

/// Local destination pixels and normalized source UVs, both in xywh order.
pub type Patch = ([f32; 4], [f32; 4]);

/// Split a sprite into patches. Borders are left, top, right, bottom.
pub fn nine_patch(source: Vec2, dest: Vec2, borders: [f32; 4]) -> Result<Vec<Patch>, String> {
    let [left, top, right, bottom] = borders;
    if !source.is_finite()
        || source.min_element() <= 0.
        || !dest.is_finite()
        || dest.min_element() < 0.
        || borders.iter().any(|x| !x.is_finite() || *x < 0.)
        || left + right > source.x
        || top + bottom > source.y
    {
        return Err(
            "NinePatch requires valid dimensions and non-overlapping source borders".into(),
        );
    }
    let (x, u) = cuts(source.x, dest.x, left, right);
    let (y, v) = cuts(source.y, dest.y, top, bottom);
    let mut patches = Vec::with_capacity(9);
    for j in 0..3 {
        for i in 0..3 {
            let w = x[i + 1] - x[i];
            let h = y[j + 1] - y[j];
            if w > 0. && h > 0. {
                patches.push((
                    [x[i], y[j], w, h],
                    [u[i], v[j], u[i + 1] - u[i], v[j + 1] - v[j]],
                ));
            }
        }
    }
    Ok(patches)
}

#[cfg(test)]
mod tests;
