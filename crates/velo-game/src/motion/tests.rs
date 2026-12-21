use super::*;
use glam::vec2;

#[test]
fn camera_matches_mouse_world_convention() {
    let cam = Camera2D::new(vec2(100., -10.), 2., std::f32::consts::FRAC_PI_2);
    let view = cam.transform(vec2(800., 600.));
    assert!(
        view.transform_point2(cam.center)
            .abs_diff_eq(vec2(400., 300.), 1e-4)
    );
    let cursor = vec2(420., 310.);
    let world = vec2(95., 0.);
    assert!(view.transform_point2(world).abs_diff_eq(cursor, 1e-4));
    assert!(
        view.inverse()
            .transform_point2(cursor)
            .abs_diff_eq(world, 1e-4)
    );
}

#[test]
fn follow_is_independent_of_frame_rate_and_respects_pause() {
    let mut a = Camera2D::new(Vec2::ZERO, 1., 0.);
    let mut b = a;
    let target = vec2(-10., 20.);
    a.follow(target, 8., 0.25);
    for _ in 0..30 {
        b.follow(target, 8., 1. / 120.);
    }
    assert!(a.center.abs_diff_eq(b.center, 1e-5));
    assert!(a.center.y > 0. && a.center.y < 20.);
    let previous = a.center;
    a.follow(target, 8., 0.);
    assert_eq!(a.center, previous);
    a.follow(target, 0., 0.01);
    assert_eq!(a.center, target);
}

#[test]
fn shake_is_screen_space_deterministic_and_returns_to_origin() {
    let mut cam = Camera2D::new(vec2(45., 10.), 4., 0.75);
    let size = vec2(1280., 720.);
    let original = cam.transform(size);
    cam.shake(12., 0.25);
    let start = cam.transform(size);
    assert_eq!(start.translation - original.translation, vec2(12., 0.));
    cam.advance(0.);
    assert_eq!(start, cam.transform(size));
    for _ in 0..16 {
        cam.advance(1. / 64.);
        let view = cam.transform(size);
        assert!(view.translation.distance(original.translation) <= 12.);
        let point = vec2(72., 7.);
        let projected = view.transform_point2(point);
        assert!(
            view.inverse()
                .transform_point2(projected)
                .abs_diff_eq(point, 1e-4)
        );
    }
    assert_eq!(cam.transform(size), original);
}

#[test]
fn animator_wraps_skipped_frames_and_repeated_play_keeps_fraction() {
    let mut actor = Animator::default();
    actor.add("idle", &[3, 4, 5, 6], 8., true).unwrap();
    assert_eq!(actor.frame(), 3);
    actor.advance(31.1875);
    assert_eq!(actor.frame(), 4);
    actor.play("idle", false).unwrap();
    actor.advance(0.0625);
    assert_eq!(actor.frame(), 5);
    actor.advance(0.);
    actor.advance(f32::NAN);
    assert_eq!(actor.frame(), 5);
    assert!(!actor.finished());
    actor.play("idle", true).unwrap();
    assert_eq!(actor.frame(), 3);
}

#[test]
fn animator_one_shot_retains_final_pose_until_transition_or_restart() {
    let mut actor = Animator::default();
    actor.add("run", &[1, 2], 10., true).unwrap();
    actor.add("attack", &[7, 9, 8], 4., false).unwrap();
    actor.play("attack", false).unwrap();
    actor.advance(0.5);
    assert_eq!(actor.frame(), 8);
    assert!(!actor.finished());
    actor.advance(0.25);
    assert!(actor.finished());
    actor.advance(20.);
    assert_eq!(actor.frame(), 8);
    actor.play("attack", true).unwrap();
    assert_eq!(actor.frame(), 7);
    assert!(!actor.finished());
    actor.play("run", false).unwrap();
    assert_eq!(actor.frame(), 1);
}

#[test]
fn invalid_clip_commands_are_atomic() {
    let mut actor = Animator::default();
    actor.advance(1.);
    assert_eq!(actor.frame(), 0);
    assert!(actor.add("", &[4], 4., false).is_err());
    assert!(actor.add("idle", &[], 4., false).is_err());
    assert!(actor.add("idle", &[-1], 4., false).is_err());
    assert!(actor.add("idle", &[i64::MAX], 4., false).is_err());
    assert!(actor.add("idle", &[4], 0., false).is_err());
    assert!(actor.add("idle", &[4], f32::NAN, false).is_err());
    actor.add("idle", &[4], 4., false).unwrap();
    assert!(actor.add("idle", &[5], 4., true).is_err());
    assert!(actor.play("missing", true).is_err());
    assert_eq!(actor.frame(), 4);
}

#[test]
fn grid_uses_row_major_cells_and_independent_flips() {
    assert_eq!(
        grid(8, 4, 17, false, false).unwrap(),
        [0.125, 0.5, 0.125, 0.25]
    );
    assert_eq!(
        grid(8, 4, 17, true, false).unwrap(),
        [0.25, 0.5, -0.125, 0.25]
    );
    assert_eq!(
        grid(8, 4, 17, false, true).unwrap(),
        [0.125, 0.75, 0.125, -0.25]
    );
    assert_eq!(grid(8, 4, 31, true, true).unwrap(), [1., 1., -0.125, -0.25]);
    for (x, y, f) in [(0, 4, 0), (8, 0, 0), (8, 4, 32), (u32::MAX, 1, u32::MAX)] {
        assert!(grid(x, y, f, false, false).is_err());
    }
    assert!(grid(65536, 65536, u32::MAX, true, true).is_ok());
}

#[test]
fn nine_patch_preserves_unscaled_corners_and_stretches_center() {
    let pieces = nine_patch(vec2(32., 16.), vec2(100., 50.), [4., 2., 8., 4.]).unwrap();
    assert_eq!(pieces.len(), 9);
    assert_eq!(pieces[0].0, [0., 0., 4., 2.]);
    assert_eq!(
        pieces[4],
        ([4., 2., 88., 44.], [0.125, 0.125, 0.625, 0.625])
    );
    assert_eq!(pieces[8].0, [92., 46., 8., 4.]);
}

#[test]
fn nine_patch_fits_small_targets_without_overdraw_or_holes() {
    let source = vec2(32., 16.);
    let borders = [4., 2., 8., 4.];
    let small = nine_patch(source, vec2(6., 3.), borders).unwrap();
    assert_eq!(small.len(), 4);
    assert_eq!(small[0].0, [0., 0., 2., 1.]);
    assert_eq!(small[3].0, [2., 1., 4., 2.]);
    for w in 0..32 {
        for h in 0..16 {
            let pieces = nine_patch(source, vec2(w as f32, h as f32), borders).unwrap();
            let area = pieces.iter().map(|(d, _)| d[2] * d[3]).sum::<f32>();
            assert!((area - (w * h) as f32).abs() < 1e-4);
        }
    }
    assert_eq!(nine_patch(source, source, [0.; 4]).unwrap().len(), 1);
    assert!(nine_patch(source, source, [10.; 4]).is_err());
    assert!(nine_patch(source, source, [f32::NAN; 4]).is_err());
    assert!(nine_patch(Vec2::ZERO, source, borders).is_err());
}
