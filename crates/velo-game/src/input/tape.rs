//! Native input tapes store a complete frame boundary, after OS filtering
//! and before UI or game callbacks. Replaying the filtered events through
//! apply() would apply the analog deadzone twice and lose taps and touch data.
use super::*;
use bincode::Options;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    time::Duration,
};

const MAGIC: &[u8; 8] = b"VPLAYIN\x01";
const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Pad {
    connected: bool,
    buttons: [ButtonState; PAD_BUTTONS],
    sticks: [[f32; 2]; 2],
}

#[derive(Serialize, Deserialize)]
struct Frame {
    nanos: u64,
    focused: bool,
    locked: bool,
    has_cursor: bool,
    pointer: [[f32; 2]; 5],
    touch: Option<u64>,
    buttons: Vec<(u16, ButtonState)>,
    actions: BTreeMap<String, Action>,
    pads: BTreeMap<i64, Pad>,
    deadzone: f32,
    events: VecDeque<InputEvent>,
}

impl Frame {
    fn capture(wall: Duration, i: &Input, events: &VecDeque<InputEvent>) -> Self {
        let buttons = i
            .buttons
            .iter()
            .enumerate()
            .filter(|(_, b)| b.down || b.pressed || b.released)
            .map(|(index, &b)| (index as u16, b))
            .collect();
        let pads = i
            .pads
            .iter()
            .map(|(&id, p)| {
                (
                    id,
                    Pad {
                        connected: p.connected,
                        buttons: p.buttons,
                        sticks: p.sticks.map(|v| v.to_array()),
                    },
                )
            })
            .collect();
        Self {
            nanos: wall.as_nanos().min(u64::MAX as u128) as u64,
            focused: i.focused,
            locked: i.locked,
            has_cursor: i.has_cursor,
            pointer: [i.cursor, i.press_at, i.release_at, i.motion, i.wheel].map(|v| v.to_array()),
            touch: i.primary_touch,
            buttons,
            actions: i.actions.clone(),
            pads,
            deadzone: i.deadzone,
            events: events.clone(),
        }
    }

    fn restore(self, i: &mut Input, events: &mut VecDeque<InputEvent>) -> Result<Duration, String> {
        if self.buttons.len() > BUTTONS
            || self.buttons.iter().any(|&(k, _)| k as usize >= BUTTONS)
            || self
                .actions
                .values()
                .any(|a| a.indices.iter().any(|&k| k >= BUTTONS))
            || !(0.0..=1.0).contains(&self.deadzone)
            || self.pointer.iter().flatten().any(|x| !x.is_finite())
            || self.pads.iter().any(|(&id, p)| {
                id < 0 || p.sticks.iter().flatten().any(|x| !(-1.0..=1.0).contains(x))
            })
            || self.events.iter().any(|e| {
                !e.x.is_finite()
                    || !e.y.is_finite()
                    || !EVENTS.iter().any(|&(_, kind)| kind == e.kind)
            })
        {
            return Err("invalid input state in replay frame".into());
        }
        i.buttons.fill(ButtonState::default());
        for (k, b) in self.buttons {
            i.buttons[k as usize] = b;
        }
        i.focused = self.focused;
        i.locked = self.locked;
        i.has_cursor = self.has_cursor;
        [i.cursor, i.press_at, i.release_at, i.motion, i.wheel] =
            self.pointer.map(Vec2::from_array);
        i.primary_touch = self.touch;
        i.actions = self.actions;
        i.pads = self
            .pads
            .into_iter()
            .map(|(id, p)| {
                (
                    id,
                    PadState {
                        connected: p.connected,
                        buttons: p.buttons,
                        sticks: p.sticks.map(Vec2::from_array),
                        rumble: None,
                    },
                )
            })
            .collect();
        i.deadzone = self.deadzone;
        *events = self.events;
        Ok(Duration::from_nanos(self.nanos))
    }
}

#[derive(Default)]
pub(crate) enum Tape {
    #[default]
    Off,
    Record(File),
    Replay(BufReader<File>),
}

fn codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_limit(LIMIT as u64)
        .reject_trailing_bytes()
}

