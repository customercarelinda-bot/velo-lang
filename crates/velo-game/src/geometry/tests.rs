use super::*;
use glam::vec2;
use std::f32::consts::{FRAC_PI_2, PI};

fn shape(kind: u32, points: &[Vec2], stroke: f32) -> Vec<Vec2> {
    let mesh = triangles(kind, points, 4.0, stroke, 0.0, Vec2::ONE, Vec2::ZERO).unwrap();
    assert_eq!(mesh.len() % 3, 0);
    mesh
}

fn area(mesh: &[Vec2]) -> f32 {
    mesh.chunks_exact(3)
        .map(|t| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs() * 0.5)
        .sum()
}

#[test]
fn common_shapes_have_correct_areas() {
    for (kind, size, expected) in [
        (RECT, vec2(40.0, 20.0), 800.0),
        (ROUND_RECT, vec2(40.0, 20.0), 800.0 - 16.0 * (4.0 - PI)),
        (CIRCLE, Vec2::splat(50.0), 2500.0 * PI),
        (ELLIPSE, vec2(60.0, 30.0), 1800.0 * PI),
    ] {
        let points = [Vec2::ZERO, size];
        let actual = area(&shape(kind, &points, 0.0));
        assert!((actual / expected - 1.0).abs() < 0.02, "{kind}: {actual}");
        let outline = area(&shape(kind, &points, 2.0));
        assert!(outline > 0.0 && outline < actual);
    }
}

#[test]
fn concave_polygon_respects_winding_and_notch() {
    let mut points = [
        Vec2::ZERO,
        vec2(4.0, 0.0),
        vec2(4.0, 4.0),
        vec2(2.0, 1.0),
        vec2(0.0, 4.0),
        Vec2::ZERO,
    ];
    assert_eq!(area(&shape(POLYGON, &points, 0.0)), 10.0);
    points.reverse();
    assert_eq!(area(&shape(POLYGON, &points, 0.0)), 10.0);
    assert!(!shape(POLYGON, &points, 1.0).is_empty());
}

#[test]
fn line_and_open_cubic_strokes() {
    let endpoints = [Vec2::ZERO, vec2(3.0, 4.0)];
    assert!((area(&shape(LINE, &endpoints, 2.0)) - 10.0).abs() < 0.001);
    let arch = [
        Vec2::ZERO,
        vec2(0.0, 100.0),
        Vec2::splat(100.0),
        vec2(100.0, 0.0),
    ];
    let filled = shape(BEZIER, &arch, 0.0);
    let open = shape(BEZIER, &arch, 1.0);
    assert!((area(&filled) - 6000.0).abs() < 50.0);
    assert!((area(&open) - 200.0).abs() < 1.0);
}

#[test]
fn transform_scales_then_rotates_about_anchor() {
    let points = [vec2(10.0, 20.0), vec2(4.0, 2.0)];
    let mesh = triangles(
        RECT,
        &points,
        0.0,
        0.0,
        FRAC_PI_2,
        vec2(2.0, 3.0),
        Vec2::splat(0.5),
    )
    .unwrap();
    assert!(mesh[0].distance(vec2(15.0, 17.0)) < 0.001);
    assert!((area(&mesh) - 48.0).abs() < 0.001);
    let reflected = triangles(RECT, &points, 0.0, 0.0, 0.0, -Vec2::ONE, Vec2::ZERO).unwrap();
    assert_eq!(reflected[0], points[0]);
}

#[test]
fn invalid_data_does_not_poison_reused_tessellator() {
    for (kind, pts) in [
        (CIRCLE, vec![Vec2::ZERO, -Vec2::ONE]),
        (POLYGON, vec![Vec2::ZERO, Vec2::ONE]),
        (BEZIER, vec![Vec2::ZERO]),
        (RECT, vec![Vec2::NAN, Vec2::ONE]),
        (777, vec![]),
    ] {
        assert!(triangles(kind, &pts, 0.0, 0.0, 0.0, Vec2::ONE, Vec2::ZERO).is_err());
    }
    assert!(shape(ELLIPSE, &[Vec2::ZERO, Vec2::X], 0.0).is_empty());
    assert!(!shape(CIRCLE, &[Vec2::ZERO, Vec2::splat(4.0)], 0.0).is_empty());
}
