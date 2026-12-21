//! VeloPlay input in virtual canvas pixels, with +x right, +y down.
//! A frame may contain a complete tap. Keep both edges until all callbacks finish.

use glam::Vec2;
use std::collections::BTreeMap;

mod codes;
use codes::*;
pub use codes::{EVENTS, KEYS, MOUSE, PAD};
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
mod events;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod tape;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct InputEvent {
    pub kind: i64,
    pub code: i64,
    pub id: i64,
    pub x: f32,
    pub y: f32,
}

#[derive(Default, Clone, Copy)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
struct ButtonState {
    down: bool,
    pressed: bool,
    released: bool,
}

impl ButtonState {
    fn set(&mut self, down: bool) -> bool {
        if self.down == down {
            return false;
        }
        self.down = down;
        self.pressed |= down;
        self.released |= !down;
        true
    }

    fn clear_edges(&mut self) {
        self.pressed = false;
        self.released = false;
    }

    fn cancel(&mut self) {
        self.set(false);
        self.pressed = false;
    }
}

const PAD_BASE: usize = 1000;
const PAD_BUTTONS: usize = PAD.len();
const BUTTONS: usize = PAD_BASE + PAD_BUTTONS;

#[derive(Default)]
struct PadState {
    connected: bool,
    buttons: [ButtonState; PAD_BUTTONS],
    sticks: [Vec2; 2],
    #[cfg(not(target_arch = "wasm32"))]
    rumble: Option<gilrs::ff::Effect>,
}

#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(Clone, serde::Serialize, serde::Deserialize)
)]
struct Action {
    indices: Vec<usize>,
    state: ButtonState,
}

/// Independent per-window state. Default is hardware-free (including in unit tests).
pub struct Input {
    focused: bool,
    locked: bool,
    has_cursor: bool,
    cursor: Vec2,
    press_at: Vec2,
    release_at: Vec2,
    primary_touch: Option<u64>,
    motion: Vec2,
    wheel: Vec2,
    buttons: [ButtonState; BUTTONS],
    actions: BTreeMap<String, Action>,
    pads: BTreeMap<i64, PadState>,
    deadzone: f32,
    #[cfg(not(target_arch = "wasm32"))]
    gilrs: Option<gilrs::Gilrs>,
    #[cfg(not(target_arch = "wasm32"))]
    initial_connections: Vec<InputEvent>,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            focused: true,
            locked: false,
            has_cursor: false,
            cursor: Vec2::ZERO,
            press_at: Vec2::ZERO,
            release_at: Vec2::ZERO,
            primary_touch: None,
            motion: Vec2::ZERO,
            wheel: Vec2::ZERO,
            buttons: [ButtonState::default(); BUTTONS],
            actions: BTreeMap::new(),
            pads: BTreeMap::new(),
            deadzone: 0.15,
            #[cfg(not(target_arch = "wasm32"))]
            gilrs: None,
            #[cfg(not(target_arch = "wasm32"))]
            initial_connections: Vec::new(),
        }
    }
}

impl Input {
    pub fn end_frame(&mut self) {
        for button in &mut self.buttons {
            button.clear_edges();
        }
        for action in self.actions.values_mut() {
            action.state.clear_edges();
        }
        self.pads.retain(|_, pad| {
            for button in &mut pad.buttons {
                button.clear_edges();
            }
            pad.connected
        });
        self.motion = Vec2::ZERO;
        self.wheel = Vec2::ZERO;
    }

    pub fn set_locked(&mut self, locked: bool) {
        if locked != self.locked {
            self.has_cursor = false;
            self.motion = Vec2::ZERO;
            self.locked = locked;
        }
    }
    pub fn is_locked(&self) -> bool {
        self.locked
    }
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    fn lose_focus(&mut self) {
        self.set_locked(false);
        self.primary_touch = None;
        self.has_cursor = false;
        self.motion = Vec2::ZERO;
        self.wheel = Vec2::ZERO;
        for button in &mut self.buttons {
            button.cancel();
        }
        for action in self.actions.values_mut() {
            action.state.cancel();
        }
        for pad in self.pads.values_mut() {
            for button in &mut pad.buttons {
                button.cancel();
            }
            pad.sticks = [Vec2::ZERO; 2];
            #[cfg(not(target_arch = "wasm32"))]
            {
                pad.rumble = None;
            }
        }
    }

    fn set_button(&mut self, index: usize, down: bool) -> bool {
        if !self.buttons[index].set(down) {
            return false;
        }
        // Logical OR across bindings: holding a second binding must not re-trigger
        // jump or release it when just one of the two binding keys goes up.
        for action in self.actions.values_mut() {
            if action.indices.contains(&index) {
                action
                    .state
                    .set(action.indices.iter().any(|&i| self.buttons[i].down));
            }
        }
        true
    }

