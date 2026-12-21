use super::*;

fn event(kind: i64, code: i64) -> InputEvent {
    InputEvent {
        kind,
        code,
        id: -1,
        ..Default::default()
    }
}

fn pad(id: i64, kind: i64, code: i64) -> InputEvent {
    InputEvent {
        id,
        ..event(kind, code)
    }
}

fn point(kind: i64, x: f32, y: f32) -> InputEvent {
    InputEvent {
        x,
        y,
        ..event(kind, 0)
    }
}

#[test]
fn key_autorepeat_and_a_complete_tap_are_distinct() {
    let mut input = Input::default();
    let press = event(KEY_PRESSED, 32);
    assert_eq!(input.apply(press), Some(press));
    assert!(input.pressed(32) && input.down(32));
    input.end_frame();
    assert!(input.apply(press).is_none());
    assert!(!input.pressed(32) && input.down(32));
    input.apply(event(KEY_RELEASED, 32));
    assert!(input.released(32) && !input.down(32));
    input.end_frame();
    input.apply(press);
    input.apply(event(KEY_RELEASED, 32));
    assert!(input.pressed(32) && input.released(32) && !input.down(32));
    input.end_frame();
    assert!(!input.pressed(32) && !input.released(32));
}

#[test]
fn no_diagonal_speed_bonus_and_opposites_cancel() {
    let mut input = Input::default();
    for code in [87, 68, 258, 257] {
        input.apply(event(KEY_PRESSED, code));
    }
    assert_eq!(input.wasd(), input.arrows());
    assert!(
        input
            .wasd()
            .abs_diff_eq(Vec2::new(1.0, -1.0).normalize(), 1e-6)
    );
    assert!((input.wasd().length() - 1.0).abs() < 1e-6);
    input.apply(event(KEY_PRESSED, 83));
    assert_eq!(input.wasd(), Vec2::X);
    input.apply(event(KEY_PRESSED, 65));
    assert_eq!(input.wasd(), Vec2::ZERO);
}

#[test]
fn shared_modifier_lasts_until_both_sides_released() {
    let mut input = Input::default();
    input.apply(event(KEY_PRESSED, 264));
    assert!(input.pressed(260));
    input.end_frame();
    input.apply(event(KEY_PRESSED, 265));
    input.apply(event(KEY_RELEASED, 264));
    assert!(input.down(260) && !input.released(260) && !input.pressed(260));
    input.apply(event(KEY_RELEASED, 265));
    assert!(input.released(260) && !input.down(260));
}

#[test]
fn multiple_bindings_are_one_logical_button_even_across_devices() {
    let mut input = Input::default();
    input.bind("jump", &[32, 87, 1000, 87]);
    input.apply(event(KEY_PRESSED, 87));
    assert!(input.action_pressed("jump"));
    input.end_frame();
    input.apply(pad(6, PAD_CONNECTED, 0));
    input.apply(pad(6, PAD_PRESSED, 1000));
    input.apply(event(KEY_RELEASED, 87));
    assert!(input.action_down("jump"));
    assert!(!input.action_pressed("jump") && !input.action_released("jump"));
    input.apply(pad(6, PAD_DISCONNECTED, 0));
    assert!(input.action_released("jump"));
    input.bind("jump", &[500]);
    input.apply(event(KEY_PRESSED, 32));
    assert!(!input.action_down("jump"));
    input.apply(event(MOUSE_PRESSED, 500));
    assert!(input.action_pressed("jump"));
    input.bind("jump", &[]);
    assert!(!input.action_down("jump"));
}

