//! Gradient noise on a square/cubic lattice and on skewed simplices.
use super::SeededRng;

struct Permutation([u8; 256]);

impl Permutation {
    fn new(seed: u64) -> Self {
        let mut rng = SeededRng::new(seed);
        let mut p = std::array::from_fn(|i| i as u8);
        for i in (1..p.len()).rev() {
            p.swap(i, rng.below(i as u64 + 1) as usize);
        }
        Self(p)
    }

    fn hash(&self, i: usize) -> usize {
        self.0[i & 255] as usize
    }

    fn dot2(&self, i: usize, j: usize, x: f64, y: f64) -> f64 {
        use std::f64::consts::FRAC_1_SQRT_2 as D;
        match self.hash(i + self.hash(j)) % 8 {
            0 => x,
            1 => -x,
            2 => y,
            3 => -y,
            4 => D * (x + y),
            5 => D * (x - y),
            6 => D * (y - x),
            _ => D * (-x - y),
        }
    }

    fn dot3(&self, i: usize, j: usize, k: usize, x: f64, y: f64, z: f64) -> f64 {
        // Twelve edge directions of the cube, each with two nonzero components.
        let h = self.hash(i + self.hash(j + self.hash(k))) % 12;
        let (a, b) = match h / 4 {
            0 => (x, y),
            1 => (y, z),
            _ => (z, x),
        };
        let u = if h & 1 == 0 { a } else { -a };
        let v = if h & 2 == 0 { b } else { -b };
        u + v
    }
}

fn lattice(x: f64) -> usize {
    ((x.floor() as i64) & 255) as usize
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (6.0 * t - 15.0) + 10.0)
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub struct PerlinNoise(Permutation);

impl PerlinNoise {
    pub fn new(seed: u64) -> Self {
        Self(Permutation::new(seed))
    }

    pub fn sample2d(&self, x: f64, y: f64) -> f64 {
        let (i, j) = (lattice(x), lattice(y));
        let (x, y) = (x - x.floor(), y - y.floor());
        let line = |b| {
            let dy = y - b as f64;
            mix(
                self.0.dot2(i, j + b, x, dy),
                self.0.dot2(i + 1, j + b, x - 1., dy),
                fade(x),
            )
        };
        mix(line(0), line(1), fade(y)) * std::f64::consts::SQRT_2
    }

    pub fn sample3d(&self, x: f64, y: f64, z: f64) -> f64 {
        let (i, j, k) = (lattice(x), lattice(y), lattice(z));
        let (x, y, z) = (x - x.floor(), y - y.floor(), z - z.floor());
        let plane = |c| {
            let dz = z - c as f64;
            let line = |b| {
                let dy = y - b as f64;
                mix(
                    self.0.dot3(i, j + b, k + c, x, dy, dz),
                    self.0.dot3(i + 1, j + b, k + c, x - 1., dy, dz),
                    fade(x),
                )
            };
            mix(line(0), line(1), fade(y))
        };
        mix(plane(0), plane(1), fade(z))
    }
}

pub struct SimplexNoise(Permutation);

impl SimplexNoise {
    pub fn new(seed: u64) -> Self {
        Self(Permutation::new(seed))
    }

    pub fn sample2d(&self, x: f64, y: f64) -> f64 {
        // Skew by (sqrt(3)-1)/2 to locate the lattice triangle, then
        // unskew each corner by (3-sqrt(3))/6 before measuring distances.
        const F: f64 = 0.3660254037844386;
        const G: f64 = 0.21132486540518713;
        let skew = (x + y) * F;
        let (u, v) = ((x + skew).floor(), (y + skew).floor());
        let unskew = (u + v) * G;
        let (x, y) = (x - u + unskew, y - v + unskew);
        let corner = |a: usize, b: usize| {
            let s = (a + b) as f64 * G;
            let dx = x - a as f64 + s;
            let dy = y - b as f64 + s;
            let t = (0.5 - dx * dx - dy * dy).max(0.);
            t * t * t * t * self.0.dot2(lattice(u) + a, lattice(v) + b, dx, dy)
        };
        let middle = if x > y { corner(1, 0) } else { corner(0, 1) };
        99.0 * (corner(0, 0) + middle + corner(1, 1))
    }

    pub fn sample3d(&self, x: f64, y: f64, z: f64) -> f64 {
        let skew = (x + y + z) / 3.;
        let (u, v, w) = ((x + skew).floor(), (y + skew).floor(), (z + skew).floor());
        let unskew = (u + v + w) / 6.;
        let (x, y, z) = (x - u + unskew, y - v + unskew, z - w + unskew);
        // Rank the axes with consistent tie breaking to pick a tetrahedron.
        let rx = usize::from(x >= y) + usize::from(x >= z);
        let ry = usize::from(y > x) + usize::from(y >= z);
        let rz = usize::from(z > x) + usize::from(z > y);
        let corner = |a: usize, b: usize, c: usize| {
            let s = (a + b + c) as f64 / 6.;
            let dx = x - a as f64 + s;
            let dy = y - b as f64 + s;
            let dz = z - c as f64 + s;
            let t = (0.5 - dx * dx - dy * dy - dz * dz).max(0.);
            t * t
                * t
                * t
                * self
                    .0
                    .dot3(lattice(u) + a, lattice(v) + b, lattice(w) + c, dx, dy, dz)
        };
        let step = |rank| {
            corner(
                usize::from(rx >= rank),
                usize::from(ry >= rank),
                usize::from(rz >= rank),
            )
        };
        76.0 * (corner(0, 0, 0) + step(2) + step(1) + corner(1, 1, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(seed: u64, x: f64, y: f64, z: f64) -> [f64; 4] {
        let p = PerlinNoise::new(seed);
        let s = SimplexNoise::new(seed);
        [
            p.sample2d(x, y),
            p.sample3d(x, y, z),
            s.sample2d(x, y),
            s.sample3d(x, y, z),
        ]
    }

    #[test]
    fn continuous_nonconstant_and_seeded() {
        let p = PerlinNoise::new(1);
        assert_eq!(p.sample2d(-2., 3.), 0.);
        assert_eq!(p.sample3d(4., 5., 6.), 0.);
        for n in 0..4 {
            let mut diff = 0.;
            for i in -30..30 {
                let x = i as f64 / 8.;
                let value = samples(2, x, x, 0.25)[n];
                assert_eq!(value, samples(2, x, x, 0.25)[n]);
                assert!((value - samples(2, x + 1e-7, x, 0.25)[n]).abs() < 1e-5);
                diff += (value - samples(3, x, x, 0.25)[n]).abs();
            }
            assert!(diff > 1.);
        }
        let a = samples(1, -0.3, 0.1, 0.4);
        let b = samples(1, -0.3, 0.1, 0.7);
        assert_ne!(a[1], b[1]);
        assert_ne!(a[3], b[3]);
    }
}
