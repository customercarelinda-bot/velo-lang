use super::*;
use crate::input::InputEvent;
fn event(input: &mut Input, kind: i64, code: i64, x: f32, y: f32) {
    input
        .apply(InputEvent {
            kind,
            code,
            x,
            y,
            ..Default::default()
        })
        .unwrap();
}
fn camera() -> Camera {
    Camera::new(Vec3::Z * 5., Vec3::ZERO, 1., 0.1, 100.).unwrap()
}
#[test]
fn fps_diagonal_and_locked_look() {
    let mut input = Input::default();
    let mut camera = camera();
    event(&mut input, 1, 87, 0., 0.);
    event(&mut input, 1, 68, 0., 0.);
    camera.control(&input, 0.25, 4., 0.01, false).unwrap();
    assert!((camera.eye.distance(Vec3::Z * 5.) - 1.).abs() < 1e-5);
    assert!(camera.eye.x > 0. && camera.eye.z < 5.);
    input.set_locked(true);
    event(&mut input, 15, 0, 45., -15.);
    let eye = camera.eye;
    camera.control(&input, 0., 4., 0.01, false).unwrap();
    assert_eq!(eye, camera.eye);
    assert!(camera.target.x > eye.x && camera.target.y > eye.y);
}
#[test]
fn orbit_drag_zoom_and_projection() {
    let mut input = Input::default();
    let mut c = camera();
    event(&mut input, 5, 0, 10., 5.);
    event(&mut input, 3, 500, 0., 0.);
    event(&mut input, 5, 0, 70., 20.);
    event(&mut input, 6, 0, 0., 1.);
    c.control(&input, 0.1, 0., 0.01, true).unwrap();
    assert!(c.eye.length() < 5. && c.eye.x.abs() > 1.);
    assert_eq!(c.target, Vec3::ZERO);
    let projected = c.view_projection(1.6).project_point3(Vec3::ZERO);
    assert!(projected.truncate().length() < 1e-4 && (0.0..1.0).contains(&projected.z));
}
#[test]
fn scene_frame_lifetime_and_limits() {
    let mut s = Scene::default();
    let id = s.add_camera(camera());
    s.begin(id).unwrap();
    let cube = s.primitive(0).unwrap();
    assert_eq!(cube, s.primitive(0).unwrap());
    assert!(
        s.draw(cube, Vec3::ZERO, Quat::IDENTITY, Vec3::ZERO, ([1.; 4], 0.))
            .is_err()
    );
    s.draw(cube, Vec3::ZERO, Quat::IDENTITY, Vec3::ONE, ([1.; 4], 0.))
        .unwrap();
    let light = Light {
        position: Vec3::Y,
        color: Vec3::ONE,
        range: 2.,
    };
    for _ in 0..8 {
        s.point(light).unwrap();
    }
    assert!(s.point(light).is_err());
    s.finish();
    assert!(s.draws.is_empty() && s.camera.is_none() && s.lights.is_empty());
    assert_eq!(s.meshes.len(), 1);
    s.begin(id).unwrap();
    assert!(s.begin(id + 1).is_err());
    assert!(Camera::new(Vec3::ZERO, Vec3::ZERO, 1., 0.1, 100.).is_err());
    assert!(Camera::new(Vec3::Z, Vec3::ZERO, 1., 1., 0.).is_err());
}