impl Tape {
    pub fn open(w: u32, h: u32) -> Result<Self, String> {
        let record = std::env::var_os("VELOPLAY_RECORD");
        let replay = std::env::var_os("VELOPLAY_REPLAY");
        match (record, replay) {
            (None, None) => Ok(Self::Off),
            (Some(_), Some(_)) => Err("set only one of VELOPLAY_RECORD and VELOPLAY_REPLAY".into()),
            (Some(path), None) => Self::file(Path::new(&path), w, h, true),
            (None, Some(path)) => Self::file(Path::new(&path), w, h, false),
        }
    }

    fn file(path: &Path, w: u32, h: u32, record: bool) -> Result<Self, String> {
        let error = |e| format!("VeloPlay input {}: {e}", path.display());
        let mut header = [0u8; 16];
        header[..8].copy_from_slice(MAGIC);
        header[8..12].copy_from_slice(&w.to_le_bytes());
        header[12..].copy_from_slice(&h.to_le_bytes());
        if record {
            let mut file = File::create(path).map_err(error)?;
            file.write_all(&header).map_err(error)?;
            Ok(Self::Record(file))
        } else {
            let mut file = BufReader::new(File::open(path).map_err(error)?);
            let mut actual = [0u8; 16];
            file.read_exact(&mut actual).map_err(error)?;
            if actual != header {
                return Err(format!(
                    "expected VeloPlay input v1 at {w}x{h}: {}",
                    path.display()
                ));
            }
            Ok(Self::Replay(file))
        }
    }

    pub fn replaying(&self) -> bool {
        matches!(self, Self::Replay(_))
    }

