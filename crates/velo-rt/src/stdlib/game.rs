//! VeloPlay ABI. Scalar values use the same single-word convention as std.math.
//! Input strings/vectors are borrowed only until the call returns.
use super::*;
use std::cell::RefCell;
use velo_game::{Vec2, scenes::Change, session::Session};
#[cfg(not(target_arch = "wasm32"))]
mod audio;
mod codec;
// Native borrows live inside a runtime call. Browser arguments are copies
// from a different Wasm memory, borrowed for the same expression.
#[cfg(target_arch = "wasm32")]
use crate::audio;
#[cfg(target_arch = "wasm32")]
macro_rules! game_str {
    ($id:expr) => {
        &*text($id)?
    };
}
#[cfg(not(target_arch = "wasm32"))]
macro_rules! game_str {
    ($id:expr) => {
        text($id)?
    };
}
#[cfg(target_arch = "wasm32")]
macro_rules! game_items {
    ($id:expr) => {
        &*items($id)?
    };
}
#[cfg(not(target_arch = "wasm32"))]
macro_rules! game_items {
    ($id:expr) => {
        items($id)?
    };
}
mod d3;
mod font;
mod fx;
mod geometry;
#[cfg(not(target_arch = "wasm32"))]
pub mod hot;
mod motion;
#[cfg(not(target_arch = "wasm32"))]
mod net;
#[cfg(not(target_arch = "wasm32"))]
mod peer;
mod physics;
mod sprite;
mod tilemap;
mod ui;

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn drawing_exports() -> impl Iterator<Item = (&'static str, *const u8, usize)> {
    motion::exports()
        .chain(geometry::exports())
        .chain(font::exports())
        .chain(sprite::exports())
        .chain(audio::exports())
        .chain(fx::exports())
        .chain(physics::exports())
        .chain(tilemap::exports())
        .chain(ui::exports())
        .chain(net::exports())
        .chain(codec::exports())
        .chain(d3::exports())
        .chain(peer::exports())
}

thread_local! {
    static GAME: RefCell<Session> = RefCell::new(Session::default());
    static LOCALE: RefCell<velo_game::i18n::Catalog> = RefCell::new(Default::default());
}

fn session(f: impl FnOnce(&mut Session) -> Result<i64, RtError>) -> Result<i64, RtError> {
    GAME.with(|game| f(&mut game.borrow_mut()))
}

fn nonnegative(x: i64) -> Result<u32, RtError> {
    u32::try_from(x).map_err(|_| invalid("expected non-negative width, height or fps within u32"))
}
fn bits(x: f64) -> i64 {
    x.to_bits() as i64
}
fn real(x: i64) -> f64 {
    f64::from_bits(x as u64)
}
fn axis_value(v: Vec2, axis: i64) -> Result<i64, RtError> {
    match axis {
        0 => Ok(bits(v.x as f64)),
        1 => Ok(bits(v.y as f64)),
        _ => Err(invalid("invalid Vec2 axis")),
    }
}

