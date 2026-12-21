//! The swapchain is configured lazily. Resize storms only require one
//! reconfiguration, and no surface texture is retained between Velo frames.

use std::sync::{Arc, OnceLock};
use wgpu::{Device, Queue, Surface, SurfaceConfiguration, SurfaceError};
use winit::{dpi::PhysicalSize, window::Window};

pub(super) struct Display {
    surface: Surface<'static>,
    device: Device,
    queue: Queue,
    config: SurfaceConfiguration,
    renderer: super::renderer::Renderer,
    dirty: bool,
    failure: Arc<OnceLock<String>>,
}

impl Display {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn soak_stats(&self) -> Result<(usize, u64, Option<u64>), String> {
        self.device
            .poll(wgpu::PollType::Wait)
            .map_err(|e| e.to_string())?;
        let (sheets, bytes) = self.renderer.texture_stats();
        let allocated = self
            .device
            .generate_allocator_report()
            .map(|r| r.total_allocated_bytes);
        self.check()?;
        Ok((sheets, bytes, allocated))
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn new(window: Arc<Window>, vsync: bool) -> Result<Self, String> {
        // On Windows, repeated Vulkan swapchain resizes can retain dedicated
        // GPU memory even when every application texture has been retired.
        // Try the native DXGI path first and retain normal adapter fallback.
        #[cfg(windows)]
        {
            let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                backends: wgpu::Backends::DX12,
                ..Default::default()
            });
            if let Ok(display) = pollster::block_on(Self::create(instance, window.clone(), vsync)) {
                return Ok(display);
            }
        }
        pollster::block_on(Self::create(wgpu::Instance::default(), window, vsync))
    }

    pub(super) async fn create(
        instance: wgpu::Instance,
        window: Arc<Window>,
        vsync: bool,
    ) -> Result<Self, String> {
        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("wgpu surface: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                // Respect the default display adapter on hybrid Windows systems.
                // Forcing the discrete GPU can stall swapchain acquisition when
                // the panel is driven by the integrated GPU.
                #[cfg(windows)]
                power_preference: wgpu::PowerPreference::from_env().unwrap_or_default(),
                #[cfg(not(windows))]
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|e| format!("wgpu adapter: {e}"))?;
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .ok_or("adapter has no supported surface format")?;
        #[cfg(all(test, not(target_arch = "wasm32")))]
        eprintln!("VeloPlay display adapter: {:?}", adapter.get_info());
        // On WebGPU the canvas itself is unorm. Render through an sRGB
        // view so sampling an sRGB texture and displaying it round-trips.
        if adapter.get_info().backend == wgpu::Backend::BrowserWebGpu && !config.format.is_srgb() {
            config.view_formats = vec![config.format.add_srgb_suffix()];
        }
        config.present_mode = if vsync {
            wgpu::PresentMode::Fifo
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        let limits = if adapter.get_info().backend == wgpu::Backend::Gl {
            wgpu::Limits::downlevel_webgl2_defaults()
        } else {
            wgpu::Limits::downlevel_defaults()
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("VeloPlay"),
                required_limits: limits.using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("wgpu device: {e}"))?;
        // Don't let the default uncaptured-error panic cross the runtime ABI.
        let failure = Arc::new(OnceLock::new());
        let lost = failure.clone();
        device.set_device_lost_callback(move |reason, message| {
            let _ = lost.set(format!("wgpu device lost ({reason:?}): {message}"));
        });
        let errors = failure.clone();
        device.on_uncaptured_error(Box::new(move |error| {
            let _ = errors.set(format!("wgpu: {error}"));
        }));
        Ok(Self {
            renderer: super::renderer::Renderer::new(&device, &queue),
            surface,
            device,
            queue,
            config,
            dirty: true,
            failure,
        })
    }

    fn check(&self) -> Result<(), String> {
        match self.failure.get() {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    pub(super) fn present(
        &mut self,
        window: &Window,
        size: PhysicalSize<u32>,
        rgb: [f32; 3],
        fade: f32,
        graphics: &mut crate::canvas::Graphics,
    ) -> Result<(), String> {
        self.check()?;
        if self.dirty || (self.config.width, self.config.height) != size.into() {
            if size.width.max(size.height) > self.device.limits().max_texture_dimension_2d {
                return Err("window exceeds the GPU's maximum texture size".into());
            }
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
            self.check()?;
            self.dirty = false;
        }
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(SurfaceError::Lost | SurfaceError::Outdated) => {
                self.dirty = true;
                return Ok(());
            }
            Err(SurfaceError::Timeout) => return Ok(()),
            Err(e) => return Err(format!("wgpu surface: {e}")),
        };
        self.dirty = frame.suboptimal;
        let format = self
            .config
            .view_formats
            .first()
            .copied()
            .unwrap_or(self.config.format);
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.renderer.draw(
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            format,
            [size.width, size.height],
            graphics,
            clear_color(rgb, 0.),
            fade,
        )?;
        self.queue.submit([encoder.finish()]);
        window.pre_present_notify();
        frame.present();
        self.check()
    }
}

fn clear_color(rgb: [f32; 3], fade: f32) -> wgpu::Color {
    let unit = |value: f32| {
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let visibility = 1.0 - unit(fade);
    let [r, g, b] = rgb.map(|v| f64::from(unit(v) * visibility));
    wgpu::Color { r, g, b, a: 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_fade_uses_linear_rgb_and_keeps_surface_opaque() {
        let color = clear_color([0.25, 0.5, 1.0], 0.5);
        assert_eq!(
            [color.r, color.g, color.b, color.a],
            [0.125, 0.25, 0.5, 1.0]
        );
        assert_eq!(clear_color([1.0; 3], 1.0), wgpu::Color::BLACK);
        assert_eq!(clear_color([2.0, -1.0, f32::NAN], -0.5), wgpu::Color::RED);
    }
}
