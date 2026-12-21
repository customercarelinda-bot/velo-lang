//! The workspace suite exercises one full cycle. scripts/soak-game.ps1 runs
//! 200 consecutive cycles in an isolated process and samples it at barriers.
use crate::{
    Vec2,
    audio::AudioProbe,
    canvas::{FULL, Graphics, Material},
    fx::Effects,
    input::Input,
    physics::{Form, Kind, World},
    scenes::{Change, Scenes},
    window::Window,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::VecDeque,
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

// Only this crate's test executable uses the meter. The script isolates this
// test so parallel tests cannot contribute to live Rust allocation totals.
struct Meter;
#[global_allocator]
static ALLOCATOR: Meter = Meter;
static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: System receives every allocation and its unchanged layout. The
// bookkeeping never allocates, changes alignment, or dereferences a pointer.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = unsafe { System.realloc(p, layout, size) };
        if !new.is_null() {
            LIVE.fetch_add(size.wrapping_sub(layout.size()), Ordering::Relaxed);
        }
        new
    }
}

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn resource_lifecycle() -> Result<(), String> {
    let mode = std::env::var("VELOPLAY_SOAK").unwrap_or_default();
    let frames = match mode.as_str() {
        "" => 500,
        "cpu" | "desktop" => 100_000,
        _ => return Err("expected VELOPLAY_SOAK=desktop or cpu".into()),
    };
    let mut window = if mode == "desktop" {
        Some(Window::open("VeloPlay soak", 320, 180, 0, false, true)?)
    } else {
        None
    };
    let path = std::env::temp_dir().join(format!("velo-soak-{}.png", std::process::id()));
    let mut file = fs::File::create_new(&path).map_err(|e| e.to_string())?;
    let fixture = Fixture(path);
    let png = image::RgbaImage::from_fn(128, 128, |x, y| {
        image::Rgba([x as u8 * 2, y as u8 * 2, 240, 255])
    });
    png.write_to(&mut file, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    drop(file);
    let path = fixture.0.to_str().ok_or("non-UTF8 fixture path")?;
    let mut input = Input::default();
    let mut events = VecDeque::new();
    let mut scenes = Scenes::default();
    let mut graphics = Graphics::default();
    let mut fx = Effects::default();
    let mut world = World::new(Vec2::new(0., 980.))?;
    let mut audio = AudioProbe::new();
    let mut times = Vec::with_capacity(10_000);
    let (mut switches, mut sprites, mut bodies, mut particles, mut unloaded) = (0, 0, 0, 0, 0);
    let (mut resized, mut minimized, mut restored) = (0, 0, 0);
    let mut previous = (320, 180);
    let mut was_minimized = false;
    let (mut tex, mut target) = (0, 0);
    scenes.change(Change::Push("lobby".into()), 0.)?;
    let mut active = String::new();
    // Initialize the monitoring pipe before the first memory sample.
    let sync = std::env::var_os("VELOPLAY_SOAK_SYNC").map(|_| io::stdin());
    for i in 0..frames {
        let started = Instant::now();
        let phase = i % 500;
        let width = [352, 256, 384, 320][phase.min(3)];
        if let Some(w) = &mut window {
            if phase < 4 {
                w.request_size(width, 180)?;
            }
            match i % 2500 {
                100 => w.set_minimized(true),
                101 => w.set_minimized(false),
                _ => {}
            }
            if !w.next_frame(&mut input, &mut events) {
                return Err(format!("window closed at frame {i}"));
            }
            let hidden = w.native.is_minimized().unwrap_or(false);
            minimized += usize::from(!was_minimized && hidden);
            restored += usize::from(was_minimized && !hidden);
            was_minimized = hidden;
            let current = w.native.inner_size().into();
            resized += usize::from(current != previous && !hidden);
            previous = current;
            let (x, y) = w.size();
            graphics.resize(x, y);
        } else {
            graphics.resize(width, 180);
        }
        if phase == 0 {
            active = format!("arena-{:03}", i / 500);
            scenes.change(Change::Switch(active.clone()), 0.1)?;
        }
        scenes.advance(1. / 60.);
        if phase == 499 {
            assert_eq!(scenes.current(), active);
            assert_eq!(scenes.depth(), 1);
            assert!(!scenes.transitioning());
            switches += 1;
        }
        if i % 50 == 0 {
            let old = tex;
            tex = graphics.texture(path)?;
            assert_ne!(tex, old);
            assert_eq!(graphics.texture(path)?, tex);
            target = graphics.target(64, 64)?;
        }
        graphics.set_target(target)?;
        graphics.clear([0.08, 0.13, 0.2, 1.]);
        graphics.set_target(0)?;
        let mut ids = [0; 10];
        for (index, id) in ids.iter_mut().enumerate() {
            let pos = Vec2::new(14. + index as f32 * 25., 33. + (i % 94) as f32);
            *id = world.add(Kind::Dynamic, pos, Form::Ball(6.), 0.4, 0.5)?;
            world.set_velocity(*id, Vec2::new(8., -40.))?;
        }
        world.step(1. / 60.)?;
        for id in ids {
            graphics.sprite(
                Material {
                    texture: tex,
                    ..Default::default()
                },
                world.position(id)?,
                Vec2::splat(18.),
                FULL,
                u32::MAX,
                1.,
                i as f32 * 0.02,
                Vec2::splat(0.5),
                1.,
            )?;
            sprites += 1;
            world.remove(id)?;
            bodies += 1;
        }
        assert_eq!(graphics.instances(), 10);
        assert!(world.is_empty());
        fx.advance(1. / 60.);
        let prior = fx.count();
        fx.burst(Vec2::new(150., 90.), 0xfca010ff, 10, 160., 0.16)?;
        assert_eq!(fx.count() - prior, 10);
        particles += fx.count() - prior;
        fx.draw(&mut graphics)?;
        audio.tick(i);
        if i % 50 == 49 {
            // The final draw must still work for both queued texture types.
            for id in [tex, target] {
                graphics.release_texture(id)?;
                assert!(graphics.release_texture(id).is_err());
                assert!(graphics.texture_size(id).is_err());
                unloaded += 1;
            }
        }
        if let Some(w) = &mut window {
            w.present([0.01, 0.02, 0.03], scenes.opacity(), &mut graphics)?;
        } else {
            graphics.updates.clear();
        }
        graphics.finish();
        assert_eq!(graphics.instances(), 0);
        if i % 50 == 49 {
            assert_eq!(graphics.images.len(), 1, "only the particle atlas survives");
            assert!(graphics.updates.is_empty());
        }
        times.push(started.elapsed().as_nanos());
        if (i + 1) % 10_000 == 0 {
            times.sort_unstable();
            let p99 = times[9899];
            let max = times[9999];
            times.clear();
            let (sheets, bytes, gpu) = if let Some(w) = &window {
                let stats = w.display.soak_stats()?;
                assert!(stats.0 <= 4, "leaked GPU texture handles");
                stats
            } else {
                (0, 0, None)
            };
            let allocated = gpu.map_or_else(|| "NA".into(), |v| v.to_string());
            let live = LIVE.load(Ordering::Relaxed);
            println!(
                "SOAK,{},{p99},{max},{sheets},{bytes},{allocated},{switches},{unloaded},{resized},{minimized},{restored},{live}",
                i + 1
            );
            io::stdout().flush().unwrap();
            if let Some(stdin) = &sync {
                let mut ack = String::new();
                stdin.read_line(&mut ack).map_err(|e| e.to_string())?;
                assert_eq!(ack.trim(), "continue");
            }
        }
    }
    fx.advance(1.);
    assert_eq!(fx.count(), 0);
    assert_eq!(switches, frames / 500);
    assert_eq!(
        (sprites, bodies, particles),
        (frames * 10, frames * 10, frames * 10)
    );
    assert_eq!(unloaded, frames / 25);
    assert!((0.1..1.).contains(&audio.peak) && audio.delta < 0.12);
    if let Some(w) = &mut window {
        // Flush retirements before the device is dropped.
        w.present([0.; 3], 0., &mut graphics)?;
        assert_eq!(
            w.display.soak_stats()?.0,
            2,
            "white pixel and particle atlas"
        );
        assert!(resized > 0 && minimized > 0 && restored > 0);
    }
    println!(
        "DONE frames={frames} scenes={switches} sprites={sprites} bodies={bodies} particles={particles} unloaded={unloaded} synth_reaped={} peak={} max_delta={} audio_over_budget={} resized={resized} minimized={minimized} restored={restored}",
        audio.retired, audio.peak, audio.delta, audio.over_budget
    );
    Ok(())
}
