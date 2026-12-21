//! Allocation-free primitive tests. The simple-polygon path handles concavities
//! without silently replacing the outline with its convex hull.
use crate::Vec2;
use glam::DVec2;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone)]
pub enum Shape {
    Rect([DVec2; 4]),
    Circle { center: DVec2, radius: f64 },
    Polygon(Vec<DVec2>),
}
#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub id: i64,
    pub distance: f32,
    pub point: Vec2,
    pub normal: Vec2,
}

#[derive(Clone, Copy)]
pub struct Ray {
    origin: DVec2,
    direction: DVec2,
    max_distance: f64,
}
impl Ray {
    pub fn new(origin: Vec2, direction: Vec2, max_distance: f32) -> Result<Self, String> {
        if !origin.is_finite() || !max_distance.is_finite() || max_distance < 0. {
            return Err("invalid ray origin or maximum distance".into());
        }
        let direction = direction
            .as_dvec2()
            .try_normalize()
            .ok_or("ray direction must be finite and nonzero")?;
        Ok(Self {
            origin: origin.as_dvec2(),
            direction,
            max_distance: max_distance.into(),
        })
    }
    fn hit(self, d: f64, n: DVec2) -> Option<Hit> {
        (d >= 0. && d <= self.max_distance).then(|| Hit {
            id: 0,
            distance: d as f32,
            point: (self.origin + self.direction * d).as_vec2(),
            normal: n.as_vec2(),
        })
    }
}

