//! The host calls the Velo continuation once per animation frame. Winit
//! delivers browser events asynchronously, never re-entering guest Wasm.
mod display;
mod renderer;
mod viewport;
use crate::input::{Input, InputEvent};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    sync::Arc,
};
use web_sys::HtmlCanvasElement;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys},
    window::{CursorGrabMode, Window as NativeWindow, WindowId},
};

thread_local! {
    static READY:RefCell<Option<Window>>=const{RefCell::new(None)};
    static EVENTS:RefCell<VecDeque<Pending>>=const{RefCell::new(VecDeque::new())};
    static FPS: Cell<u32>=const{Cell::new(0)};
}
enum Pending {
    Window(WindowEvent),
    Device(DeviceEvent),
}
struct Events;
fn enqueue(event: Pending) {
    EVENTS.with_borrow_mut(|q| {
        if q.len() >= 2048 {
            q.pop_front();
        }
        q.push_back(event);
    });
}
impl ApplicationHandler for Events {
    fn resumed(&mut self, _: &ActiveEventLoop) {}
    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if !matches!(event, WindowEvent::RedrawRequested) {
            enqueue(Pending::Window(event))
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if matches!(event, DeviceEvent::MouseMotion { .. }) {
            enqueue(Pending::Device(event))
        }
    }
}
pub fn fps() -> u32 {
    FPS.get()
}

pub async fn prepare(canvas: HtmlCanvasElement, gl: bool) -> Result<String, String> {
    let pump = EventLoop::new().map_err(|e| e.to_string())?;
    // Web supports creating the canvas window before handing the loop to JS.
    let attrs = NativeWindow::default_attributes()
        .with_canvas(Some(canvas.clone()))
        .with_focusable(true)
        .with_prevent_default(true);
    #[allow(deprecated)]
    let native = Arc::new(pump.create_window(attrs).map_err(|e| e.to_string())?);
    let gpu = !gl && wgpu::util::is_browser_webgpu_supported().await;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: if gpu {
            wgpu::Backends::BROWSER_WEBGPU
        } else {
            wgpu::Backends::GL
        },
        ..Default::default()
    });
    let display = display::Display::create(instance, native.clone(), true).await?;
    READY.with_borrow_mut(|r| {
        *r = Some(Window {
            display,
            native,
            canvas,
            size: PhysicalSize::new(1, 1),
            surface: PhysicalSize::new(1, 1),
        })
    });
    pump.spawn_app(Events);
    Ok(if gpu { "WebGPU" } else { "WebGL2" }.into())
}

pub struct Window {
    display: display::Display,
    native: Arc<NativeWindow>,
    canvas: HtmlCanvasElement,
    size: PhysicalSize<u32>,
    surface: PhysicalSize<u32>,
}

impl Input {
    pub fn new() -> Self {
        Self::default()
    }
}
impl Window {
    pub fn open(
        title: &str,
        width: u32,
        height: u32,
        fps: u32,
        _vsync: bool,
        _resizable: bool,
    ) -> Result<Self, String> {
        if width.min(height) == 0 || width.max(height) > 16384 {
            return Err("invalid game canvas size".into());
        }
        let mut w = READY
            .with_borrow_mut(Option::take)
            .ok_or("Web export supports one window")?;
        w.size = PhysicalSize::new(width, height);
        w.surface = w.size;
        w.canvas.set_width(width);
        w.canvas.set_height(height);
        w.set_title(title);
        FPS.set(fps);
        Ok(w)
    }
    pub fn size(&self) -> (u32, u32) {
        self.size.into()
    }
    pub fn set_title(&self, title: &str) {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            doc.set_title(title)
        }
    }
    pub fn set_cursor_visible(&mut self, visible: bool) {
        self.native.set_cursor_visible(visible)
    }
    pub fn set_cursor_locked(&mut self, locked: bool) -> bool {
        self.native
            .set_cursor_grab(if locked {
                CursorGrabMode::Locked
            } else {
                CursorGrabMode::None
            })
            .is_ok()
    }
    pub fn next_frame(&mut self, input: &mut Input, events: &mut VecDeque<InputEvent>) -> bool {
        input.end_frame();
        events.clear();
        // Some mobile browsers report a CSS-sized devicePixelContentBox.
        // Winit scales pointer/touch events by devicePixelRatio. Use that
        // same transform for the backing store, including fractional CSS sizes.
        let rect = self.canvas.get_bounding_client_rect();
        let dpi = self.native.scale_factor();
        let size = PhysicalSize::new(
            (rect.width() * dpi).round() as u32,
            (rect.height() * dpi).round() as u32,
        );
        if size.width > 0 && size.height > 0 && size != self.surface {
            self.canvas.set_width(size.width);
            self.canvas.set_height(size.height);
            self.surface = size;
        }
        let view = viewport::Viewport::new(
            [size.width, size.height],
            [self.size.width, self.size.height],
        );
        EVENTS.with_borrow_mut(|q| {
            for pending in q.drain(..) {
                let event = match pending {
                    Pending::Device(e) => input.device_event(&e),
                    Pending::Window(e) => view.translate(input, e),
                };
                if let Some(e) = event {
                    events.push_back(e)
                }
            }
        });
        true
    }
    pub fn present(
        &mut self,
        rgb: [f32; 3],
        fade: f32,
        g: &mut crate::canvas::Graphics,
    ) -> Result<(), String> {
        self.display
            .present(&self.native, self.surface, rgb, fade, g)
    }
}