#[test]
fn disconnect_releases_only_the_disconnected_controller() {
    let mut input = Input::default();
    for id in [8, 2] {
        input.apply(pad(id, PAD_CONNECTED, 0));
        assert!(input.apply(pad(id, PAD_CONNECTED, 0)).is_none());
        input.apply(pad(id, PAD_PRESSED, 1000));
        assert!(input.pad_pressed(id, 1000));
    }
    assert_eq!(input.pad_count(), 2);
    assert_eq!(input.pad_id(0), Some(2));
    assert_eq!(input.pad_id(1), Some(8));
    input.end_frame();
    input.apply(pad(2, PAD_DISCONNECTED, 0));
    assert!(input.pad_released(2, 1000));
    assert!(input.down(1000) && !input.released(1000));
    assert!(input.pad_down(8, 1000) && input.pad_down(-1, 1000));
    assert_eq!(input.pad_id(0), Some(8));
    assert_eq!(input.pad_id(1), None);
    input.end_frame();
    assert!(input.apply(pad(2, PAD_PRESSED, 1000)).is_none());
    input.apply(pad(8, PAD_RELEASED, 1000));
    assert!(input.released(1000));
    input.apply(pad(2, PAD_CONNECTED, 0));
    assert!(input.pad_connected(2) && !input.pad_down(2, 1000));
}

#[test]
fn radial_deadzone_is_continuous_clamped_and_independent_per_stick() {
    let mut input = Input::default();
    input.set_deadzone(0.2);
    for id in [0, 1] {
        input.apply(pad(id, PAD_CONNECTED, 0));
    }
    let axis = |id, code, x, y| InputEvent {
        x,
        y,
        ..pad(id, PAD_AXIS, code)
    };
    assert!(input.apply(axis(1, 0, 0.14, 0.14)).is_none());
    assert_eq!(input.pad_stick(1, false), Vec2::ZERO);
    let event = input.apply(axis(1, 0, 0.6, 0.0)).unwrap();
    assert!((event.x - 0.5).abs() < 1e-6);
    assert_eq!(input.pad_stick(-1, false), input.pad_stick(1, false));
    input.apply(axis(0, 0, 1.0, -1.0));
    assert!(
        input
            .pad_stick(-1, false)
            .abs_diff_eq(Vec2::new(1.0, -1.0).normalize(), 1e-6)
    );
    input.apply(axis(1, 1, 0.0, -1.0));
    assert_eq!(input.pad_stick(1, true), Vec2::NEG_Y);
    assert_eq!(input.pad_stick(0, true), Vec2::ZERO);
    input.set_deadzone(1.0);
    assert_eq!(input.pad_stick(0, false), Vec2::ZERO);
}

#[test]
fn locked_cursor_uses_raw_motion_exclusively() {
    let mut input = Input::default();
    input.apply(point(MOUSE_MOVED, 100., 50.));
    assert_eq!(input.mouse_delta(), Vec2::ZERO);
    input.apply(point(MOUSE_MOVED, 105., 48.));
    input.apply(point(MOUSE_MOVED, 111., 47.));
    assert!(input.apply(point(MOUSE_MOTION, 8., 9.)).is_none());
    assert_eq!(input.mouse_delta(), Vec2::new(11., -3.));
    input.set_locked(true);
    input.apply(point(MOUSE_MOVED, 400., 200.));
    input.apply(point(MOUSE_MOTION, 1., -1.));
    input.apply(point(MOUSE_MOTION, 2., -2.));
    assert_eq!(input.mouse_delta(), Vec2::new(3., -3.));
    input.end_frame();
    assert_eq!(input.mouse_delta(), Vec2::ZERO);
    input.set_locked(false);
    input.apply(point(MOUSE_MOVED, 900., 500.));
    assert_eq!(input.mouse_delta(), Vec2::ZERO);
}

#[test]
fn camera_inverse_and_click_preserve_physical_position() {
    let mut input = Input::default();
    input.apply(point(MOUSE_MOVED, 420., 310.));
    let click = input.apply(event(MOUSE_PRESSED, 500)).unwrap();
    assert_eq!(Vec2::new(click.x, click.y), input.mouse_pos());
    let center = Vec2::new(100., -10.);
    let viewport = Vec2::new(800., 600.);
    let world = input.mouse_world(center, 2.0, std::f32::consts::FRAC_PI_2, viewport);
    assert!(world.abs_diff_eq(Vec2::new(95., 0.), 1e-5));
    assert_eq!(input.mouse_world(center, 0., 0., viewport), center);
}