fn edges(points: &[DVec2]) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}
fn on_segment(p: DVec2, a: DVec2, b: DVec2) -> bool {
    (b - a).perp_dot(p - a) == 0. && (p - a).dot(p - b) <= 0.
}
fn segments(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |a: DVec2, b: DVec2, c: DVec2| (b - a).perp_dot(c - a);
    let (ab_c, ab_d, cd_a, cd_b) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
    (ab_c * ab_d < 0. && cd_a * cd_b < 0.)
        || on_segment(c, a, b)
        || on_segment(d, a, b)
        || on_segment(a, c, d)
        || on_segment(b, c, d)
}
fn contains(points: &[DVec2], p: DVec2) -> bool {
    let mut inside = false;
    for (a, b) in edges(points) {
        if on_segment(p, a, b) {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            inside = !inside
        }
    }
    inside
}
impl Shape {
    pub fn rect(origin: Vec2, size: Vec2) -> Result<Self, String> {
        if !origin.is_finite() || !(origin + size).is_finite() || size.min_element() <= 0. {
            return Err("Rect requires finite coordinates and positive dimensions".into());
        }
        let a = origin.as_dvec2();
        let b = a + size.as_dvec2();
        Ok(Self::Rect([
            a,
            DVec2::new(b.x, a.y),
            b,
            DVec2::new(a.x, b.y),
        ]))
    }
    pub fn circle(center: Vec2, radius: f32) -> Result<Self, String> {
        if !center.is_finite() || !radius.is_finite() || radius <= 0. {
            return Err("Circle requires a finite center and positive radius".into());
        }
        Ok(Self::Circle {
            center: center.as_dvec2(),
            radius: radius.into(),
        })
    }
    pub fn polygon(points: &[Vec2]) -> Result<Self, String> {
        let mut ps: Vec<_> = points.iter().map(|p| p.as_dvec2()).collect();
        if ps.first() == ps.last() {
            ps.pop();
        }
        if ps.len() < 3 || ps.iter().any(|p| !p.is_finite()) || edges(&ps).any(|(a, b)| a == b) {
            return Err(
                "Polygon needs three or more finite vertices without zero-length edges".into(),
            );
        }
        let area: f64 = edges(&ps).map(|(a, b)| a.perp_dot(b)).sum();
        if area == 0. {
            return Err("Polygon area must be nonzero".into());
        }
        for (i, (a, b)) in edges(&ps).enumerate() {
            let next = ps[(i + 2) % ps.len()];
            if (b - a).perp_dot(next - b) == 0. && (b - a).dot(next - b) < 0. {
                return Err("Polygon edges cannot double back".into());
            }
            for (j, (c, d)) in edges(&ps).enumerate().skip(i + 2) {
                if i == 0 && j + 1 == ps.len() {
                    continue;
                }
                if segments(a, b, c, d) {
                    return Err("Polygon edges cannot self-intersect".into());
                }
            }
        }
        Ok(Self::Polygon(ps))
    }
    fn vertices(&self) -> &[DVec2] {
        match self {
            Self::Rect(p) => p,
            Self::Polygon(p) => p,
            Self::Circle { .. } => &[],
        }
    }
    fn bounds(&self) -> (DVec2, DVec2) {
        match self {
            Self::Circle { center, radius } => (*center - *radius, *center + *radius),
            Self::Rect(p) => (p[0], p[2]),
            Self::Polygon(ps) => ps
                .iter()
                .fold((ps[0], ps[0]), |(lo, hi), &p| (lo.min(p), hi.max(p))),
        }
    }
    pub fn hits(&self, other: &Self) -> bool {
        let (a, b) = self.bounds();
        let (c, d) = other.bounds();
        if a.cmpgt(d).any() || c.cmpgt(b).any() {
            return false;
        }
        match (self, other) {
            (Self::Rect(_), Self::Rect(_)) => true,
            (
                Self::Circle {
                    center: a,
                    radius: r,
                },
                Self::Circle {
                    center: b,
                    radius: s,
                },
            ) => a.distance_squared(*b) <= (r + s) * (r + s),
            (Self::Circle { center, radius }, p) | (p, Self::Circle { center, radius }) => {
                let ps = p.vertices();
                contains(ps, *center)
                    || edges(ps).any(|(a, b)| {
                        let edge = b - a;
                        let t = ((*center - a).dot(edge) / edge.length_squared()).clamp(0., 1.);
                        center.distance_squared(a + t * edge) <= radius * radius
                    })
            }
            _ => {
                let p = self.vertices();
                let q = other.vertices();
                contains(p, q[0])
                    || contains(q, p[0])
                    || edges(p).any(|(a, b)| edges(q).any(|(c, d)| segments(a, b, c, d)))
            }
        }
    }
    fn project(&self, n: DVec2) -> (f64, f64) {
        if let Self::Circle { center, radius } = self {
            let t = n.dot(*center);
            (t - radius, t + radius)
        } else {
            self.vertices()
                .iter()
                .map(|p| p.dot(n))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                    (lo.min(d), hi.max(d))
                })
        }
    }
    /// Direction moves self out of other. SAT gives the minimum for convex
    /// pairs and a conservative separating translation for a concave outline.
    pub fn overlap(&self, other: &Self) -> Vec2 {
        if !self.hits(other) {
            return Vec2::ZERO;
        }
        if let (
            Self::Circle {
                center: a,
                radius: r,
            },
            Self::Circle {
                center: b,
                radius: s,
            },
        ) = (self, other)
        {
            let axis = *a - *b;
            return (axis.try_normalize().unwrap_or(DVec2::X) * (r + s - axis.length())).as_vec2();
        }
        let mut mtv = DVec2::splat(f64::INFINITY);
        for (p, q) in [(self, other), (other, self)] {
            for (a, b) in edges(p.vertices()) {
                let mut consider = |n: DVec2| {
                    let Some(n) = n.try_normalize() else { return };
                    let (lo, hi) = self.project(n);
                    let (min, max) = other.project(n);
                    // Test both escape distances, including full containment.
                    let depth = if hi - min < max - lo {
                        min - hi
                    } else {
                        max - lo
                    };
                    if depth * depth < mtv.length_squared() {
                        mtv = n * depth
                    }
                };
                consider((b - a).perp());
                if let Self::Circle { center, .. } = q {
                    consider(a - *center)
                }
            }
        }
        mtv.as_vec2()
    }
    pub fn raycast(&self, ray: Ray) -> Option<Hit> {
        let o = ray.origin;
        let d = ray.direction;
        if let Self::Circle { center, radius } = self {
            let rel = *center - o;
            if rel.length_squared() <= radius * radius {
                return ray.hit(0., -d);
            }
            let perpendicular = rel.perp_dot(d);
            let delta = radius * radius - perpendicular * perpendicular;
            if delta < 0. {
                return None;
            }
            let t = rel.dot(d) - delta.sqrt();
            return ray.hit(t, (d * t - rel).normalize_or(-d));
        }
        let ps = self.vertices();
        if contains(ps, o) {
            return ray.hit(0., -d);
        }
        let mut best = None;
        let mut nearest = ray.max_distance;
        for (a, b) in edges(ps) {
            let e = b - a;
            let det = d.perp_dot(e);
            if det == 0. {
                continue;
            }
            let t = (a - o).perp_dot(e) / det;
            let u = (a - o).perp_dot(d) / det;
            if (0.0..=nearest).contains(&t) && (0.0..=1.0).contains(&u) {
                let n = e.perp().normalize();
                nearest = t;
                best = ray.hit(t, if n.dot(d) > 0. { -n } else { n });
            }
        }
        best
    }
}

