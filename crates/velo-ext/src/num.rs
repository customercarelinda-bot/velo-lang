//! Immutable, contiguous row-major arrays. Reshaping only replaces the shape.
//! Width is a property of the storage, independent of Velo's scalar Float ABI.
use std::{borrow::Cow, sync::Arc};

mod kernels;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone)]
enum Storage {
    F32(Arc<Vec<f32>>),
    F64(Arc<Vec<f64>>),
}

#[derive(Debug, Clone)]
pub struct NDArray {
    shape: Vec<usize>,
    data: Storage,
}

#[derive(Clone, Copy, Debug)]
pub enum Binary {
    Add,
    Sub,
    Mul,
    Div,
}

fn product(shape: &[usize]) -> Result<usize> {
    // Also bound the strides of empty arrays, whose overall size is zero.
    let size = shape
        .iter()
        .try_fold(1usize, |n, &d| n.checked_mul(d.max(1)))
        .filter(|&n| n <= isize::MAX as usize / 8)
        .ok_or("std.num: shape overflow")?;
    Ok(if shape.contains(&0) { 0 } else { size })
}

fn dimensions(dims: &[i64], len: Option<usize>) -> Result<Vec<usize>> {
    if dims.len() > 64 {
        return Err("std.num: maximum rank is 64".into());
    }
    let mut infer = None;
    let mut shape = Vec::with_capacity(dims.len());
    for (i, &d) in dims.iter().enumerate() {
        if d == -1 && len.is_some() && infer.is_none() {
            infer = Some(i);
            shape.push(1);
        } else {
            shape.push(usize::try_from(d).map_err(|_| format!("std.num: invalid dimension {d}"))?);
        }
    }
    let size = product(&shape)?;
    if let Some(n) = len {
        if let Some(axis) = infer.filter(|_| size != 0 && n % size == 0) {
            shape[axis] = n / size;
        } else if infer.is_some() || n != size {
            return Err(format!("std.num: cannot reshape {n} elements to {dims:?}"));
        }
    }
    Ok(shape)
}

fn reserve<T>(n: usize) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| format!("std.num: cannot allocate {n} elements"))?;
    Ok(out)
}

impl NDArray {
    fn generate(shape: Vec<usize>, single: bool, f: impl Fn(usize) -> f64) -> Result<Self> {
        let n = product(&shape)?;
        let data = if single {
            let mut v = reserve(n)?;
            v.extend((0..n).map(|i| f(i) as f32));
            Storage::F32(Arc::new(v))
        } else {
            let mut v = reserve(n)?;
            v.extend((0..n).map(f));
            Storage::F64(Arc::new(v))
        };
        Ok(Self { shape, data })
    }

    pub fn filled(shape: &[i64], value: f64, single: bool) -> Result<Self> {
        Self::generate(dimensions(shape, None)?, single, |_| value)
    }

    pub fn from_fn(n: usize, single: bool, f: impl Fn(usize) -> f64) -> Result<Self> {
        Self::generate(vec![n], single, f)
    }

    pub fn arange(start: f64, stop: f64, step: f64, single: bool) -> Result<Self> {
        if !start.is_finite() || !stop.is_finite() || !step.is_finite() || step == 0.0 {
            return Err("std.num: arange requires finite arguments and nonzero step".into());
        }
        let n = ((stop - start) / step).ceil() as usize;
        Self::from_fn(n, single, |i| start + step * i as f64)
    }

    pub fn linspace(start: f64, stop: f64, count: i64, single: bool) -> Result<Self> {
        let n = usize::try_from(count).map_err(|_| "std.num: invalid sample count")?;
        Self::from_fn(n, single, |i| {
            if i == 0 {
                return start;
            }
            if i == n - 1 {
                return stop;
            }
            let fraction = i as f64 / (n - 1) as f64;
            if start.is_sign_negative() == stop.is_sign_negative() {
                start + (stop - start) * fraction
            } else {
                start * (1.0 - fraction) + stop * fraction
            }
        })
    }

    pub fn shape(&self) -> &[usize] {
        &self.shape
    }