#[test]
fn invalid_codes_and_nonfinite_axes_are_ignored() {
    let mut input = Input::default();
    input.apply(event(KEY_PRESSED, 65));
    for code in [-1, i64::MIN, i64::MAX, (1_i64 << 32) + 65] {
        assert!(!input.down(code));
        assert!(!input.pad_pressed(-1, code));
        assert!(input.apply(event(KEY_PRESSED, code)).is_none());
    }
    assert!(input.apply(point(MOUSE_MOVED, f32::NAN, 0.)).is_none());
    assert_eq!(input.mouse_pos(), Vec2::ZERO);
}

#[test]
fn losing_focus_cancels_inputs_including_unconsumed_edges() {
    let mut input = Input::default();
    input.bind("jump", &[32]);
    input.apply(event(KEY_PRESSED, 32));
    input.apply(event(MOUSE_PRESSED, 500));
    input.apply(pad(1, PAD_CONNECTED, 0));
    input.apply(pad(1, PAD_PRESSED, 1000));
    input.apply(event(FOCUSED, 0));
    for code in [32, 500, 1000] {
        assert!(input.released(code) && !input.pressed(code) && !input.down(code));
    }
    assert!(input.action_released("jump") && !input.action_pressed("jump"));
    assert!(input.apply(event(KEY_PRESSED, 32)).is_none());
    input.apply(event(FOCUSED, 1));
    assert!(input.apply(event(KEY_PRESSED, 32)).is_some());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_tables_agree_with_platform_keys_and_pad_offsets() {
    use std::collections::HashSet;
    let mut codes = HashSet::new();
    for &(_, code) in KEYS.iter().chain(MOUSE).chain(PAD) {
        assert!(codes.insert(code), "duplicate code: {code}");
    }
    for (index, &(_, code)) in PAD.iter().enumerate() {
        assert_eq!(pad_index(code), Some(index));
    }
    assert_eq!(keyboard(winit::keyboard::KeyCode::KeyW), Some(87));
    assert_eq!(mouse(winit::event::MouseButton::Left), Some(500));
    assert_eq!(gamepad(gilrs::Button::South), Some(1000));
    assert_eq!(gamepad(gilrs::Button::Unknown), None);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn platform_event_translation_wheel_resize_focus_motion_and_no_gamepad() {
    use winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::*,
    };
    let mut input = Input::default();
    assert!(input.poll_gamepads().is_empty());
    assert!(!input.rumble(-1, 1.0, 1.0, 100));
    let wheel = |delta| WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        phase: TouchPhase::Moved,
        delta,
    };
    input.window_event(&wheel(MouseScrollDelta::LineDelta(0., 2.)));
    input.window_event(&wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        0., -10.,
    ))));
    assert_eq!(input.mouse_wheel(), 1.75);
    input.end_frame();
    assert_eq!(input.mouse_wheel(), 0.);
    input.set_locked(true);
    let motion = DeviceEvent::MouseMotion { delta: (4., 1.) };
    assert_eq!(input.device_event(&motion).unwrap().kind, MOUSE_MOTION);
    input.window_event(&WindowEvent::Focused(false));
    assert_eq!(input.mouse_delta(), Vec2::ZERO);
    let size = input
        .window_event(&WindowEvent::Resized(PhysicalSize::new(640, 480)))
        .unwrap();
    assert_eq!((size.kind, size.x, size.y), (RESIZED, 640., 480.));
    assert_eq!(
        input
            .window_event(&WindowEvent::CloseRequested)
            .unwrap()
            .kind,
        CLOSE
    );
}
