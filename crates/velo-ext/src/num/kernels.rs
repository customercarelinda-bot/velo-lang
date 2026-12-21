//! Broadcast strides are zero along repeated dimensions. Walk contiguous
//! innermost runs without materialising either expanded input.
use super::{Binary, Result, product, reserve};

pub(super) struct Broadcast {
    pub shape: Vec<usize>,
    strides: Vec<(usize, usize)>,
    len: usize,
}

impl Broadcast {
    pub fn new(a: &[usize], b: &[usize]) -> Result<Self> {
        let rank = a.len().max(b.len());
        let mut shape = vec![1; rank];
        let mut strides = vec![(0, 0); rank];
        let (mut x, mut y) = (1, 1);
        let mut left = a.iter().rev().copied();
        let mut right = b.iter().rev().copied();
        for i in (0..rank).rev() {
            let l = left.next().unwrap_or(1);
            let r = right.next().unwrap_or(1);
            shape[i] = match (l, r) {
                (1, _) => r,
                (_, 1) => l,
                _ if l == r => l,
                _ => return Err(format!("std.num: cannot broadcast {a:?} and {b:?}")),
            };
            strides[i] = (if l == 1 { 0 } else { x }, if r == 1 { 0 } else { y });
            x *= l;
            y *= r;
        }
        let len = product(&shape)?;
        Ok(Self {
            shape,
            strides,
            len,
        })
    }

    fn offsets(&self, mut index: usize, axes: usize) -> (usize, usize) {
        let (mut x, mut y) = (0, 0);
        for i in (0..axes).rev() {
            let coord = index % self.shape[i];
            index /= self.shape[i];
            x += coord * self.strides[i].0;
            y += coord * self.strides[i].1;
        }
        (x, y)
    }
}

pub(super) struct Matrix {
    pub shape: Vec<usize>,
    batch: Broadcast,
    rows: usize,
    cols: usize,
    inner: usize,
}

impl Matrix {
    pub fn new(a: &[usize], b: &[usize]) -> Result<Self> {
        // Promote a left vector to a row, a right vector to a column.
        // The synthetic dimensions are omitted from the result.
        let (&inner, prefix) = a.split_last().ok_or("std.num: matmul requires rank >= 1")?;
        let (rows, left) = prefix
            .split_last()
            .map_or((1, &[][..]), |(&m, batch)| (m, batch));
        let (right, k, cols) = match b {
            [k] => (&[][..], *k, 1),
            [batch @ .., k, n] => (batch, *k, *n),
            [] => return Err("std.num: matmul requires rank >= 1".into()),
        };
        if inner != k {
            return Err(format!(
                "std.num: incompatible matmul shapes {a:?} and {b:?}"
            ));
        }
        let batch = Broadcast::new(left, right)?;
        let mut shape = batch.shape.clone();
        if a.len() > 1 {
            shape.push(rows);
        }
        if b.len() > 1 {
            shape.push(cols);
        }
        product(&shape)?;
        Ok(Self {
            shape,
            batch,
            rows,
            cols,
            inner,
        })
    }
}

macro_rules! apply {
    ($op:expr, $a:expr, $b:expr) => {
        match $op {
            Binary::Add => $a + $b,
            Binary::Sub => $a - $b,
            Binary::Mul => $a * $b,
            Binary::Div => $a / $b,
        }
    };
}

// Specialise both paths at compile time. No scalar conversions, heap
// allocations or reference count updates occur in a packed inner loop.
macro_rules! kernels {
    ($module:ident, $t:ty, $wide:ident, $width:literal) => {
        pub(super) mod $module {
            use super::*;
            use wide::$wide as Pack;
            const W: usize = $width;

            #[inline]
            fn load(x: &[$t]) -> Pack {
                Pack::new(x[..W].try_into().unwrap())
            }

            pub(in super::super) fn partials(x: &[$t]) -> Vec<f64> {
                let mut a = Pack::splat(0.0);
                let mut b = Pack::splat(0.0);
                let mut chunks = x.chunks_exact(2 * W);
                for row in &mut chunks {
                    a += load(row);
                    b += load(&row[W..]);
                }
                let mut tail = [0.0; 2 * W];
                let rest = chunks.remainder();
                tail[..rest.len()].copy_from_slice(rest);
                a += load(&tail);
                b += load(&tail[W..]);
                a.to_array()
                    .into_iter()
                    .chain(b.to_array())
                    .map(f64::from)
                    .collect()
            }

            #[inline]
            fn run(x: &[$t], y: &[$t], dst: &mut [$t], op: Binary) {
                let mut j = 0;
                while j + W <= dst.len() {
                    let a = if x.len() == 1 {
                        Pack::splat(x[0])
                    } else {
                        load(&x[j..])
                    };
                    let b = if y.len() == 1 {
                        Pack::splat(y[0])
                    } else {
                        load(&y[j..])
                    };
                    dst[j..j + W].copy_from_slice(&apply!(op, a, b).to_array());
                    j += W;
                }
                while j < dst.len() {
                    let a = x[if x.len() == 1 { 0 } else { j }];
                    let b = y[if y.len() == 1 { 0 } else { j }];
                    dst[j] = apply!(op, a, b);
                    j += 1;
                }
            }

            pub(in super::super) fn binary(
                x: &[$t],
                y: &[$t],
                plan: &Broadcast,
                op: Binary,
            ) -> Result<Vec<$t>> {
                let mut out = reserve(plan.len)?;
                out.resize(plan.len, 0.0);
                if out.is_empty() {
                    return Ok(out);
                }
                if (x.len() == 1 || x.len() == plan.len) && (y.len() == 1 || y.len() == plan.len) {
                    run(x, y, &mut out, op);
                } else {
                    let axis = plan.shape.len() - 1;
                    let width = plan.shape[axis];
                    let (dx, dy) = plan.strides[axis];
                    let nx = if dx == 0 { 1 } else { width };
                    let ny = if dy == 0 { 1 } else { width };
                    for (i, row) in out.chunks_exact_mut(width).enumerate() {
                        let (a, b) = plan.offsets(i, axis);
                        run(&x[a..a + nx], &y[b..b + ny], row, op);
                    }
                }
                Ok(out)
            }

            pub(in super::super) fn matmul(x: &[$t], y: &[$t], plan: &Matrix) -> Result<Vec<$t>> {
                let (m, k, n) = (plan.rows, plan.inner, plan.cols);
                let mut out = reserve(product(&plan.shape)?)?;
                out.resize(plan.batch.len * m * n, 0.0);
                if out.is_empty() || k == 0 {
                    return Ok(out);
                }
                for (batch, matrix) in out.chunks_exact_mut(m * n).enumerate() {
                    let (a, b) = plan.batch.offsets(batch, plan.batch.shape.len());
                    let left = &x[a * m * k..(a + 1) * m * k];
                    let right = &y[b * k * n..(b + 1) * k * n];
                    // i-k-j traversal streams contiguous rows on both sides.
                    for (row, dst) in left.chunks_exact(k).zip(matrix.chunks_exact_mut(n)) {
                        for (&v, src) in row.iter().zip(right.chunks_exact(n)) {
                            let scale = Pack::splat(v);
                            let mut j = 0;
                            while j + W <= n {
                                let z = scale * load(&src[j..]) + load(&dst[j..]);
                                dst[j..j + W].copy_from_slice(&z.to_array());
                                j += W;
                            }
                            while j < n {
                                dst[j] += v * src[j];
                                j += 1;
                            }
                        }
                    }
                }
                Ok(out)
            }
        }
    };
}

kernels!(single, f32, f32x8, 8);
kernels!(double, f64, f64x4, 4);
