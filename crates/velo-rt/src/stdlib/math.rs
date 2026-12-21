use super::*;
use std::sync::Mutex;
fn real(x: i64) -> f64 {
    f64::from_bits(x as u64)
}
fn bits(x: f64) -> i64 {
    x.to_bits() as i64
}
fn shift(n: i64) -> Result<u32, RtError> {
    if (0..64).contains(&n) {
        Ok(n as u32)
    } else {
        Err(invalid("shift count must be in 0..64"))
    }
}

pub(super) struct Xoshiro([u64; 4]);
impl Xoshiro {
    // SplitMix64 fills all 256 state bits, including for the seed zero.
    pub(super) fn seed(mut s: u64) -> Self {
        Self(std::array::from_fn(|_| {
            s = s.wrapping_add(0x9e3779b97f4a7c15);
            let z = (s ^ (s >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            z ^ (z >> 31)
        }))
    }
    pub(super) fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let value = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        value
    }
}
fn sample(h: i64) -> Result<u64, RtError> {
    Ok(get::<Mutex<Xoshiro>>(h)?
        .lock()
        .map_err(|_| invalid("random generator lock poisoned"))?
        .next())
}
std_exports! {
    fn velo_std_rand_int(low,high) {
        if low > high { return Err(invalid("rand_int: low > high")); }
        Ok(fastrand::i64(low..=high))
    }
    fn velo_std_rand_float(low,high) {
        let (a,b) = (real(low),real(high));
        if !a.is_finite() || !b.is_finite() || a > b {
            return Err(invalid("rand_float: expected finite, ordered bounds"));
        }
        if a == b { return Ok(low); }
        let t = fastrand::f64();
        Ok(bits((a * (1.0 - t) + b * t).clamp(a, b.next_down())))
    }
    fn velo_std_math_sin(x){Ok(bits(real(x).sin()))}
    fn velo_std_math_cos(x){Ok(bits(real(x).cos()))}
    fn velo_std_math_tan(x){Ok(bits(real(x).tan()))}
    fn velo_std_math_asin(x){Ok(bits(real(x).asin()))}
    fn velo_std_math_acos(x){Ok(bits(real(x).acos()))}
    fn velo_std_math_atan(x){Ok(bits(real(x).atan()))}
    fn velo_std_math_ln(x){Ok(bits(real(x).ln()))}
    fn velo_std_math_log2(x){Ok(bits(real(x).log2()))}
    fn velo_std_math_log10(x){Ok(bits(real(x).log10()))}
    fn velo_std_math_exp(x){Ok(bits(real(x).exp()))}
    fn velo_std_math_sqrt(x){Ok(bits(real(x).sqrt()))}
    fn velo_std_math_cbrt(x){Ok(bits(real(x).cbrt()))}
    fn velo_std_math_floor(x){Ok(bits(real(x).floor()))}
    fn velo_std_math_ceil(x){Ok(bits(real(x).ceil()))}
    fn velo_std_math_round(x){Ok(bits(real(x).round()))}
    fn velo_std_math_abs(x){Ok(bits(real(x).abs()))}
    fn velo_std_math_pow(x,y){Ok(bits(real(x).powf(real(y))))}
    fn velo_std_math_atan2(y,x){Ok(bits(real(y).atan2(real(x))))}
    fn velo_std_math_hypot(x,y){Ok(bits(real(x).hypot(real(y))))}
    fn velo_std_mul_mod(a,b,m){Ok((i128::from(a)*i128::from(b)%i128::from(m)) as i64)}
    fn velo_std_bit_and(x,y){Ok(x&y)}
    fn velo_std_bit_or(x,y){Ok(x|y)}
    fn velo_std_bit_xor(x,y){Ok(x^y)}
    fn velo_std_bit_not(x){Ok(!x)}
    fn velo_std_shl(x,n){Ok(x<<shift(n)?)}
    fn velo_std_shr(x,n){Ok(x>>shift(n)?)}
    fn velo_std_popcount(x){Ok(x.count_ones().into())}
    fn velo_std_clz(x){Ok(x.leading_zeros().into())}
    fn velo_std_ctz(x){Ok(x.trailing_zeros().into())}
    fn velo_std_xoshiro_seed(x){owned(Mutex::new(Xoshiro::seed(x as u64)))}
    fn velo_std_xoshiro_next(h){Ok(sample(h)? as i64)}
    fn velo_std_xoshiro_float(h){Ok(bits((sample(h)?>>11) as f64 / 9007199254740992.0))}
    fn velo_std_xoshiro_range(h,low,high){
        if low>=high{return Err(invalid("empty random range"));}
        let size=high.wrapping_sub(low) as u64;
        let threshold=size.wrapping_neg()%size;
        loop{
            let n=sample(h)?;
            if n>=threshold{break Ok(low.wrapping_add((n%size) as i64));}
        }
    }
}

#[test]
fn xoshiro256_plus_plus_known_state() {
    let mut rng = Xoshiro([1, 2, 3, 4]);
    assert_eq!(rng.next(), 41943041);
    assert_eq!(rng.next(), 58720359);
}
