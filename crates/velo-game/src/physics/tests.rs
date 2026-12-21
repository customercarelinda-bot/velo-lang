use super::*;

#[test]
fn overlap_moves_first_shape_including_containment_and_tangency() {
    let wall = Shape::rect(Vec2::ZERO, Vec2::splat(10.)).unwrap();
    let blocker = Shape::rect(Vec2::new(9., 2.), Vec2::splat(4.)).unwrap();
    let circle = Shape::circle(Vec2::new(11., 5.), 2.).unwrap();
    let polygon = Shape::polygon(&[
        Vec2::ZERO,
        Vec2::new(10., 0.),
        Vec2::splat(10.),
        Vec2::new(0., 10.),
    ])
    .unwrap();
    for shape in [&wall, &polygon] {
        for other in [&circle, &blocker] {
            assert!(shape.hits(other) && other.hits(shape));
            assert_eq!(shape.overlap(other), -Vec2::X);
            assert_eq!(other.overlap(shape), Vec2::X);
        }
        let inside = Shape::circle(Vec2::new(7., 4.), 1.).unwrap();
        assert_eq!(inside.overlap(shape), Vec2::X * 4.);
        let tangent = Shape::circle(Vec2::new(12., 4.), 2.).unwrap();
        assert!(shape.hits(&tangent));
        assert_eq!(shape.overlap(&tangent), Vec2::ZERO);
    }
    let corner = Shape::circle(Vec2::splat(11.), 2.).unwrap();
    assert!((corner.overlap(&wall).length() - (2. - 2f32.sqrt())).abs() < 1e-5);
    let same = Shape::circle(Vec2::splat(11.), 1.).unwrap();
    assert_eq!(corner.overlap(&same).length(), 3.);
}

#[test]
fn concave_outline_keeps_notch_and_rejects_invalid_polygons() {
    let notch = Shape::polygon(&[
        Vec2::ZERO,
        Vec2::new(10., 0.),
        Vec2::new(10., 3.),
        Vec2::splat(3.),
        Vec2::new(3., 10.),
        Vec2::new(0., 10.),
        Vec2::ZERO,
    ])
    .unwrap();
    let ball = Shape::circle(Vec2::splat(5.), 1.).unwrap();
    let box_in_notch = Shape::rect(Vec2::splat(4.), Vec2::splat(2.)).unwrap();
    assert!(!notch.hits(&ball) && !box_in_notch.hits(&notch));
    assert_eq!(notch.overlap(&ball), Vec2::ZERO);
    let hit = notch
        .raycast(Ray::new(Vec2::splat(5.), -Vec2::Y * 3., 2.).unwrap())
        .unwrap();
    assert_eq!(hit.distance, 2.);
    assert_eq!(hit.normal, Vec2::Y);
    assert!(Shape::polygon(&[Vec2::ZERO, Vec2::ONE, Vec2::X, Vec2::Y]).is_err());
    assert!(Shape::polygon(&[Vec2::ZERO, Vec2::X, Vec2::X, Vec2::Y]).is_err());
    assert!(Shape::polygon(&[]).is_err());
    assert!(Shape::circle(Vec2::ZERO, f32::NAN).is_err());
    assert!(Shape::rect(Vec2::ZERO, Vec2::X).is_err());
}

#[test]
fn rays_clamp_range_and_normalize_directions() {
    let shape = Shape::circle(Vec2::splat(5.), 1.).unwrap();
    let origin = Vec2::new(0., 4.);
    assert!(Ray::new(origin, Vec2::ZERO, 20.).is_err());
    assert!(
        shape
            .raycast(Ray::new(origin, Vec2::X, 4.99).unwrap())
            .is_none()
    );
    let h = shape
        .raycast(Ray::new(origin, Vec2::X * 3., 5.).unwrap())
        .unwrap();
    assert_eq!(h.point, Vec2::new(5., 4.));
    assert_eq!(h.normal, -Vec2::Y);
    let h = shape
        .raycast(Ray::new(Vec2::splat(5.), Vec2::X, 0.).unwrap())
        .unwrap();
    assert_eq!(h.distance, 0.);
}

#[test]
fn grid_replaces_atomically_deduplicates_and_matches_linear_scan() {
    let mut grid = SpatialGrid::new(2.).unwrap();
    let mut shapes = Vec::new();
    for i in -5..=5 {
        let s = Shape::circle(Vec2::new(i as f32 * 2., (i * i % 7) as f32 - 3.), 1.5).unwrap();
        grid.insert(i, s.clone()).unwrap();
        shapes.push((i, s));
    }
    let query = Shape::rect(Vec2::splat(-14.), Vec2::splat(28.)).unwrap();
    assert_eq!(grid.query(&query), (-5..=5).collect::<Vec<_>>());
    for dx in -6..=6 {
        for dy in -6..=6 {
            let dir = Vec2::new(dx as f32, dy as f32);
            if dir == Vec2::ZERO {
                continue;
            }
            let ray = Ray::new(Vec2::new(-6., 6.), dir, 20.).unwrap();
            let expected = shapes
                .iter()
                .filter_map(|(i, s)| s.raycast(ray).map(|h| (h.distance, *i)))
                .min_by(|a, b| a.partial_cmp(b).unwrap());
            assert_eq!(grid.raycast(ray).map(|h| (h.distance, h.id)), expected);
        }
    }
    grid.insert(4, Shape::circle(Vec2::splat(200.), 1.).unwrap())
        .unwrap();
    assert!(
        grid.insert(2, Shape::circle(Vec2::ZERO, 1e8).unwrap())
            .is_err()
    );
    assert!(grid.remove(-2));
    assert!(!grid.remove(-2));
    assert_eq!(grid.query(&query), vec![-5, -4, -3, -1, 0, 1, 2, 3, 5]);
}

