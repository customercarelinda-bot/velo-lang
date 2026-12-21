use super::*;
use crate::input::InputEvent;

fn event(i: &mut Input, kind: i64, x: f32, y: f32) {
    i.apply(InputEvent {
        kind,
        x,
        y,
        code: if kind == 12 { 0 } else { 500 },
        ..Default::default()
    })
    .unwrap();
}
fn point(i: &mut Input, x: f32, y: f32) {
    event(i, 5, x, y)
}
fn press(i: &mut Input) {
    event(i, 3, 0., 0.)
}
fn release(i: &mut Input) {
    event(i, 4, 0., 0.)
}
fn button(ui: &mut Ui, id: i64) -> Response {
    ui.interact(Area::new(10., 10., 90., 40.), Kind::Button, id)
        .unwrap()
}

#[test]
fn press_capture_click_once_and_cancel_outside() {
    let mut i = Input::default();
    let mut ui = Ui::default();
    point(&mut i, 42., 24.);
    press(&mut i);
    ui.begin(&i, 0.02);
    let down = button(&mut ui, 1);
    assert!(!down.click && down.shrink > 0. && down.hover > 0.);
    assert_eq!(button(&mut ui, 2).drag, None);
    i.end_frame();
    release(&mut i);
    ui.begin(&i, 0.02);
    assert!(button(&mut ui, 1).click);
    assert!(!button(&mut ui, 1).click);
    assert!(!button(&mut ui, 2).click);
    i.end_frame();
    press(&mut i);
    point(&mut i, 140., 30.);
    release(&mut i);
    point(&mut i, 60., 30.);
    ui.begin(&i, 0.02);
    assert!(!button(&mut ui, 1).click);
}
#[test]
fn fast_tap_must_start_inside_and_blur_cancels_capture() {
    let mut i = Input::default();
    let mut ui = Ui::default();
    point(&mut i, 0., 0.);
    press(&mut i);
    point(&mut i, 45., 25.);
    release(&mut i);
    ui.begin(&i, 0.02);
    assert!(!button(&mut ui, 0).click);
    i.end_frame();
    press(&mut i);
    release(&mut i);
    ui.begin(&i, 0.02);
    assert!(button(&mut ui, 0).click);
    i.end_frame();
    press(&mut i);
    ui.begin(&i, 0.02);
    assert!(button(&mut ui, 0).drag.is_some());
    i.end_frame();
    event(&mut i, 12, 0., 0.);
    ui.begin(&i, 0.02);
    assert!(ui.captured.is_none());
    assert!(!button(&mut ui, 0).click);
}
#[test]
fn stick_has_radial_dead_zone_and_captures_outside_its_disk() {
    let mut i = Input::default();
    let mut ui = Ui::default();
    let mut g = Graphics::default();
    let mut axis = |i: &Input| {
        ui.begin(i, 0.02);
        ui.joystick(&mut g, Vec2::splat(80.), 50., 0.1, 3).unwrap()
    };
    point(&mut i, 82., 82.);
    press(&mut i);
    assert_eq!(axis(&i), Vec2::ZERO);
    i.end_frame();
    point(&mut i, 200., 240.);
    assert!(axis(&i).distance(Vec2::new(0.6, 0.8)) < 1e-5);
    i.end_frame();
    release(&mut i);
    assert_eq!(axis(&i), Vec2::ZERO);
}
#[test]
fn explicit_identity_keeps_capture_across_layout_changes() {
    let mut i = Input::default();
    let mut ui = Ui::default();
    let mut g = Graphics::default();
    let old = Area::new(0., 24., 110., 40.);
    let new = Area::new(128., 24., 110., 40.);
    let id = 24_f32.to_bits() as i64;
    point(&mut i, 40., 40.);
    press(&mut i);
    ui.begin(&i, 0.016);
    assert!(!ui.button(&mut g, old, "投放", TEAL, id).unwrap());
    i.end_frame();
    point(&mut i, 150., 40.);
    release(&mut i);
    ui.begin(&i, 0.016);
    assert!(!ui.button(&mut g, old, "重试", SUN, 0).unwrap());
    assert!(ui.button(&mut g, new, "投放", TEAL, id).unwrap());
}

#[test]
fn slider_tracks_drag_outside_both_ends() {
    let mut i = Input::default();
    let mut ui = Ui::default();
    let mut g = Graphics::default();
    let mut sample = |i: &Input| {
        ui.begin(i, 0.02);
        ui.slider(
            &mut g,
            "声量",
            Area::new(10., 10., 100., 46.),
            0.,
            -1.0..=1.0,
            0,
        )
        .unwrap()
    };
    point(&mut i, 35., 33.);
    press(&mut i);
    assert_eq!(sample(&i), -0.5);
    i.end_frame();
    point(&mut i, 200., 100.);
    assert_eq!(sample(&i), 1.);
    i.end_frame();
    point(&mut i, 0., 100.);
    release(&mut i);
    assert_eq!(sample(&i), -1.);
}
#[test]
fn damage_delays_trail_heal_is_immediate_and_stale_widgets_expire() {
    let mut ui = Ui::default();
    let mut g = Graphics::default();
    let i = Input::default();
    let mut health = |x, v| {
        ui.begin(&i, 0.1);
        let a = Area::new(x, 5., 115., 10.);
        ui.health_bar(&mut g, a, v, 100., TEAL, 8).unwrap();
        ui.slots[&a.id(Kind::Health, 8)].trail
    };
    assert_eq!(health(0., 100.), 1.);
    assert_eq!(health(20., 40.), 1.);
    for _ in 0..4 {
        health(20., 40.);
    }
    assert!((0.4..1.).contains(&health(20., 40.)));
    assert_eq!(health(20., 95.), 0.95);
    for _ in 0..180 {
        ui.begin(&i, 0.1);
    }
    assert!(ui.slots.is_empty());
}
#[test]
fn dialog_counts_unicode_characters_and_click_skips_only_current_message() {
    let mut i = Input::default();
    let mut ui = Ui::default();
    let mut g = Graphics::default();
    let mut line = |i: &Input, text| {
        ui.begin(i, 0.25);
        ui.dialog_box(&mut g, text, Area::new(0., 0., 180., 58.), 4., 0)
            .unwrap()
    };
    assert!(!line(&i, "中A"));
    assert!(line(&i, "中A"));
    point(&mut i, 10., 10.);
    press(&mut i);
    release(&mut i);
    assert!(line(&i, "正在启动"));
    i.end_frame();
    assert!(!line(&i, "重试"));
}
#[test]
fn camera_bounds_include_rotated_corners_and_survive_widget_failure() {
    use glam::Affine2;
    let mut g = Graphics::default();
    g.resize(800, 600);
    let view = Affine2::from_angle(0.65);
    g.camera(view);
    let (lo, hi) = g.visible_bounds();
    for corner in [
        Vec2::ZERO,
        Vec2::new(800., 0.),
        Vec2::new(0., 600.),
        Vec2::new(800., 600.),
    ] {
        let point = view.inverse().transform_point2(corner);
        assert!(point.cmpge(lo - 0.001).all() && point.cmple(hi + 0.001).all());
    }
    assert!(
        g.hud(|g| {
            assert!(g.visible_bounds().1.distance(Vec2::new(800., 600.)) < 0.001);
            panel(g, Area::new(0., 0., 0., 12.), INK)
        })
        .is_err()
    );
    assert_eq!(g.visible_bounds(), (lo, hi));
}
