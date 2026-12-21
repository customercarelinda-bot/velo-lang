//! NumBuffer owns immutable packed storage. Ordinary Velo Vec values use
//! 64-bit scalar slots, so conversions happen only at explicit boundaries.
use super::*;
use velo_ext::num::{Binary, NDArray};

type Word = Result<i64, RtError>;

fn buffer<'a>(handle: i64) -> Result<&'a NDArray, RtError> {
    get::<NDArray>(handle)
}

fn array(value: Result<NDArray, String>) -> Word {
    owned(value.map_err(invalid)?)
}

fn float(word: i64) -> f64 {
    f64::from_bits(word as u64)
}

fn bits(value: f64) -> i64 {
    value.to_bits() as i64
}

fn float_vec(values: impl ExactSizeIterator<Item = f64>) -> Word {
    let mut out = Words {
        data: VeloVec::with_capacity(values.len()).into(),
        refs: false,
    };
    for v in values {
        out.data.try_push(bits(v))?;
    }
    owned(out)
}

std_exports! {
    fn velo_std_num_float(n) { Ok(bits(n as f64)) }
    fn velo_std_num_fill(shape, value, single) {
        array(NDArray::filled(items(shape)?, float(value), single != 0))
    }
    fn velo_std_num_scalar(value, single) {
        array(NDArray::filled(&[], float(value), single != 0))
    }
    fn velo_std_num_array(values, single, kind) {
        let v = items(values)?;
        let convert: fn(i64) -> f64 = match kind {
            0 => |v| v as f64,
            1 => |v| v as u64 as f64,
            2 => float,
            _ => return Err(invalid("std.num: array requires Int, UInt or Float elements")),
        };
        array(NDArray::from_fn(v.len(), single != 0, |i| convert(v[i])))
    }
    fn velo_std_num_arange(start, stop, step, single) {
        array(NDArray::arange(float(start), float(stop), float(step), single != 0))
    }
    fn velo_std_num_linspace(start, stop, count, single) {
        array(NDArray::linspace(float(start), float(stop), count, single != 0))
    }
    fn velo_std_num_reshape(id, shape) {
        array(buffer(id)?.reshape(items(shape)?))
    }
    fn velo_std_num_cast(id, single) { array(buffer(id)?.cast(single != 0)) }
    fn velo_std_num_single(id) { Ok(i64::from(buffer(id)?.single())) }
    fn velo_std_num_shape(id) {
        words(buffer(id)?.shape().iter().map(|&d| d as i64).collect(), false)
    }
    fn velo_std_num_len(id) { Ok(buffer(id)?.len() as i64) }
    fn velo_std_num_at(id, indices) {
        Ok(bits(buffer(id)?.at(items(indices)?).map_err(invalid)?))
    }
    fn velo_std_num_get(id, index) { Ok(bits(buffer(id)?.get(index).map_err(invalid)?)) }
    fn velo_std_num_vec(id) { float_vec(buffer(id)?.values()) }
    fn velo_std_num_add(a, b) { array(buffer(a)?.binary(buffer(b)?, Binary::Add)) }
    fn velo_std_num_sub(a, b) { array(buffer(a)?.binary(buffer(b)?, Binary::Sub)) }
    fn velo_std_num_mul(a, b) { array(buffer(a)?.binary(buffer(b)?, Binary::Mul)) }
    fn velo_std_num_div(a, b) { array(buffer(a)?.binary(buffer(b)?, Binary::Div)) }
    fn velo_std_num_matmul(a, b) { array(buffer(a)?.matmul(buffer(b)?)) }
    fn velo_std_num_partials(id) { float_vec(buffer(id)?.partial_sums().into_iter()) }
    fn velo_std_num_extreme(id, maximum) {
        Ok(bits(buffer(id)?.extreme(maximum != 0).map_err(invalid)?.1))
    }
    fn velo_std_num_argmax(id) {
        Ok(buffer(id)?.extreme(true).map_err(invalid)?.0 as i64)
    }
}
