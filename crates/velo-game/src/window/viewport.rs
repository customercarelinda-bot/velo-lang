//! Both presentation and the inverse pointer transform use the same rounded
//! physical rectangle. Odd spare pixels go to the right or bottom bar.
use crate::input::{Input, InputEvent};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, TouchPhase, WindowEvent},
};

pub(super) struct Viewport {
    pub origin: [u32; 2],
    pub size: [u32; 2],
    logical: [u32; 2],
}

impl Viewport {
    pub fn new(surface: [u32; 2], logical: [u32; 2]) -> Self {
        let [w, h] = surface.map(|v| v.max(1));
        let logical = logical.map(|v| v.max(1));
        let scale = (w as f64 / logical[0] as f64).min(h as f64 / logical[1] as f64);
        let size = logical.map(|n| ((n as f64 * scale).round() as u32).max(1));
        Self {
            origin: [(w - size[0]) / 2, (h - size[1]) / 2],
            size,
            logical,
        }
    }

    fn unproject(&self, p: &mut PhysicalPosition<f64>) {
        p.x = (p.x - self.origin[0] as f64) * self.logical[0] as f64 / self.size[0] as f64;
        p.y = (p.y - self.origin[1] as f64) * self.logical[1] as f64 / self.size[1] as f64;
    }

    fn inside(&self, x: f64, y: f64) -> bool {
        (0.0..self.logical[0] as f64).contains(&x) && (0.0..self.logical[1] as f64).contains(&y)
    }

    pub fn translate(&self, input: &mut Input, mut event: WindowEvent) -> Option<InputEvent> {
        match &mut event {
            WindowEvent::CursorMoved { position, .. } => self.unproject(position),
            WindowEvent::Touch(touch) => {
                self.unproject(&mut touch.location);
                if touch.phase == TouchPhase::Started
                    && !self.inside(touch.location.x, touch.location.y)
                {
                    return None;
                }
            }
            // A drag that ends over a bar still has to release its button.
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } if !input.is_locked() => {
                let p = input.mouse_pos();
                if !self.inside(p.x.into(), p.y.into()) {
                    return None;
                }
            }
            WindowEvent::Resized(size) => {
                *size = PhysicalSize::new(self.logical[0], self.logical[1]);
            }
            _ => {}
        }
        input.window_event(&event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::{DeviceId, MouseButton};

    #[test]
    fn letterbox_center_and_corners_round_trip_at_fractional_dpi() {
        for (surface, origin, size) in [
            ([1920, 1080], [0, 0], [1920, 1080]),
            ([1920, 1200], [0, 60], [1920, 1080]),
            ([3440, 1440], [440, 0], [2560, 1440]),
            ([801, 601], [0, 75], [801, 451]),
            ([0, 0], [0, 0], [1, 1]),
        ] {
            let view = Viewport::new(surface, [1280, 720]);
            assert_eq!((view.origin, view.size), (origin, size));
            for t in [0., 0.5, 1.] {
                let mut p = PhysicalPosition::new(
                    origin[0] as f64 + size[0] as f64 * t,
                    origin[1] as f64 + size[1] as f64 * t,
                );
                view.unproject(&mut p);
                assert_eq!([p.x, p.y], [1280. * t, 720. * t]);
            }
        }
    }

    #[test]
    fn bars_reject_new_presses_but_allow_release_and_keep_pointer_outside() {
        let view = Viewport::new([2000, 900], [1280, 720]);
        let mut input = Input::default();
        let mouse = |state| WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            button: MouseButton::Left,
            state,
        };
        let movement = |x| WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, 450.),
        };
        view.translate(&mut input, movement(1000.));
        let click = view
            .translate(&mut input, mouse(ElementState::Pressed))
            .unwrap();
        assert_eq!((click.x, click.y), (640., 360.));
        view.translate(&mut input, movement(100.));
        assert!(input.mouse_pos().x < 0.);
        assert!(
            view.translate(&mut input, mouse(ElementState::Released))
                .is_some()
        );
        assert!(
            view.translate(&mut input, mouse(ElementState::Pressed))
                .is_none()
        );
        assert!(!input.down(500));
    }
}
