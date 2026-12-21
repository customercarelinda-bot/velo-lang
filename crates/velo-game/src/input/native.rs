//! Platform adapters. Keep native handles, polling and haptics out of the state machine.

use super::{Input, InputEvent, codes::*};
use gilrs::{
    Axis, EventType, GilrsBuilder,
    ev::filter::axis_dpad_to_button,
    ff::{BaseEffect, BaseEffectType, EffectBuilder, Repeat, Replay, Ticks},
};

impl Input {
    pub fn new() -> Self {
        // Apply our configurable radial deadzone exactly once. Retain gilrs'
        // platform mappings and its d-pad axis to button conversion.
        let Ok(gilrs) = GilrsBuilder::new()
            .with_default_filters(false)
            .set_update_state(false)
            .build()
        else {
            // Missing or disabled controllers must not prevent keyboard games.
            return Self::default();
        };
        let mut input = Self::default();
        for (id, _) in gilrs.gamepads() {
            let event = InputEvent {
                kind: PAD_CONNECTED,
                id: usize::from(id) as i64,
                ..Default::default()
            };
            if let Some(event) = input.apply(event) {
                input.initial_connections.push(event);
            }
        }
        input.gilrs = Some(gilrs);
        input
    }

    pub fn poll_gamepads(&mut self) -> Vec<InputEvent> {
        let mut events = std::mem::take(&mut self.initial_connections);
        while let Some(gilrs) = self.gilrs.as_mut() {
            let Some(raw) = axis_dpad_to_button(gilrs.next_event(), gilrs) else {
                break;
            };
            gilrs.update(&raw);
            let id = usize::from(raw.id) as i64;
            let mut event = InputEvent {
                id,
                ..Default::default()
            };
            event.kind = match raw.event {
                EventType::Connected => PAD_CONNECTED,
                EventType::Disconnected => PAD_DISCONNECTED,
                EventType::ButtonPressed(button, _) | EventType::ButtonReleased(button, _) => {
                    let Some(code) = gamepad(button) else {
                        continue;
                    };
                    event.code = code;
                    if matches!(raw.event, EventType::ButtonPressed(..)) {
                        PAD_PRESSED
                    } else {
                        PAD_RELEASED
                    }
                }
                EventType::AxisChanged(axis, _, _) if axis.is_stick() => {
                    let pad = gilrs.gamepad(raw.id);
                    let (x, y) = if matches!(axis, Axis::LeftStickX | Axis::LeftStickY) {
                        (Axis::LeftStickX, Axis::LeftStickY)
                    } else {
                        event.code = 1;
                        (Axis::RightStickX, Axis::RightStickY)
                    };
                    event.x = pad.value(x);
                    // gilrs uses +Y up. Velo screen coordinates use +Y down.
                    event.y = -pad.value(y);
                    PAD_AXIS
                }
                _ => continue,
            };
            events.extend(self.apply(event));
        }
        events
    }

    /// A new pulse supersedes an earlier one on the selected controller(s).
    /// Zero milliseconds stops the motors. Unsupported haptics return false.
    pub fn rumble(&mut self, id: i64, strong: f32, weak: f32, ms: u64) -> bool {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return false;
        };
        if !strong.is_finite() || !weak.is_finite() || !self.focused {
            return false;
        }
        let magnitude = |level: f32| (level.clamp(0.0, 1.0) * u16::MAX as f32).round() as u16;
        // Avoid overflowing the driver's millisecond-to-tick conversion.
        let duration = Ticks::from_ms(ms.min(u64::from(u32::MAX - 1000)) as u32);
        let pulse = |kind| BaseEffect {
            kind,
            scheduling: Replay {
                play_for: duration,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut success = false;
        for (&device, pad) in &mut self.pads {
            if !pad.connected || (id != -1 && device != id) {
                continue;
            }
            let Some((native, _)) = gilrs
                .gamepads()
                .find(|(gid, gp)| usize::from(*gid) as i64 == device && gp.is_ff_supported())
            else {
                continue;
            };
            pad.rumble = None;
            if ms == 0 || (strong <= 0.0 && weak <= 0.0) {
                success = true;
                continue;
            }
            let effect = EffectBuilder::new()
                .gamepads(&[native])
                .add_effect(pulse(BaseEffectType::Strong {
                    magnitude: magnitude(strong),
                }))
                .add_effect(pulse(BaseEffectType::Weak {
                    magnitude: magnitude(weak),
                }))
                .repeat(Repeat::For(duration))
                .finish(gilrs);
            if let Ok(effect) = effect {
                if effect.play().is_ok() {
                    // gilrs stops the effect when the last handle is dropped.
                    pad.rumble = Some(effect);
                    success = true;
                }
            }
        }
        success
    }
}