    pub fn frame(
        &mut self,
        wall: Duration,
        input: &mut Input,
        events: &mut VecDeque<InputEvent>,
    ) -> Result<Option<Duration>, String> {
        match self {
            Self::Off => {}
            Self::Record(file) => {
                let bytes = codec()
                    .serialize(&Frame::capture(wall, input, events))
                    .map_err(|e| format!("cannot encode input frame: {e}"))?;
                // Publish each frame immediately so completed frames survive
                // even if the program exits before closing the window.
                file.write_all(&(bytes.len() as u32).to_le_bytes())
                    .and_then(|_| file.write_all(&bytes))
                    .map_err(|e| format!("cannot write input frame: {e}"))?;
            }
            Self::Replay(file) => {
                let error = |e| format!("cannot read replay frame: {e}");
                if file.fill_buf().map_err(error)?.is_empty() {
                    return Ok(None);
                }
                let mut len = [0; 4];
                file.read_exact(&mut len).map_err(error)?;
                let n = u32::from_le_bytes(len) as usize;
                if !(1..=LIMIT).contains(&n) {
                    return Err("replay frame length outside 1..=4 MiB".into());
                }
                let mut bytes = vec![0; n];
                file.read_exact(&mut bytes).map_err(error)?;
                let frame: Frame = codec()
                    .deserialize(&bytes)
                    .map_err(|e| format!("invalid replay frame: {e}"))?;
                return frame.restore(input, events).map(Some);
            }
        }
        Ok(Some(wall))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_frame_roundtrip_keeps_taps_raw_axes_actions_and_event_order() {
        let mut input = Input::default();
        input.bind("jump", &[32, 87]);
        input.set_deadzone(0.2);
        let mut events = VecDeque::new();
        for (kind, code, x, y) in [
            (KEY_PRESSED, 32, 0., 0.),
            (KEY_RELEASED, 32, 0., 0.),
            (MOUSE_MOVED, 0, 3.125, 2.75),
            (MOUSE_PRESSED, 500, 0., 0.),
            (MOUSE_MOVED, 0, 128., 90.),
            (MOUSE_WHEEL, 0, -0.5, 1.25),
            (PAD_CONNECTED, 0, 0., 0.),
            (PAD_AXIS, 0, 0.6, 0.01),
            (PAD_PRESSED, 1000, 0., 0.),
        ] {
            events.extend(input.apply(InputEvent {
                kind,
                code,
                x,
                y,
                id: 4,
            }));
        }
        let wall = Duration::from_nanos(16_666_667);
        let bytes = codec()
            .serialize(&Frame::capture(wall, &input, &events))
            .unwrap();
        let mut copy = Input::default();
        copy.apply(InputEvent {
            kind: KEY_PRESSED,
            code: 65,
            ..Default::default()
        });
        let mut replay = VecDeque::new();
        let frame: Frame = codec().deserialize(&bytes).unwrap();
        assert_eq!(frame.restore(&mut copy, &mut replay).unwrap(), wall);
        assert_eq!(events, replay);
        assert!(copy.pressed(32) && copy.released(32) && !copy.down(32) && !copy.down(65));
        assert!(copy.action_pressed("jump") && copy.action_released("jump"));
        assert_eq!(copy.pointer_edges(), input.pointer_edges());
        assert_eq!(copy.mouse_pos(), input.mouse_pos());
        assert_eq!(copy.mouse_wheel(), input.mouse_wheel());
        assert_eq!(copy.mouse_delta(), input.mouse_delta());
        assert!(copy.pad_pressed(4, 1000));
        assert_eq!(copy.pad_stick(4, false), input.pad_stick(4, false));
        input.set_deadzone(0.);
        copy.set_deadzone(0.);
        assert_eq!(copy.pad_stick(4, false), input.pad_stick(4, false));
        copy.end_frame();
        copy.apply(InputEvent {
            kind: FOCUSED,
            code: 0,
            ..Default::default()
        });
        let blurred = Frame::capture(wall, &copy, &VecDeque::new());
        blurred.restore(&mut input, &mut events).unwrap();
        assert!(!input.is_focused() && !input.down(500) && !input.pad_down(4, 1000));
        assert!(events.is_empty());
    }

    #[test]
    fn held_key_replay_releases_once_on_blur_and_stays_up_after_refocus() {
        let mut live = Input::default();
        live.bind("forward", &[87, 258]);
        let mut replay = Input::default();
        let mut queue = VecDeque::new();
        for (event, focused, down, pressed, released) in [
            (Some((KEY_PRESSED, 87)), true, true, true, false),
            (None, true, true, false, false),
            (Some((FOCUSED, 0)), false, false, false, true),
            (Some((FOCUSED, 1)), true, false, false, false),
        ] {
            live.end_frame();
            let mut events = VecDeque::new();
            if let Some((kind, code)) = event {
                events.extend(live.apply(InputEvent {
                    kind,
                    code,
                    ..Default::default()
                }));
            }
            let wall = Duration::from_nanos(16_666_667);
            let bytes = codec()
                .serialize(&Frame::capture(wall, &live, &events))
                .unwrap();
            let frame: Frame = codec().deserialize(&bytes).unwrap();
            replay.end_frame();
            assert_eq!(frame.restore(&mut replay, &mut queue).unwrap(), wall);
            assert_eq!(queue, events);
            assert_eq!(replay.is_focused(), focused);
            assert_eq!(replay.down(87), down);
            assert_eq!(replay.pressed(87), pressed);
            assert_eq!(replay.released(87), released);
            assert_eq!(replay.action_down("forward"), down);
            assert_eq!(replay.action_pressed("forward"), pressed);
            assert_eq!(replay.action_released("forward"), released);
            assert_eq!(replay.wasd(), if down { Vec2::NEG_Y } else { Vec2::ZERO });
        }
    }

    #[test]
    fn invalid_button_or_nonfinite_coordinate_never_enters_the_input_state() {
        let mut input = Input::default();
        let mut events = VecDeque::new();
        let mut bad = Frame::capture(Duration::ZERO, &input, &events);
        bad.buttons.push((u16::MAX, ButtonState::default()));
        assert!(bad.restore(&mut input, &mut events).is_err());
        let mut bad = Frame::capture(Duration::ZERO, &input, &events);
        bad.pointer[2][0] = f32::NAN;
        assert!(bad.restore(&mut input, &mut events).is_err());
        assert_eq!(input.mouse_pos(), Vec2::ZERO);
    }
}
