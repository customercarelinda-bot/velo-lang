//! Shared native and browser input translation.
use super::{Input, InputEvent, codes::*};
use winit::{
    event::{DeviceEvent, ElementState, MouseScrollDelta, WindowEvent},
    keyboard::PhysicalKey,
};

impl Input {
    pub fn window_event(&mut self, event: &WindowEvent) -> Option<InputEvent> {
        let mut next = InputEvent {
            id: -1,
            ..Default::default()
        };
        next.kind = match event {
            // Winit may synthesize a press for a still-held key on focus
            // regain. Do not start movement again without a fresh press.
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if !event.repeat && !(*is_synthetic && event.state == ElementState::Pressed) => {
                let PhysicalKey::Code(key) = event.physical_key else {
                    return None;
                };
                next.code = keyboard(key)?;
                if event.state == ElementState::Pressed {
                    KEY_PRESSED
                } else {
                    KEY_RELEASED
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.primary_touch.is_some() {
                    return None;
                }
                next.code = mouse(*button)?;
                if *state == ElementState::Pressed {
                    MOUSE_PRESSED
                } else {
                    MOUSE_RELEASED
                }
            }
            WindowEvent::Touch(t) => {
                use winit::event::TouchPhase;
                if !self.focused || self.locked {
                    return None;
                }
                if t.phase == TouchPhase::Started && self.primary_touch.is_none() {
                    self.primary_touch = Some(t.id);
                }
                if self.primary_touch != Some(t.id) {
                    return None;
                }
                let point = glam::Vec2::new(t.location.x as f32, t.location.y as f32);
                if !point.is_finite() {
                    return None;
                }
                next.code = 500;
                match t.phase {
                    TouchPhase::Started => {
                        self.cursor = point;
                        self.has_cursor = true;
                        MOUSE_PRESSED
                    }
                    TouchPhase::Moved => {
                        next.x = point.x;
                        next.y = point.y;
                        MOUSE_MOVED
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        self.cursor = point;
                        self.primary_touch = None;
                        self.has_cursor = t.phase == TouchPhase::Ended;
                        MOUSE_RELEASED
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.primary_touch.is_some() {
                    return None;
                }
                next.x = position.x as f32;
                next.y = position.y as f32;
                MOUSE_MOVED
            }
            WindowEvent::CursorLeft { .. } => {
                self.has_cursor = false;
                return None;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                (next.x, next.y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (*x, *y),
                    // Preserve fractional touchpad motion, in nominal wheel lines.
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / 40.0, p.y as f32 / 40.0),
                };
                MOUSE_WHEEL
            }
            WindowEvent::Focused(focused) => {
                next.code = i64::from(*focused);
                FOCUSED
            }
            WindowEvent::Resized(size) => {
                next.x = size.width as f32;
                next.y = size.height as f32;
                RESIZED
            }
            WindowEvent::CloseRequested => CLOSE,
            _ => return None,
        };
        self.apply(next)
    }

    pub fn device_event(&mut self, event: &DeviceEvent) -> Option<InputEvent> {
        let DeviceEvent::MouseMotion { delta: (dx, dy) } = event else {
            return None;
        };
        self.apply(InputEvent {
            kind: MOUSE_MOTION,
            id: -1,
            x: *dx as f32,
            y: *dy as f32,
            ..Default::default()
        })
    }
}