type Cell = (i32, i32);
/// Each shape belongs to every occupied cell. IDs are user keys, not handles.
/// Candidate IDs are sorted, giving stable hit order and deterministic ray ties.
pub struct SpatialGrid {
    cells: HashMap<Cell, BTreeSet<i64>>,
    shapes: HashMap<i64, Shape>,
    size: f64,
}
impl SpatialGrid {
    pub fn new(size: f32) -> Result<Self, String> {
        if !size.is_finite() || size <= 0. {
            return Err("grid cell size must be positive and finite".into());
        }
        Ok(Self {
            cells: HashMap::new(),
            shapes: HashMap::new(),
            size: size as f64,
        })
    }
    fn cells(&self, shape: &Shape) -> Result<impl Iterator<Item = Cell> + use<>, String> {
        let (min, max) = shape.bounds();
        let a = (min / self.size).floor();
        let b = (max / self.size).floor();
        if a.min_element() < i32::MIN as f64
            || b.max_element() > i32::MAX as f64
            || (b.x - a.x + 1.) * (b.y - a.y + 1.) > 1_000_000.
        {
            return Err("shape spans too many grid cells".into());
        }
        Ok((a.x as i32..=b.x as i32)
            .flat_map(move |x| (a.y as i32..=b.y as i32).map(move |y| (x, y))))
    }
    pub fn remove(&mut self, id: i64) -> bool {
        let Some(shape) = self.shapes.remove(&id) else {
            return false;
        };
        for cell in self.cells(&shape).expect("bounds checked on insert") {
            if let Some(ids) = self.cells.get_mut(&cell) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.cells.remove(&cell);
                }
            }
        }
        true
    }
    pub fn insert(&mut self, id: i64, shape: Shape) -> Result<(), String> {
        let cells = self.cells(&shape)?;
        self.remove(id);
        for cell in cells {
            self.cells.entry(cell).or_default().insert(id);
        }
        self.shapes.insert(id, shape);
        Ok(())
    }
    pub fn query(&self, shape: &Shape) -> Vec<i64> {
        let ids = match self.cells(shape) {
            Ok(cells) => cells
                .filter_map(|c| self.cells.get(&c))
                .flatten()
                .copied()
                .collect::<BTreeSet<_>>(),
            Err(_) => self.shapes.keys().copied().collect(),
        };
        ids.into_iter()
            .filter(|id| self.shapes[id].hits(shape))
            .collect()
    }
    pub fn raycast(&self, ray: Ray) -> Option<Hit> {
        let mut best = None;
        let check = |id: i64, best: &mut Option<Hit>| {
            if let Some(hit) = self.shapes[&id].raycast(ray) {
                if best
                    .as_ref()
                    .is_none_or(|b: &Hit| (hit.distance, id) < (b.distance, b.id))
                {
                    *best = Some(Hit { id, ..hit });
                }
            }
        };
        let a = ray.origin / self.size;
        let b = a + ray.direction * (ray.max_distance / self.size);
        if a.abs().max(b.abs()).max_element() > i32::MAX as f64 - 2. {
            for &id in self.shapes.keys() {
                check(id, &mut best)
            }
            return best;
        }
        let d = ray.direction;
        let mut cell = a.floor().as_ivec2();
        let goal = b.floor().as_ivec2();
        let step = d.signum().as_ivec2();
        let dt = self.size / d.abs();
        let next = |p: f64, v: f64| {
            if v == 0. {
                f64::INFINITY
            } else {
                (p.floor() + (v > 0.) as u8 as f64 - p) * self.size / v
            }
        };
        let (mut tx, mut ty) = (next(a.x, d.x), next(a.y, d.y));
        let mut seen = BTreeSet::new();
        // Start even long rays in the grid to exploit nearby hits. If the ray
        // crosses too much empty space, finish with the remaining shapes.
        let mut budget = self.shapes.len().max(32);
        loop {
            if let Some(ids) = self.cells.get(&(cell.x, cell.y)) {
                for &id in ids {
                    if seen.insert(id) {
                        check(id, &mut best)
                    }
                }
            }
            // Strict inequality keeps all candidates tied at a cell boundary.
            if cell == goal || best.is_some_and(|h| h.distance < tx.min(ty) as f32) {
                break;
            }
            if budget == 0 {
                for &id in self.shapes.keys() {
                    if !seen.contains(&id) {
                        check(id, &mut best)
                    }
                }
                break;
            }
            budget -= 1;
            // At an exact corner the ray may touch a shape in either side
            // cell. The next iteration visits the X-side cell.
            if tx == ty && cell.x != goal.x && cell.y != goal.y {
                if let Some(ids) = self.cells.get(&(cell.x, cell.y + step.y)) {
                    for &id in ids {
                        if seen.insert(id) {
                            check(id, &mut best)
                        }
                    }
                }
            }
            if cell.y == goal.y || (tx <= ty && cell.x != goal.x) {
                cell.x += step.x;
                tx += dt.x
            } else {
                cell.y += step.y;
                ty += dt.y
            }
        }
        best
    }
}
