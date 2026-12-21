//! Devices can be absent in CI, over Remote Desktop, or before a headset
//! connects. A clocked sink runs the identical mixer without touching the OS.
use super::mixer::{Mixer, Shared};
use cpal::{
    FromSample, SampleFormat as F, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub(super) struct Output {
    stream: Option<cpal::Stream>,
    error: Option<String>,
    sink: Option<(Arc<AtomicBool>, thread::JoinHandle<()>)>,
}
impl Output {
    pub fn open(shared: Arc<Shared>) -> (Self, u32) {
        let result = if std::env::var_os("VELOPLAY_AUDIO").is_some_and(|s| s == "silent") {
            Err("silent output requested".into())
        } else {
            std::panic::catch_unwind(|| device(shared.clone()))
                .unwrap_or_else(|_| Err("audio host initialization failed".into()))
        };
        match result {
            Ok((stream, rate)) => (
                Self {
                    stream: Some(stream),
                    error: None,
                    sink: None,
                },
                rate,
            ),
            Err(msg) => (Self::silent(shared, 48000, msg), 48000),
        }
    }
    pub fn silent(shared: Arc<Shared>, rate: u32, msg: String) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        let sink = thread::Builder::new()
            .name("VeloPlay silent audio".into())
            .spawn(move || {
                let mut mixer = Mixer::new(shared);
                let frames = 256;
                let interval = Duration::from_secs_f64(frames as f64 / rate as f64);
                let mut next = Instant::now();
                while !quit.load(Ordering::Relaxed) {
                    mixer.render(frames, |_, _| {});
                    next += interval;
                    let now = Instant::now();
                    if next < now {
                        next = now
                    }
                    thread::park_timeout(next - now);
                }
            })
            .ok()
            .map(|thread| (stop, thread));
        Self {
            stream: None,
            error: Some(msg),
            sink,
        }
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn available(&self) -> bool {
        self.stream.is_some()
    }
    pub fn disconnect(&mut self) {
        drop(self.stream.take());
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if let Some((stop, worker)) = self.sink.take() {
            stop.store(true, Ordering::Relaxed);
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

fn device(shared: Arc<Shared>) -> Result<(cpal::Stream, u32), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no default audio output")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let mut config = supported.config();
    let rate = config.sample_rate.0;
    if config.channels == 0 || !(8000..=768000).contains(&rate) {
        return Err("unsupported output configuration".into());
    }
    let start = |config: &cpal::StreamConfig| match supported.sample_format() {
        F::F32 => open::<f32>(&device, config, shared.clone()),
        F::F64 => open::<f64>(&device, config, shared.clone()),
        F::I8 => open::<i8>(&device, config, shared.clone()),
        F::I16 => open::<i16>(&device, config, shared.clone()),
        F::I24 => open::<cpal::I24>(&device, config, shared.clone()),
        F::I32 => open::<i32>(&device, config, shared.clone()),
        F::I64 => open::<i64>(&device, config, shared.clone()),
        F::U8 => open::<u8>(&device, config, shared.clone()),
        F::U16 => open::<u16>(&device, config, shared.clone()),
        F::U32 => open::<u32>(&device, config, shared.clone()),
        F::U64 => open::<u64>(&device, config, shared.clone()),
        _ => Err("unsupported device sample format".into()),
    };
    // Prefer a short block, but drivers can impose a larger hardware period.
    if let cpal::SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
        config.buffer_size = cpal::BufferSize::Fixed(256.clamp(min, max));
        if let Ok(s) = start(&config) {
            return Ok((s, rate));
        }
        config.buffer_size = cpal::BufferSize::Default;
    }
    Ok((start(&config)?, rate))
}
fn open<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String> {
    let channels = config.channels as usize;
    let mut mixer = Mixer::new(shared.clone());
    let stream = device
        .build_output_stream(
            config,
            move |out: &mut [T], _| {
                mixer.render(out.len() / channels, |i, [l, r]| {
                    let frame = &mut out[i * channels..(i + 1) * channels];
                    if channels == 1 {
                        frame[0] = T::from_sample((l + r) * 0.5)
                    } else {
                        frame[0] = T::from_sample(l);
                        frame[1] = T::from_sample(r);
                        frame[2..].fill(T::EQUILIBRIUM);
                    }
                });
            },
            move |_| shared.failed.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
