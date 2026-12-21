use super::{Mesh, Part, Vertex};
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

const SIDES: usize = 32;
const RINGS: usize = 16;

impl Part {
    fn plain() -> Self {
        Self {
            vertices: vec![],
            indices: vec![],
            color: [1.; 4],
            texture: None,
        }
    }

    // Independent corners keep UV seams and hard edges on adjacent faces.
    fn face(&mut self, center: Vec3, normal: Vec3, right: Vec3) {
        let up = normal.cross(right);
        let base = self.vertices.len() as u32;
        for uv in [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE] {
            let p = center + right * (uv.x - 0.5) + up * (0.5 - uv.y);
            self.vertices.push(Vertex::new(p, normal, uv));
        }
        self.indices.extend([0, 2, 1, 1, 2, 3].map(|i| base + i));
    }

    fn ring(&mut self, radius: f32, height: f32, v: f32, sphere: bool) {
        for i in 0..=SIDES {
            let direction = radial(i);
            let p = direction * radius + Vec3::Y * height;
            let normal = if sphere { p * 2. } else { direction };
            self.vertices.push(Vertex::new(
                p,
                normal,
                Vec2::new(i as f32 / SIDES as f32, v),
            ));
        }
    }

    // Connect two horizontal rings. Each pole needs just one triangle per slice.
    fn connect(&mut self, row: usize, top_pole: bool, bottom_pole: bool) {
        for i in 0..SIDES {
            let a = (row * (SIDES + 1) + i) as u32;
            let b = a + (SIDES + 1) as u32;
            if !top_pole {
                self.indices.extend([a, a + 1, b]);
            }
            if !bottom_pole {
                self.indices.extend([b, a + 1, b + 1]);
            }
        }
    }
}

fn radial(i: usize) -> Vec3 {
    // Close the seam exactly while keeping separate UVs for 0 and 1.
    let (sin, cos) = (TAU * ((i % SIDES) as f32 / SIDES as f32)).sin_cos();
    Vec3::new(cos, 0., sin)
}

impl Mesh {
    fn single(part: Part) -> Self {
        Self { parts: vec![part] }
    }

    pub fn cube() -> Self {
        let mut part = Part::plain();
        for (n, right) in [
            (Vec3::Z, Vec3::X),
            (Vec3::NEG_Z, Vec3::NEG_X),
            (Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_X, Vec3::Z),
            (Vec3::Y, Vec3::X),
            (Vec3::NEG_Y, Vec3::X),
        ] {
            part.face(n * 0.5, n, right)
        }
        Self::single(part)
    }
    pub fn plane() -> Self {
        let mut part = Part::plain();
        part.face(Vec3::ZERO, Vec3::Y, Vec3::X);
        Self::single(part)
    }
    pub fn sphere() -> Self {
        let mut part = Part::plain();
        for j in 0..=RINGS {
            let v = j as f32 / RINGS as f32;
            let (r, y) = if j == RINGS {
                (0., -1.)
            } else {
                (PI * v).sin_cos()
            };
            part.ring(r * 0.5, y * 0.5, v, true);
            if j > 0 {
                part.connect(j - 1, j == 1, j == RINGS)
            }
        }
        Self::single(part)
    }
    pub fn cylinder() -> Self {
        let mut part = Part::plain();
        part.ring(0.5, 0.5, 0., false);
        part.ring(0.5, -0.5, 1., false);
        part.connect(0, false, false);
        for y in [1., -1.] {
            let normal = Vec3::Y * y;
            let center = normal * 0.5;
            let base = part.vertices.len() as u32;
            part.vertices
                .push(Vertex::new(center, normal, Vec2::splat(0.5)));
            for i in 0..SIDES {
                let d = radial(i) * 0.5;
                let uv = Vec2::new(0.5 + d.x, 0.5 + d.z * y);
                part.vertices.push(Vertex::new(center + d, normal, uv));
                let a = base + 1 + i as u32;
                let b = base + 1 + ((i + 1) % SIDES) as u32;
                part.indices
                    .extend(if y > 0. { [base, b, a] } else { [base, a, b] });
            }
        }
        Self::single(part)
    }
}
