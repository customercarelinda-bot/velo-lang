//! One owner per event-loop thread. Winit and GPU objects never cross the
//! runtime ABI, and callbacks run only after the event pump releases its borrows.
#[cfg(not(target_arch = "wasm32"))]
use crate::input::tape::Tape;
use crate::{
    clock::Clock,
    input::{Input, InputEvent},
    scenes::Scenes,
    window::Window,
};
use std::collections::VecDeque;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

pub struct Session {
    window: Option<Window>,
    #[cfg(not(target_arch = "wasm32"))]
    headless: Option<(u32, u32, std::time::Duration)>,
    #[cfg(not(target_arch = "wasm32"))]
    tape: Tape,
    pub clock: Clock,
    pub input: Input,
    pub scenes: Scenes,
    pub event: InputEvent,
    events: VecDeque<InputEvent>,
    last: Instant,
    quit: bool,
    pub clear: [f32; 3],
    pub graphics: crate::canvas::Graphics,
    pub physics: crate::physics::Physics,
    pub maps: crate::tilemap::Maps,
    pub fx: crate::fx::Effects,
    pub ui: crate::ui::Ui,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            window: None,
            #[cfg(not(target_arch = "wasm32"))]
            headless: None,
            #[cfg(not(target_arch = "wasm32"))]
            tape: Tape::Off,
            clock: Clock::default(),
            input: Input::default(),
            scenes: Scenes::default(),
            event: InputEvent::default(),
            events: VecDeque::new(),
            last: Instant::now(),
            quit: false,
            clear: [0.; 3],
            graphics: Default::default(),
            physics: Default::default(),
            maps: Default::default(),
            fx: Default::default(),
            ui: Default::default(),
        }
    }
}
impl Session {
    pub fn open(
        &mut self,
        title: &str,
        width: u32,
        height: u32,
        fps: u32,
        vsync: bool,
        resizable: bool,
    ) -> Result<(), String> {
        if self.window.is_some() {
            return Err("Window.open: close the active window first".into());
        }
        // Headless runs exercise the same frame state, scene and resource
        // caches on build machines without a desktop or display adapter.
        #[cfg(not(target_arch = "wasm32"))]
        if std::env::var_os("VELOPLAY_HEADLESS").is_some_and(|mode| mode == "1") {
            if self.headless.is_some() {
                return Err("Window.open: close the active window first".into());
            }
            if !(1..=32767).contains(&width)
                || !(1..=32767).contains(&height)
                || title.contains('\0')
            {
                return Err("invalid headless window dimensions or title".into());
            }
            *self = Self {
                tape: Tape::open(width, height)?,
                ..Self::default()
            };
            let rate = if fps == 0 { 60 } else { fps };
            self.headless = Some((
                width,
                height,
                std::time::Duration::from_secs_f64(1. / f64::from(rate)),
            ));
            self.graphics.resize(width, height);
            return Ok(());
        }
        let window = Window::open(title, width, height, fps, vsync, resizable)?;
        #[cfg(not(target_arch = "wasm32"))]
        let tape = Tape::open(width, height)?;
        *self = Self {
            window: Some(window),
            #[cfg(not(target_arch = "wasm32"))]
            input: if tape.replaying() {
                Input::default()
            } else {
                Input::new()
            },
            #[cfg(not(target_arch = "wasm32"))]
            tape,
            #[cfg(target_arch = "wasm32")]
            input: Input::new(),
            ..Self::default()
        };
        self.graphics.resize(width, height);
        Ok(())
    }
    pub fn window(&mut self) -> Result<&mut Window, String> {
        self.window
            .as_mut()
            .ok_or_else(|| "no active VeloPlay window".into())
    }
    pub fn size(&mut self) -> Result<(u32, u32), String> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((w, h, _)) = self.headless {
            return Ok((w, h));
        }
        Ok(self.window()?.size())
    }
    pub fn set_title(&mut self, title: &str) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.headless.is_some() {
            return Ok(());
        }
        self.window()?.set_title(title);
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_focused(&self) -> bool {
        self.window.as_ref().is_none_or(Window::focused) && self.input.is_focused()
    }

    pub fn set_cursor_visible(&mut self, visible: bool) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.headless.is_some() {
            return Ok(());
        }
        self.window()?.set_cursor_visible(visible);
        Ok(())
    }

    pub fn set_cursor_locked(&mut self, locked: bool) -> Result<bool, String> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.headless.is_some() {
            self.input.set_locked(locked);
            return Ok(true);
        }
        let success = self.window()?.set_cursor_locked(locked);
        if success {
            self.input.set_locked(locked && self.input.is_focused());
        }
        Ok(success)
    }
    pub fn request_close(&mut self) {
        self.quit = true;
    }
    pub fn close(&mut self) {
        *self = Self::default();
    }
    pub fn next_frame(&mut self) -> bool {
        self.try_next_frame().unwrap_or_else(|error| {
            eprintln!("VeloPlay: {error}");
            self.request_close();
            false
        })
    }
    pub fn try_next_frame(&mut self) -> Result<bool, String> {
        if self.quit {
            return Ok(false);
        }
        let (w, h) = match self.window.as_mut() {
            Some(window) => {
                if !window.next_frame(&mut self.input, &mut self.events) {
                    return Ok(false);
                }
                window.size()
            }
            #[cfg(not(target_arch = "wasm32"))]
            None if self.headless.is_some() => {
                let (w, h, interval) = self.headless.unwrap();
                if !self.tape.replaying() {
                    std::thread::sleep(interval.saturating_sub(self.last.elapsed()));
                }
                self.input.end_frame();
                self.events.clear();
                (w, h)
            }
            None => return Ok(false),
        };
        let now = Instant::now();
        let wall = now.duration_since(self.last);
        #[cfg(not(target_arch = "wasm32"))]
        let Some(wall) = self.tape.frame(wall, &mut self.input, &mut self.events)? else {
            self.request_close();
            return Ok(false);
        };
        self.clock.advance(wall);
        self.ui.begin(&self.input, wall.as_secs_f32());
        self.fx.advance(self.clock.dt() as f32);
        self.last = now;
        self.scenes.advance(self.clock.dt());
        self.graphics.resize(w, h);
        self.graphics.elapsed = self.clock.elapsed() as f32;
        for cam in &mut self.graphics.cameras {
            cam.advance(self.clock.dt() as f32);
        }
        Ok(true)
    }
    pub fn poll_event(&mut self) -> bool {
        if let Some(event) = self.events.pop_front() {
            self.event = event;
            true
        } else {
            false
        }
    }
    pub fn present(&mut self) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.headless.is_some() {
            self.graphics.updates.clear();
        }
        if let Some(window) = self.window.as_mut() {
            window.present(self.clear, self.scenes.opacity(), &mut self.graphics)?;
        }
        self.graphics.finish();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn poll_is_fifo_and_close_resets_all_state() {
        let mut s = Session::default();
        assert!(!s.next_frame());
        for code in [42, 80] {
            s.events.push_back(InputEvent {
                code,
                ..Default::default()
            });
        }
        assert!(s.poll_event());
        assert_eq!(s.event.code, 42);
        assert!(s.poll_event());
        assert_eq!(s.event.code, 80);
        assert!(!s.poll_event());
        s.clock.set_scale(0.25).unwrap();
        s.request_close();
        s.close();
        assert_eq!(s.clock.scale(), 1.);
        assert!(s.window().is_err());
    }
}