    fn merge_pad_button(&mut self, button: usize) {
        let held = self
            .pads
            .values()
            .any(|pad| pad.connected && pad.buttons[button].down);
        self.set_button(PAD_BASE + button, held);
    }

    /// Process one physical transition. Returns the filtered callback event, or
    /// None for repeats, irrelevant motion sources and events from stale devices.
    pub fn apply(&mut self, mut event: InputEvent) -> Option<InputEvent> {
        let InputEvent {
            kind,
            code,
            id,
            x,
            y,
        } = event;
        let point = Vec2::new(x, y);
        if !point.is_finite() {
            return None;
        }
        match kind {
            FOCUSED => {
                self.focused = code != 0;
                if !self.focused {
                    self.lose_focus();
                }
            }
            RESIZED | CLOSE => {}
            PAD_CONNECTED if id >= 0 => {
                let pad = self.pads.entry(id).or_default();
                if pad.connected {
                    return None;
                }
                pad.connected = true;
            }
            PAD_DISCONNECTED => {
                let pad = self.pads.get_mut(&id)?;
                if !pad.connected {
                    return None;
                }
                pad.connected = false;
                pad.sticks = [Vec2::ZERO; 2];
                #[cfg(not(target_arch = "wasm32"))]
                {
                    pad.rumble = None;
                }
                for button in &mut pad.buttons {
                    button.set(false);
                }
                for index in 0..PAD_BUTTONS {
                    self.merge_pad_button(index);
                }
            }
            _ if !self.focused => return None,
            KEY_PRESSED | KEY_RELEASED if (0..500).contains(&code) => {
                let index = code as usize;
                if !self.set_button(index, kind == KEY_PRESSED) {
                    return None;
                }
                // Keep left/right modifiers distinct and update their shared alias.
                if (264..=271).contains(&index) {
                    let both = self.buttons[index].down || self.buttons[index ^ 1].down;
                    self.set_button(260 + (index - 264) / 2, both);
                }
            }
            MOUSE_PRESSED | MOUSE_RELEASED if (500..1000).contains(&code) => {
                if !self.set_button(code as usize, kind == MOUSE_PRESSED) {
                    return None;
                }
                if code == 500 {
                    if kind == MOUSE_PRESSED {
                        self.press_at = self.cursor
                    } else {
                        self.release_at = self.cursor
                    }
                }
                event.x = self.cursor.x;
                event.y = self.cursor.y;
            }
            MOUSE_MOVED => {
                if self.has_cursor && !self.locked {
                    self.motion += point - self.cursor;
                }
                self.cursor = point;
                self.has_cursor = true;
            }
            MOUSE_MOTION if self.locked => self.motion += point,
            MOUSE_WHEEL => self.wheel += point,
            PAD_PRESSED | PAD_RELEASED => {
                let index = pad_index(code)?;
                let pad = self.pads.get_mut(&id)?;
                if !pad.connected || !pad.buttons[index].set(kind == PAD_PRESSED) {
                    return None;
                }
                self.merge_pad_button(index);
            }
            PAD_AXIS if matches!(code, 0 | 1) => {
                let pad = self.pads.get_mut(&id)?;
                if !pad.connected {
                    return None;
                }
                let stick = &mut pad.sticks[code as usize];
                let before = radial(*stick, self.deadzone);
                *stick = point.clamp(Vec2::NEG_ONE, Vec2::ONE);
                let after = radial(*stick, self.deadzone);
                if before == after {
                    return None;
                }
                event.x = after.x;
                event.y = after.y;
            }
            _ => return None,
        }
        Some(event)
    }

    fn button(&self, code: i64) -> Option<&ButtonState> {
        self.buttons.get(usize::try_from(code).ok()?)
    }
    pub fn down(&self, code: i64) -> bool {
        self.button(code).is_some_and(|state| state.down)
    }
    pub fn pressed(&self, code: i64) -> bool {
        self.button(code).is_some_and(|state| state.pressed)
    }
    pub fn released(&self, code: i64) -> bool {
        self.button(code).is_some_and(|state| state.released)
    }