    pub fn len(&self) -> usize {
        match &self.data {
            Storage::F32(x) => x.len(),
            Storage::F64(x) => x.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn single(&self) -> bool {
        matches!(self.data, Storage::F32(_))
    }

    pub fn reshape(&self, dims: &[i64]) -> Result<Self> {
        Ok(Self {
            shape: dimensions(dims, Some(self.len()))?,
            data: self.data.clone(),
        })
    }

    pub fn cast(&self, single: bool) -> Result<Self> {
        if self.single() == single {
            return Ok(self.clone());
        }
        Self::generate(self.shape.clone(), single, |i| self.value(i))
    }

    #[inline]
    fn value(&self, i: usize) -> f64 {
        match &self.data {
            Storage::F32(x) => x[i] as f64,
            Storage::F64(x) => x[i],
        }
    }

    pub fn values(&self) -> impl ExactSizeIterator<Item = f64> + '_ {
        (0..self.len()).map(|i| self.value(i))
    }

    pub fn get(&self, index: i64) -> Result<f64> {
        let i = locate(index, self.len())?;
        Ok(self.value(i))
    }

    pub fn at(&self, indices: &[i64]) -> Result<f64> {
        if indices.len() != self.shape.len() {
            return Err("std.num: index rank mismatch".into());
        }
        let mut offset = 0;
        for (&i, &d) in indices.iter().zip(&self.shape) {
            offset = offset * d + locate(i, d)?;
        }
        Ok(self.value(offset))
    }

    /// Two independent SIMD accumulators. Finish the reduction using std.simd
    /// in Velo so only eight or sixteen scalar words cross the ABI.
    pub fn partial_sums(&self) -> Vec<f64> {
        match &self.data {
            Storage::F32(x) => kernels::single::partials(x),
            Storage::F64(x) => kernels::double::partials(x),
        }
    }

    /// NumPy's flat argmax selects the first maximum, including the first NaN.
    pub fn extreme(&self, maximum: bool) -> Result<(usize, f64)> {
        let mut values = self.values().enumerate();
        let mut best = values.next().ok_or("std.num: empty reduction")?;
        for (i, v) in values {
            if best.1.is_nan() {
                break;
            }
            if v.is_nan() || if maximum { v > best.1 } else { v < best.1 } {
                best = (i, v);
            }
        }
        Ok(best)
    }

    fn double(&self) -> Result<Cow<'_, [f64]>> {
        match &self.data {
            Storage::F64(v) => Ok(Cow::Borrowed(v)),
            Storage::F32(_) => {
                let mut out = reserve(self.len())?;
                out.extend(self.values());
                Ok(Cow::Owned(out))
            }
        }
    }

    pub fn binary(&self, rhs: &Self, op: Binary) -> Result<Self> {
        let plan = kernels::Broadcast::new(&self.shape, &rhs.shape)?;
        let data = match (&self.data, &rhs.data) {
            (Storage::F32(x), Storage::F32(y)) => {
                Storage::F32(Arc::new(kernels::single::binary(x, y, &plan, op)?))
            }
            _ => Storage::F64(Arc::new(kernels::double::binary(
                &self.double()?,
                &rhs.double()?,
                &plan,
                op,
            )?)),
        };
        Ok(Self {
            shape: plan.shape,
            data,
        })
    }

    pub fn matmul(&self, rhs: &Self) -> Result<Self> {
        let plan = kernels::Matrix::new(&self.shape, &rhs.shape)?;
        let data = match (&self.data, &rhs.data) {
            (Storage::F32(x), Storage::F32(y)) => {
                Storage::F32(Arc::new(kernels::single::matmul(x, y, &plan)?))
            }
            _ => Storage::F64(Arc::new(kernels::double::matmul(
                &self.double()?,
                &rhs.double()?,
                &plan,
            )?)),
        };
        Ok(Self {
            shape: plan.shape,
            data,
        })
    }
}

fn locate(index: i64, n: usize) -> Result<usize> {
    let i = if index < 0 { index + n as i64 } else { index };
    usize::try_from(i)
        .ok()
        .filter(|&i| i < n)
        .ok_or_else(|| format!("std.num: index {index} out of bounds for size {n}"))
}
