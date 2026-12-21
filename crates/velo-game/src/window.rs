//! Winit is pumped by the Velo caller. No OS callback ever re-enters the JIT.

mod display;
mod renderer;
mod viewport;

use crate::input::{Input, InputEvent};
use display::Display;
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{DeviceEvent, DeviceId, ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    platform::pump_events::{EventLoopExtPumpEvents, PumpStatus},
    window::{CursorGrabMode, Fullscreen, Window as NativeWindow, WindowAttributes, WindowId},
};

type Pump = Rc<RefCell<EventLoop<()>>>;

// Winit permits only one EventLoop per process. Closing a Velo window releases
// the GPU surface and OS window, but a later open on this thread reuses the pump.
thread_local! {
    static PUMP: Result<Pump, String> = create_pump();
}

fn create_pump() -> Result<Pump, String> {
    // The X11 event loop uses infallible, lazy XKB handles. On minimal
    // installations fail before entering winit, including in the crash dialog.
    #[cfg(target_os = "linux")]
    {
        if xkbcommon_dl::xkbcommon_option().is_none()
            || xkbcommon_dl::xkbcommon_compose_option().is_none()
        {
            return Err("X11 keyboard support requires libxkbcommon.so.0".into());
        }
        if xkbcommon_dl::x11::xkbcommon_x11_option().is_none() {
            return Err(
                "X11 keyboard support requires libxkbcommon-x11.so.0 and libxcb-xkb.so.1".into(),
            );
        }
    }
    let mut builder = EventLoop::builder();
    #[cfg(windows)]
    winit::platform::windows::EventLoopBuilderExtWindows::with_any_thread(&mut builder, true);
    #[cfg(target_os = "linux")]
    winit::platform::x11::EventLoopBuilderExtX11::with_any_thread(&mut builder, true);
    let event_loop = builder.build().map_err(|e| format!("winit: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    Ok(Rc::new(RefCell::new(event_loop)))
}

struct CreateWindow {
    attributes: Option<WindowAttributes>,
    result: Option<Result<NativeWindow, String>>,
}

impl ApplicationHandler for CreateWindow {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(attributes) = self.attributes.take() {
            self.result = Some(
                event_loop
                    .create_window(attributes)
                    .map_err(|e| e.to_string()),
            );
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // A second open on a running loop doesn't generate another Resumed.
        self.resumed(event_loop);
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

struct Pacer {
    deadline: Instant,
    interval: Duration,
}

impl Pacer {
    fn new(now: Instant, fps: u32) -> Self {
        Self {
            deadline: now,
            interval: if fps == 0 {
                Duration::ZERO
            } else {
                Duration::from_secs_f64(1.0 / f64::from(fps))
            },
        }
    }

    fn advance(&mut self, now: Instant, hidden: bool) {
        let interval = if hidden {
            self.interval.max(Duration::from_millis(100))
        } else {
            self.interval
        };
        // Preserve the phase through timer jitter. Skip missed frames after
        // long stalls instead of issuing a burst of back-to-back redraws.
        let next = self.deadline + interval;
        self.deadline = if next > now { next } else { now + interval };
    }
}

pub struct Window {
    display: Display,
    native: Arc<NativeWindow>,
    pump: Pump,
    pacer: Pacer,
    size: PhysicalSize<u32>,
    logical: [u32; 2],
    closed: bool,
    suspended: bool,
    focused: bool,
    cursor_visible: bool,
    want_lock: bool,
    locked: bool,
}

impl Window {
    pub fn open(
        title: &str,
        width: u32,
        height: u32,
        fps: u32,
        vsync: bool,
        resizable: bool,
    ) -> Result<Self, String> {
        if !(1..=32767).contains(&width) || !(1..=32767).contains(&height) {
            return Err("window dimensions must be in 1..=32767".into());
        }
        if title.contains('\0') {
            return Err("window title contains NUL".into());
        }
        let pump = PUMP.with(Clone::clone)?;
        let attributes = NativeWindow::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(width, height))
            .with_resizable(resizable)
            .with_visible(false);
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Only bundled games carry our RT_GROUP_ICON resource.
            match Icon::from_resource(crate::vpak::ICON_ID, Some(PhysicalSize::new(32, 32))) {
                Ok(icon) => attributes
                    .with_window_icon(Some(icon))
                    .with_taskbar_icon(Icon::from_resource(crate::vpak::ICON_ID, None).ok()),
                Err(_) => attributes,
            }
        };
        let mut create = CreateWindow {
            attributes: Some(attributes),
            result: None,
        };
        pump.borrow_mut()
            .pump_app_events(Some(Duration::ZERO), &mut create);
        let native = Arc::new(create.result.ok_or("window initialization interrupted")??);
        let display = Display::new(native.clone(), vsync)?;
        native.set_visible(true);
        Ok(Self {
            display,
            pump,
            pacer: Pacer::new(Instant::now(), fps),
            size: native.inner_size(),
            logical: [width, height],
            closed: false,
            suspended: false,
            focused: native.has_focus(),
            native,
            cursor_visible: true,
            want_lock: false,
            locked: false,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.logical.into()
    }

    pub fn physical_size(&self) -> (u32, u32) {
        self.size.into()
    }

    pub fn request_size(&self, width: u32, height: u32) -> Result<(), String> {
        if !(1..=32767).contains(&width) || !(1..=32767).contains(&height) {
            return Err("window dimensions must be in 1..=32767".into());
        }
        let _ = self
            .native
            .request_inner_size(PhysicalSize::new(width, height));
        Ok(())
    }

    pub fn set_fullscreen(&self, fullscreen: bool) {
        self.native.set_fullscreen(
            fullscreen.then(|| Fullscreen::Borderless(self.native.current_monitor())),
        );
    }

    pub fn set_minimized(&self, minimized: bool) {
        self.native.set_minimized(minimized);
    }

    pub fn focused(&self) -> bool {
        self.focused && !self.suspended
    }

    pub fn set_title(&self, title: &str) {
        if !title.contains('\0') {
            self.native.set_title(title);
        }
    }

    /// Place two independent game processes next to each other in physical pixels.
    pub fn place_peer(&self, right: bool) {
        if let Some(monitor) = self.native.current_monitor() {
            let size = monitor.size();
            let origin = monitor.position();
            let window = self.native.outer_size();
            let middle = (size.width / 2) as i32;
            let x = if right {
                middle + 4
            } else {
                middle - 4 - window.width as i32
            };
            let x = x.clamp(0, size.width.saturating_sub(window.width) as i32);
            let y = (size.height.saturating_sub(window.height) / 2) as i32;
            self.native
                .set_outer_position(winit::dpi::PhysicalPosition::new(
                    origin.x + x,
                    origin.y + y,
                ));
        }
    }

    pub fn set_cursor_visible(&mut self, visible: bool) {
        self.cursor_visible = visible;
        self.native
            .set_cursor_visible(!self.focused || (visible && !self.locked));
    }

    pub fn set_cursor_locked(&mut self, locked: bool) -> bool {
        self.want_lock = locked;
        let grab = self.focused && locked;
        if self.locked != grab {
            let result = if grab {
                self.native
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| {
                        // Win32 uses confinement + raw DeviceEvent::MouseMotion.
                        self.native.set_cursor_grab(CursorGrabMode::Confined)
                    })
            } else {
                self.native.set_cursor_grab(CursorGrabMode::None)
            };
            if result.is_err() {
                self.want_lock = self.locked;
                return false;
            }
            self.locked = grab;
        }
        self.set_cursor_visible(self.cursor_visible);
        true
    }

    fn hidden(&self) -> bool {
        self.suspended
            || self.size.width == 0
            || self.size.height == 0
            || self.native.is_minimized() == Some(true)
    }

    pub fn next_frame(&mut self, input: &mut Input, events: &mut VecDeque<InputEvent>) -> bool {
        if self.closed {
            return false;
        }
        // One reset per frame, irrespective of how many early wakeups occur.
        events.clear();
        input.end_frame();
        if input.is_focused() != self.focused() {
            events.extend(input.window_event(&WindowEvent::Focused(self.focused())));
        }
        input.set_locked(self.locked);
        let pump = self.pump.clone();
        let mut pump = pump.borrow_mut();
        loop {
            let timeout = self
                .pacer
                .deadline
                .saturating_duration_since(Instant::now());
            let mut handler = Frame {
                window: self,
                input,
                events,
            };
            if let PumpStatus::Exit(_) = pump.pump_app_events(Some(timeout), &mut handler) {
                self.closed = true;
            }
            if self.closed || Instant::now() >= self.pacer.deadline {
                break;
            }
        }
        events.extend(input.poll_gamepads());
        self.pacer.advance(Instant::now(), self.hidden());
        // Deliver the Close event to on_event before stopping on the next call.
        true
    }

    pub fn present(
        &mut self,
        rgb: [f32; 3],
        fade: f32,
        graphics: &mut crate::canvas::Graphics,
    ) -> Result<(), String> {
        if !self.closed && !self.hidden() {
            self.display
                .present(&self.native, self.size, rgb, fade, graphics)?;
        }
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.cursor_visible = true;
        self.set_cursor_locked(false);
        self.native.set_visible(false);
    }
}

struct Frame<'a> {
    window: &'a mut Window,
    input: &'a mut Input,
    events: &'a mut VecDeque<InputEvent>,
}

impl ApplicationHandler for Frame<'_> {
    fn resumed(&mut self, _: &ActiveEventLoop) {
        if self.window.suspended {
            self.window.suspended = false;
            self.window.focused = self.window.native.has_focus();
            self.events.extend(
                self.input
                    .window_event(&WindowEvent::Focused(self.window.focused)),
            );
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.window.suspended = true;
        self.events
            .extend(self.input.window_event(&WindowEvent::Focused(false)));
    }

    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let window = &mut self.window;
        if id != window.native.id() {
            return;
        }
        match event {
            WindowEvent::Resized(size) => window.size = size,
            WindowEvent::ScaleFactorChanged { .. } => window.size = window.native.inner_size(),
            WindowEvent::KeyboardInput {
                ref event,
                is_synthetic: false,
                ..
            } if window.focused
                && event.physical_key == PhysicalKey::Code(KeyCode::F11)
                && event.state == ElementState::Pressed
                && !event.repeat =>
            {
                window.set_fullscreen(window.native.fullscreen().is_none());
            }
            WindowEvent::CloseRequested | WindowEvent::Destroyed => window.closed = true,
            WindowEvent::Focused(focus) => {
                window.focused = focus;
                window.set_cursor_locked(window.want_lock);
                self.input.set_locked(window.locked);
            }
            _ => {}
        }
        let view = viewport::Viewport::new([window.size.width, window.size.height], window.logical);
        self.events.extend(view.translate(self.input, event));
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if self.window.focused {
            self.events.extend(self.input.device_event(&event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_requests_fail_before_initializing_os() {
        assert!(Window::open("bad", 0, 600, 60, true, true).is_err());
        assert!(Window::open("bad", 800, u32::MAX, 60, true, true).is_err());
        assert!(Window::open("bad\0title", 800, 600, 60, true, true).is_err());
    }

    #[test]
    fn frame_deadlines_absorb_jitter_and_skip_stalls() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut pacer = Pacer::new(start, 100);
        pacer.advance(start, false);
        assert_eq!(pacer.deadline, start + ms(10));
        pacer.advance(start + ms(11), false);
        assert_eq!(pacer.deadline, start + ms(20));
        pacer.advance(start + ms(99), false);
        assert_eq!(pacer.deadline, start + ms(109));
    }

    #[test]
    fn uncapped_rendering_still_sleeps_when_minimized() {
        let start = Instant::now();
        let mut pacer = Pacer::new(start, 0);
        pacer.advance(start, false);
        assert_eq!(pacer.deadline, start);
        pacer.advance(start, true);
        assert_eq!(pacer.deadline, start + Duration::from_millis(100));
    }
}