    pub fn bind(&mut self, name: &str, codes: &[i64]) {
        let mut indices: Vec<_> = codes
            .iter()
            .filter_map(|&c| usize::try_from(c).ok())
            .filter(|&i| i < BUTTONS)
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            self.actions.remove(name);
            return;
        }
        let state = ButtonState {
            down: indices.iter().any(|&i| self.buttons[i].down),
            ..ButtonState::default()
        };
        self.actions
            .insert(name.to_owned(), Action { indices, state });
    }

    pub fn action_down(&self, name: &str) -> bool {
        self.actions.get(name).is_some_and(|a| a.state.down)
    }
    pub fn action_pressed(&self, name: &str) -> bool {
        self.actions.get(name).is_some_and(|a| a.state.pressed)
    }
    pub fn action_released(&self, name: &str) -> bool {
        self.actions.get(name).is_some_and(|a| a.state.released)
    }

    fn direction(&self, left: i64, right: i64, up: i64, down: i64) -> Vec2 {
        let axis = |a, b| f32::from(self.down(b) as i8 - self.down(a) as i8);
        Vec2::new(axis(left, right), axis(up, down)).normalize_or_zero()
    }
    pub fn wasd(&self) -> Vec2 {
        self.direction(65, 68, 87, 83)
    }
    pub fn arrows(&self) -> Vec2 {
        self.direction(256, 257, 258, 259)
    }
    pub fn mouse_pos(&self) -> Vec2 {
        self.cursor
    }
    pub(crate) fn pointer(&self) -> Option<Vec2> {
        (self.has_cursor && self.focused && !self.locked).then_some(self.cursor)
    }
    pub(crate) fn pointer_edges(&self) -> (Option<Vec2>, Option<Vec2>) {
        (
            self.pressed(500).then_some(self.press_at),
            self.released(500).then_some(self.release_at),
        )
    }
    pub fn mouse_delta(&self) -> Vec2 {
        self.motion
    }
    pub fn mouse_wheel(&self) -> f32 {
        self.wheel.y
    }
    pub fn mouse_world(&self, center: Vec2, zoom: f32, rotation: f32, viewport: Vec2) -> Vec2 {
        if !zoom.is_finite() || zoom <= 0.0 || !rotation.is_finite() {
            return center;
        }
        center + Vec2::from_angle(rotation).rotate((self.cursor - viewport * 0.5) / zoom)
    }

    pub fn pad_count(&self) -> usize {
        self.pads.values().filter(|p| p.connected).count()
    }
    pub fn pad_connected(&self, id: i64) -> bool {
        if id == -1 {
            self.pads.values().any(|p| p.connected)
        } else {
            self.pads.get(&id).is_some_and(|p| p.connected)
        }
    }
    /// Indexes the current list, returning the actual, possibly non-contiguous ID.
    pub fn pad_id(&self, index: usize) -> Option<i64> {
        self.pads
            .iter()
            .filter(|(_, p)| p.connected)
            .nth(index)
            .map(|(&id, _)| id)
    }
    fn pad_button(&self, id: i64, code: i64) -> Option<&ButtonState> {
        let index = pad_index(code)?;
        if id == -1 {
            self.buttons.get(PAD_BASE + index)
        } else {
            self.pads.get(&id)?.buttons.get(index)
        }
    }
    pub fn pad_down(&self, id: i64, code: i64) -> bool {
        self.pad_button(id, code).is_some_and(|s| s.down)
    }
    pub fn pad_pressed(&self, id: i64, code: i64) -> bool {
        self.pad_button(id, code).is_some_and(|s| s.pressed)
    }
    pub fn pad_released(&self, id: i64, code: i64) -> bool {
        self.pad_button(id, code).is_some_and(|s| s.released)
    }
    pub fn set_deadzone(&mut self, deadzone: f32) {
        if deadzone.is_finite() {
            self.deadzone = deadzone.clamp(0.0, 1.0);
        }
    }
    /// -1 selects the stick with the greatest magnitude, never sums controllers.
    pub fn pad_stick(&self, id: i64, right: bool) -> Vec2 {
        let mut strongest = Vec2::ZERO;
        for (&device, state) in &self.pads {
            if state.connected && (id == -1 || device == id) {
                let stick = radial(state.sticks[right as usize], self.deadzone);
                if stick.length_squared() > strongest.length_squared() {
                    strongest = stick;
                }
            }
        }
        strongest
    }
}

fn pad_index(code: i64) -> Option<usize> {
    let index = usize::try_from(code).ok()?.checked_sub(PAD_BASE)?;
    (index < PAD_BUTTONS).then_some(index)
}

fn radial(value: Vec2, deadzone: f32) -> Vec2 {
    let magnitude = value.length();
    if magnitude <= deadzone || deadzone >= 1.0 {
        return Vec2::ZERO;
    }
    let scaled = (magnitude.min(1.0) - deadzone) / (1.0 - deadzone);
    value * (scaled / magnitude)
}
