//! World-space collision queries and Rapier simulations. All public positions
//! are pixels, times are seconds and rotation is clockwise in y-down coordinates.
mod collision;
#[cfg(test)]
mod tests;
use crate::{Vec2, canvas::Graphics, geometry};
pub use collision::{Hit, Ray, Shape, SpatialGrid};
use rapier2d::prelude::{self as rp, *};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Mutex,
};

#[derive(Default)]
pub struct Physics {
    next: i64,
    worlds: HashMap<i64, World>,
    grids: HashMap<i64, SpatialGrid>,
    pub last_ray: Option<Hit>,
}
impl Physics {
    pub fn create(&mut self, gravity: Vec2) -> Result<i64, String> {
        let world = World::new(gravity)?;
        self.next += 1;
        self.worlds.insert(self.next, world);
        Ok(self.next)
    }
    pub fn world(&mut self, id: i64) -> Result<&mut World, String> {
        self.worlds
            .get_mut(&id)
            .ok_or_else(|| "invalid PhysicsWorld handle".into())
    }
    pub fn create_grid(&mut self, size: f32) -> Result<i64, String> {
        let grid = SpatialGrid::new(size)?;
        self.next += 1;
        self.grids.insert(self.next, grid);
        Ok(self.next)
    }
    pub fn grid(&mut self, id: i64) -> Result<&mut SpatialGrid, String> {
        self.grids
            .get_mut(&id)
            .ok_or_else(|| "invalid SpatialGrid handle".into())
    }
    pub fn release(&mut self, id: i64) {
        self.worlds.remove(&id);
        self.grids.remove(&id);
    }
    /// Tile map ABI uses upper left and size. The rigid body origin is its center.
    pub fn static_rect(
        &mut self,
        world: i64,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> Result<i64, String> {
        let size = Vec2::new(w, h);
        self.world(world)?.add(
            Kind::Static,
            Vec2::new(x, y) + 0.5 * size,
            Form::Box(size),
            0.,
            0.5,
        )
    }
    pub fn remove(&mut self, world: i64, body: i64) -> Result<(), String> {
        self.world(world)?.remove(body)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dynamic,
    Static,
    Kinematic,
    Sensor,
}
#[derive(Clone, Copy)]
pub enum Form {
    Box(Vec2),
    Ball(f32),
}
fn vec2(v: &rp::Vector<f32>) -> Vec2 {
    Vec2::new(v.x, v.y)
}
fn vector(p: Vec2) -> rp::Vector<f32> {
    rp::Vector::new(p.x, p.y)
}
fn validate(p: Vec2) -> Result<(), String> {
    if !p.is_finite() || p.abs().max_element() > 16_777_216. {
        return Err("physics coordinate out of range".into());
    }
    Ok(())
}

/// Record entries at the physics callback, including contact pairs that cross a
/// sensor in a single outer step. No game callbacks run while Rapier is borrowed.
#[derive(Default)]
struct Entered(Mutex<BTreeSet<(i64, i64)>>);
impl EventHandler for Entered {
    fn handle_collision_event(
        &self,
        _: &RigidBodySet,
        colliders: &ColliderSet,
        event: CollisionEvent,
        _: Option<&ContactPair>,
    ) {
        if let CollisionEvent::Started(a, b, _) = event {
            if let (Some(a), Some(b)) = (colliders.get(a), colliders.get(b)) {
                for (sensor, other) in [(a, b), (b, a)] {
                    if sensor.is_sensor() {
                        self.0
                            .lock()
                            .unwrap()
                            .insert((sensor.user_data as i64, other.user_data as i64));
                    }
                }
            }
        }
    }
    fn handle_contact_force_event(
        &self,
        _: f32,
        _: &RigidBodySet,
        _: &ColliderSet,
        _: &ContactPair,
        _: f32,
    ) {
    }
}

pub struct World {
    pipeline: PhysicsPipeline,
    gravity: rp::Vector<f32>,
    islands: IslandManager,
    broad: DefaultBroadPhase,
    narrow: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    joints: ImpulseJointSet,
    articulated: MultibodyJointSet,
    ccd: CCDSolver,
    ids: HashMap<i64, RigidBodyHandle>,
    joint_ids: HashMap<i64, ImpulseJointHandle>,
    next: i64,
    events: Entered,
}
impl World {
    pub fn new(gravity: Vec2) -> Result<Self, String> {
        validate(gravity)?;
        Ok(Self {
            pipeline: PhysicsPipeline::new(),
            gravity: vector(gravity),
            islands: IslandManager::new(),
            broad: DefaultBroadPhase::new(),
            narrow: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            joints: ImpulseJointSet::new(),
            articulated: MultibodyJointSet::new(),
            ccd: CCDSolver::new(),
            ids: HashMap::new(),
            joint_ids: HashMap::new(),
            next: 0,
            events: Entered::default(),
        })
    }
    pub fn add(
        &mut self,
        kind: Kind,
        center: Vec2,
        form: Form,
        restitution: f32,
        friction: f32,
    ) -> Result<i64, String> {
        validate(center)?;
        if !(0.0..=1.0).contains(&restitution) || !friction.is_finite() || friction < 0. {
            return Err("expected restitution in 0..1 and nonnegative friction".into());
        }
        let body = match kind {
            Kind::Static | Kind::Sensor => RigidBodyBuilder::fixed(),
            Kind::Dynamic => RigidBodyBuilder::dynamic().ccd_enabled(true),
            Kind::Kinematic => RigidBodyBuilder::kinematic_velocity_based(),
        }
        .translation(vector(center));
        let side = |d: f32| (0.001..=16_777_216.).contains(&d);
        let mut collider = match form {
            Form::Box(s) if side(s.x) && side(s.y) => ColliderBuilder::cuboid(s.x * 0.5, s.y * 0.5),
            Form::Ball(r) if side(r) => ColliderBuilder::ball(r),
            _ => return Err("invalid collider size or radius".into()),
        };
        if kind == Kind::Sensor {
            collider = collider
                .sensor(true)
                .active_events(ActiveEvents::COLLISION_EVENTS)
                .active_collision_types(
                    ActiveCollisionTypes::default() | ActiveCollisionTypes::KINEMATIC_FIXED,
                );
        }
        self.next += 1;
        let id = self.next;
        let handle = self.bodies.insert(body);
        self.colliders.insert_with_parent(
            collider
                .user_data(id as u128)
                .density(0.0001)
                .friction(friction)
                .restitution(restitution)
                .restitution_combine_rule(CoefficientCombineRule::Max),
            handle,
            &mut self.bodies,
        );
        self.ids.insert(id, handle);
        Ok(id)
    }
    fn handle(&self, id: i64) -> Result<RigidBodyHandle, String> {
        self.ids
            .get(&id)
            .copied()
            .ok_or_else(|| "invalid rigid body handle".into())
    }
    pub fn remove(&mut self, id: i64) -> Result<(), String> {
        let h = self.handle(id)?;
        self.ids.remove(&id);
        self.bodies.remove(
            h,
            &mut self.islands,
            &mut self.colliders,
            &mut self.joints,
            &mut self.articulated,
            true,
        );
        self.joint_ids.retain(|_, j| self.joints.get(*j).is_some());
        self.events
            .0
            .get_mut()
            .unwrap()
            .retain(|&(a, b)| a != id && b != id);
        Ok(())
    }
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    pub fn position(&self, id: i64) -> Result<Vec2, String> {
        Ok(vec2(self.bodies[self.handle(id)?].translation()))
    }
    pub fn velocity(&self, id: i64) -> Result<Vec2, String> {
        Ok(vec2(self.bodies[self.handle(id)?].linvel()))
    }
    pub fn rotation(&self, id: i64) -> Result<f32, String> {
        Ok(self.bodies[self.handle(id)?].rotation().angle())
    }
    pub fn set_position(&mut self, id: i64, p: Vec2) -> Result<(), String> {
        validate(p)?;
        let h = self.handle(id)?;
        self.bodies[h].set_translation(vector(p), true);
        Ok(())
    }
    pub fn set_velocity(&mut self, id: i64, v: Vec2) -> Result<(), String> {
        validate(v)?;
        let h = self.handle(id)?;
        self.bodies[h].set_linvel(vector(v), true);
        Ok(())
    }
    pub fn set_rotation(&mut self, id: i64, r: f32) -> Result<(), String> {
        if !r.is_finite() {
            return Err("invalid angle".into());
        }
        let h = self.handle(id)?;
        self.bodies[h].set_rotation(Rotation::new(r), true);
        Ok(())
    }
    pub fn impulse(&mut self, id: i64, v: Vec2) -> Result<(), String> {
        validate(v)?;
        let h = self.handle(id)?;
        self.bodies[h].apply_impulse(vector(v), true);
        Ok(())
    }
    pub fn step(&mut self, dt: f32) -> Result<(), String> {
        if !(0.0..=1.0).contains(&dt) {
            return Err("physics dt must be in 0..1 seconds".into());
        }
        self.events.0.get_mut().unwrap().clear();
        if dt == 0. {
            return Ok(());
        }
        let count = (dt * 60.).ceil() as usize;
        let params = IntegrationParameters {
            dt: dt / count as f32,
            length_unit: 100.,
            max_ccd_substeps: 4,
            ..Default::default()
        };
        for _ in 0..count {
            self.pipeline.step(
                &self.gravity,
                &params,
                &mut self.islands,
                &mut self.broad,
                &mut self.narrow,
                &mut self.bodies,
                &mut self.colliders,
                &mut self.joints,
                &mut self.articulated,
                &mut self.ccd,
                None,
                &(),
                &self.events,
            );
        }
        Ok(())
    }
    pub fn triggers(&mut self) -> &BTreeSet<(i64, i64)> {
        self.events.0.get_mut().unwrap()
    }
    fn joint(&mut self, a: i64, b: i64, data: impl Into<GenericJoint>) -> Result<i64, String> {
        if a == b {
            return Err("a joint needs two distinct bodies".into());
        }
        let handle = self
            .joints
            .insert(self.handle(a)?, self.handle(b)?, data, true);
        self.next += 1;
        self.joint_ids.insert(self.next, handle);
        Ok(self.next)
    }
    pub fn spring(
        &mut self,
        a: i64,
        b: i64,
        length: f32,
        stiffness: f32,
        damping: f32,
    ) -> Result<i64, String> {
        if [length, stiffness, damping]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.)
            || stiffness == 0.
        {
            return Err(
                "spring requires a positive stiffness and nonnegative length and damping".into(),
            );
        }
        self.joint(a, b, SpringJointBuilder::new(length, stiffness, damping))
    }
    pub fn hinge(&mut self, a: i64, b: i64, pivot: Vec2) -> Result<i64, String> {
        validate(pivot)?;
        let p = Point::new(pivot.x, pivot.y);
        let anchor = |id| {
            Ok::<_, String>(
                self.bodies[self.handle(id)?]
                    .position()
                    .inverse_transform_point(&p),
            )
        };
        self.joint(
            a,
            b,
            RevoluteJointBuilder::new()
                .local_anchor1(anchor(a)?)
                .local_anchor2(anchor(b)?),
        )
    }
    pub fn remove_joint(&mut self, id: i64) -> Result<(), String> {
        let handle = self.joint_ids.remove(&id).ok_or("invalid joint handle")?;
        self.joints.remove(handle, true);
        Ok(())
    }
    pub fn raycast(
        &self,
        origin: Vec2,
        direction: Vec2,
        max_distance: f32,
        include_sensors: bool,
    ) -> Result<Option<Hit>, String> {
        Ray::new(origin, direction, max_distance)?;
        let direction = direction.as_dvec2().normalize().as_vec2();
        let ray = rp::Ray::new(Point::new(origin.x, origin.y), vector(direction));
        let mut best = None;
        for (_, body) in self.bodies.iter() {
            let c = &self.colliders[body.colliders()[0]];
            if c.is_sensor() && !include_sensors {
                continue;
            }
            if let Some(h) =
                c.shape()
                    .cast_ray_and_get_normal(body.position(), &ray, max_distance, true)
            {
                let distance = h.time_of_impact;
                let id = c.user_data as i64;
                if best
                    .as_ref()
                    .is_none_or(|b: &Hit| (distance, id) < (b.distance, b.id))
                {
                    best = Some(Hit {
                        id,
                        point: origin + distance * direction,
                        distance,
                        normal: vec2(&h.normal).normalize_or(-direction),
                    });
                }
            }
        }
        Ok(best)
    }
    pub fn debug_draw(&self, g: &mut Graphics) -> Result<(), String> {
        let outline = |g: &mut Graphics, kind, points: &[Vec2], angle, color| {
            let vertices =
                geometry::triangles(kind, points, 0., 1.5, angle, Vec2::ONE, Vec2::splat(0.5))?;
            g.triangles(&vertices, color, 1., 0)
        };
        for (_, body) in self.bodies.iter() {
            let c = &self.colliders[body.colliders()[0]];
            let pos = vec2(body.translation());
            let angle = body.rotation().angle();
            let color = if c.is_sensor() {
                0xffbf44ff
            } else if body.is_dynamic() {
                0x32ffcaff
            } else if body.is_kinematic() {
                0xf782ffff
            } else {
                0x46a0ffff
            };
            if let Some(cuboid) = c.shape().as_cuboid() {
                let half = vec2(&cuboid.half_extents);
                outline(g, 0, &[pos - half, half * 2.], angle, color)?;
            } else if let Some(ball) = c.shape().as_ball() {
                outline(g, 2, &[pos, Vec2::splat(ball.radius)], 0., color)?;
                outline(
                    g,
                    4,
                    &[pos, pos + Vec2::from_angle(angle) * ball.radius],
                    0.,
                    color,
                )?;
            }
        }
        for (_, j) in self.joints.iter() {
            let a = &self.bodies[j.body1];
            let b = &self.bodies[j.body2];
            let first = vec2(&(a.position() * j.data.local_anchor1()).coords);
            let last = vec2(&(b.position() * j.data.local_anchor2()).coords);
            let chain = [vec2(a.translation()), first, last, vec2(b.translation())];
            for edge in chain.windows(2) {
                if edge[0].distance_squared(edge[1]) > 0.01 {
                    outline(g, 4, edge, 0., 0xf9f044ff)?
                }
            }
            outline(g, 2, &[first, Vec2::splat(3.)], 0., 0xf9f044ff)?;
        }
        Ok(())
    }
}