#[test]
fn long_grid_rays_keep_nearest_hit_and_find_sparse_targets() {
    let mut grid = SpatialGrid::new(1.).unwrap();
    let ray = Ray::new(Vec2::ZERO, Vec2::X, 1_000_000.).unwrap();
    grid.insert(9, Shape::circle(Vec2::X * 900_000., 3.).unwrap())
        .unwrap();
    assert_eq!(grid.raycast(ray).unwrap().distance, 899_997.);
    grid.insert(4, Shape::circle(Vec2::X * 5., 2.).unwrap())
        .unwrap();
    assert_eq!(grid.raycast(ray).unwrap().id, 4);
    let miss = Ray::new(Vec2::ZERO, Vec2::Y, 1_000_000.).unwrap();
    assert!(grid.raycast(miss).is_none());
}

#[test]
fn grid_corner_contacts_and_tied_hits_choose_lowest_id() {
    let mut grid = SpatialGrid::new(1.).unwrap();
    for i in [80, 7] {
        grid.insert(i, Shape::rect(Vec2::new(1., 1.), Vec2::ONE).unwrap())
            .unwrap();
    }
    let ray = Ray::new(Vec2::new(2., 0.), Vec2::new(-1., 1.), 4.).unwrap();
    assert_eq!(grid.raycast(ray).unwrap().id, 7);
}

#[test]
fn dynamic_box_rebounds_off_tile_and_world_rejects_stale_handles() {
    let mut physics = Physics::default();
    let id = physics.create(Vec2::Y * 980.).unwrap();
    let floor = physics.static_rect(id, -100., 100., 200., 20.).unwrap();
    let w = physics.world(id).unwrap();
    assert_eq!(w.position(floor).unwrap(), Vec2::new(0., 110.));
    let block = w
        .add(
            Kind::Dynamic,
            Vec2::ZERO,
            Form::Box(Vec2::splat(10.)),
            0.9,
            0.2,
        )
        .unwrap();
    w.step(0.53).unwrap();
    assert!(w.velocity(block).unwrap().y < -100.);
    assert!(w.position(block).unwrap().y < 90.);
    w.remove(block).unwrap();
    assert!(w.velocity(block).is_err());
    assert!(w.remove(block).is_err());
    assert!(w.step(f32::NAN).is_err());
    physics.release(id);
    assert!(physics.world(id).is_err());
}

#[test]
fn sensors_emit_entries_once_for_kinematic_movement_and_ignore_solid_response() {
    let mut w = World::new(Vec2::ZERO).unwrap();
    let sensor = w
        .add(Kind::Sensor, Vec2::ZERO, Form::Ball(10.), 0., 0.)
        .unwrap();
    let mover = w
        .add(
            Kind::Kinematic,
            Vec2::ZERO,
            Form::Box(Vec2::splat(5.)),
            0.,
            0.,
        )
        .unwrap();
    w.set_velocity(mover, Vec2::X * 100.).unwrap();
    w.step(1. / 60.).unwrap();
    assert_eq!(w.triggers(), &BTreeSet::from([(sensor, mover)]));
    w.step(1. / 60.).unwrap();
    assert!(w.triggers().is_empty());
    w.step(0.5).unwrap();
    assert!(w.position(mover).unwrap().x > 50.);
    w.set_velocity(mover, -Vec2::X * 200.).unwrap();
    w.step(0.5).unwrap();
    assert!(w.triggers().contains(&(sensor, mover)));
    let origin = Vec2::new(0., -30.);
    assert!(w.raycast(origin, Vec2::Y, 30., false).unwrap().is_none());
    assert_eq!(
        w.raycast(origin, Vec2::Y, 30., true).unwrap().unwrap().id,
        sensor
    );
    w.set_position(mover, Vec2::ZERO).unwrap();
    w.set_rotation(mover, 0.4).unwrap();
    assert_eq!(
        w.raycast(origin, Vec2::Y, 30., false).unwrap().unwrap().id,
        mover
    );
}

#[test]
fn spring_pulls_hinge_constrains_and_debug_draw_batches_wireframes() {
    let mut w = World::new(Vec2::ZERO).unwrap();
    let anchor = w
        .add(Kind::Static, Vec2::ZERO, Form::Box(Vec2::splat(4.)), 0., 0.)
        .unwrap();
    let mass = w
        .add(Kind::Dynamic, Vec2::X * 100., Form::Ball(10.), 0., 0.)
        .unwrap();
    assert!(w.hinge(mass, mass, Vec2::ZERO).is_err());
    let hinge = w.hinge(anchor, mass, Vec2::ZERO).unwrap();
    w.impulse(mass, Vec2::Y).unwrap();
    w.step(0.2).unwrap();
    assert!((w.position(mass).unwrap().length() - 100.).abs() < 1.);
    w.remove_joint(hinge).unwrap();
    let spring = w.spring(anchor, mass, 50., 8., 1.).unwrap();
    w.step(0.1).unwrap();
    assert!(w.position(mass).unwrap().length() < 99.);
    let mut graphics = Graphics::default();
    graphics.resize(320, 240);
    w.debug_draw(&mut graphics).unwrap();
    assert!(graphics.instances() > 10);
    assert_eq!(graphics.draw_calls(), 1);
    w.remove(mass).unwrap();
    assert!(w.remove_joint(spring).is_err());
}