std_exports! {
    fn velo_game_i18n_load(path) {
        LOCALE.with(|l| Ok(l.borrow_mut().load(game_str!(path)) as i64))
    }
    fn velo_game_i18n_tr(key) {
        LOCALE.with(|l| string(l.borrow().translate(game_str!(key))))
    }
    fn velo_game_i18n_error() {
        LOCALE.with(|l| string(l.borrow().error()))
    }
    fn velo_game_best_score(key, candidate) {
        velo_game::score::best_score(game_str!(key), candidate).map_err(invalid)
    }
    fn velo_game_open_window(title, width, height, fps, vsync, resizable) {
        #[cfg(not(target_arch="wasm32"))]
        if hot::resuming() { return Ok(0); }
        session(|g| {
            g.open(
                game_str!(title), nonnegative(width)?, nonnegative(height)?,
                nonnegative(fps)?, vsync != 0, resizable != 0,
            ).map_err(invalid)?;
            #[cfg(not(target_arch="wasm32"))]
            audio::set_focused(g.is_focused());
            Ok(0)
        })
    }
    fn velo_game_next_frame() {
        #[cfg(not(target_arch="wasm32"))]
        if hot::poll() { return Ok(0); }
        #[cfg(not(target_arch="wasm32"))]
        audio::reap();
        #[cfg(not(target_arch="wasm32"))]
        peer::reap();
        session(|g| {
            let running = g.try_next_frame().map_err(invalid)?;
            #[cfg(not(target_arch="wasm32"))]
            audio::set_focused(g.is_focused());
            Ok(running as i64)
        })
    }
    fn velo_game_reloaded() {
        #[cfg(not(target_arch="wasm32"))]
        { Ok(hot::changed() as i64) }
        #[cfg(target_arch="wasm32")]
        { Ok(0) }
    }
    fn velo_game_close_window() {
        #[cfg(not(target_arch="wasm32"))]
        if hot::switching() { return Ok(0); }
        audio::shutdown();
        LOCALE.with(|l| *l.borrow_mut() = Default::default());
        session(|g| {
            g.close();
            Ok(0)
        })
    }
    fn velo_game_request_close() {
        session(|g| {
            g.request_close();
            Ok(0)
        })
    }
    fn velo_game_present() {
        session(|g| {
            g.present().map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_set_title(title) {
        session(|g| {
            g.set_title(game_str!(title)).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_width() {
        session(|g| Ok(g.size().map_err(invalid)?.0 as i64))
    }
    fn velo_game_height() {
        session(|g| Ok(g.size().map_err(invalid)?.1 as i64))
    }
    fn velo_game_clear(r, gc, b) {
        session(|g| {
            g.clear = [r, gc, b].map(|c| real(c).clamp(0.0, 1.0) as f32);
            let [r,gc,b]=g.clear;
            g.graphics.clear([r,gc,b,1.]);
            Ok(0)
        })
    }
    fn velo_game_poll_event() {
        session(|g| Ok(g.poll_event() as i64))
    }
    fn velo_game_event_kind() {
        session(|g| Ok(g.event.kind))
    }
    fn velo_game_event_code() {
        session(|g| Ok(g.event.code))
    }
    fn velo_game_event_id() {
        session(|g| Ok(g.event.id))
    }
    fn velo_game_event_x() {
        session(|g| Ok(bits(g.event.x as f64)))
    }
    fn velo_game_event_y() {
        session(|g| Ok(bits(g.event.y as f64)))
    }
    fn velo_game_fixed_step() {
        session(|g| Ok(g.clock.fixed_step() as i64))
    }
    fn velo_game_fixed_dt() {
        Ok(bits(velo_game::clock::FIXED_DT))
    }
    fn velo_game_dt() {
        session(|g| Ok(bits(g.clock.dt())))
    }
    fn velo_game_time_fps() {
        session(|g| Ok(bits(g.clock.fps())))
    }
    fn velo_game_time_elapsed() {
        session(|g| Ok(bits(g.clock.elapsed())))
    }
    fn velo_game_time_alpha() {
        session(|g| Ok(bits(g.clock.alpha())))
    }
    fn velo_game_time_scale() {
        session(|g| Ok(bits(g.clock.scale())))
    }
    fn velo_game_time_set_scale(value) {
        session(|g| {
            g.clock.set_scale(real(value)).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_input_down(code) {
        session(|g| Ok(g.input.down(code) as i64))
    }
    fn velo_game_input_pressed(code) {
        session(|g| Ok(g.input.pressed(code) as i64))
    }
    fn velo_game_input_released(code) {
        session(|g| Ok(g.input.released(code) as i64))
    }
    fn velo_game_input_bind(name, codes) {
        session(|g| {
            g.input.bind(game_str!(name), game_items!(codes));
            Ok(0)
        })
    }
    fn velo_game_input_action_down(name) {
        session(|g| Ok(g.input.action_down(game_str!(name)) as i64))
    }
    fn velo_game_input_action_pressed(name) {
        session(|g| Ok(g.input.action_pressed(game_str!(name)) as i64))
    }
    fn velo_game_input_action_released(name) {
        session(|g| Ok(g.input.action_released(game_str!(name)) as i64))
    }
    fn velo_game_input_mouse_wheel() {
        session(|g| Ok(bits(g.input.mouse_wheel() as f64)))
    }
    fn velo_game_input_cursor_visible(visible) {
        session(|g| {
            g.set_cursor_visible(visible != 0).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_input_cursor_locked(locked) {
        session(|g| Ok(g.set_cursor_locked(locked != 0).map_err(invalid)? as i64))
    }
    fn velo_game_input_pad_count() {
        session(|g| Ok(g.input.pad_count() as i64))
    }
    fn velo_game_input_pad_id(index) {
        session(|g| Ok(g.input.pad_id(index as usize).unwrap_or(-1)))
    }
    fn velo_game_input_pad_connected(id) {
        session(|g| Ok(g.input.pad_connected(id) as i64))
    }
    fn velo_game_input_pad_down(code, id) {
        session(|g| Ok(g.input.pad_down(id, code) as i64))
    }
    fn velo_game_input_pad_pressed(code, id) {
        session(|g| Ok(g.input.pad_pressed(id, code) as i64))
    }
    fn velo_game_input_pad_released(code, id) {
        session(|g| Ok(g.input.pad_released(id, code) as i64))
    }
    fn velo_game_input_deadzone(radius) {
        session(|g| {
            g.input.set_deadzone(real(radius) as f32);
            Ok(0)
        })
    }
    fn velo_game_input_rumble(id, strong, weak, ms) {
        #[cfg(target_arch="wasm32")]
        {let _=(id,strong,weak,ms); Ok(0)}
        #[cfg(not(target_arch="wasm32"))]
        session(|g| Ok(g.input.rumble(id, real(strong) as f32, real(weak) as f32, ms.max(0) as u64) as i64))
    }
    fn velo_game_wasd_axis(axis) {
        session(|g| axis_value(g.input.wasd(), axis))
    }
    fn velo_game_arrows_axis(axis) {
        session(|g| axis_value(g.input.arrows(), axis))
    }
    fn velo_game_mouse_pos_axis(axis) {
        session(|g| axis_value(g.input.mouse_pos(), axis))
    }
    fn velo_game_mouse_delta_axis(axis) {
        session(|g| axis_value(g.input.mouse_delta(), axis))
    }
    fn velo_game_world_axis(axis, x, y, zoom, rotation) {
        session(|g| {
            let (w, h) = g.size().map_err(invalid)?;
            let center = Vec2::new(real(x) as f32, real(y) as f32);
            let viewport = Vec2::new(w as f32, h as f32);
            axis_value(g.input.mouse_world(center, real(zoom) as f32, real(rotation) as f32, viewport), axis)
        })
    }
    fn velo_game_stick_axis(axis, id, right) {
        session(|g| axis_value(g.input.pad_stick(id, right != 0), axis))
    }
    fn velo_game_scene_reset() {
        session(|g| {
            g.scenes = Default::default();
            Ok(0)
        })
    }
    fn velo_game_scene_push(name, fade) {
        session(|g| {
            g.scenes.change(Change::Push(game_str!(name).into()), real(fade)).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_scene_pop(fade) {
        session(|g| {
            g.scenes.change(Change::Pop, real(fade)).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_scene_switch(name, fade) {
        session(|g| {
            g.scenes.change(Change::Switch(game_str!(name).into()), real(fade)).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_scene_current() {
        session(|g| string(g.scenes.current()))
    }
    fn velo_game_scene_depth() {
        session(|g| Ok(g.scenes.depth() as i64))
    }
    fn velo_game_scene_transitioning() {
        session(|g| Ok(g.scenes.transitioning() as i64))
    }
    fn velo_game_scene_opacity() {
        session(|g| Ok(bits(g.scenes.opacity() as f64)))
    }
}
