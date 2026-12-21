//! Pattern-defeating quicksort for ABI scalar words. The comparator is
//! specialized once at the ABI boundary. User comparators and reference
//! values stay on the stable path.
use std::cmp::Ordering;

const SMALL: usize = 20;

#[inline]
fn partition(xs: &mut [i64], pivot: i64, before: impl Fn(i64, i64) -> bool) -> usize {
    let Some(&first) = xs.first() else {
        return 0;
    };
    // The element at i-1 is a hole. Slide the boundary into the hole,
    // then fill the boundary unconditionally. No data-dependent branch
    // controls the movement. Scalar words have no ownership to transfer.
    let mut boundary = 0;
    let ptr = xs.as_mut_ptr();
    // SAFETY: boundary starts at zero and advances by at most one each
    // iteration, hence boundary <= i - 1. The last pair of stores uses
    // boundary <= len - 1. All reads and writes target initialized words
    // and can alias when the hole coincides with the boundary.
    unsafe {
        for i in 1..xs.len() {
            let x = *ptr.add(i);
            *ptr.add(i - 1) = *ptr.add(boundary);
            *ptr.add(boundary) = x;
            boundary += usize::from(before(x, pivot));
        }
        *ptr.add(xs.len() - 1) = *ptr.add(boundary);
        *ptr.add(boundary) = first;
    }
    boundary + usize::from(before(first, pivot))
}

#[inline]
fn choose(xs: &[i64], less: impl Fn(i64, i64) -> bool) -> usize {
    let median = |a: usize, b: usize, c: usize| {
        let (a, b) = if less(xs[b], xs[a]) { (b, a) } else { (a, b) };
        if less(xs[c], xs[b]) {
            if less(xs[c], xs[a]) { a } else { c }
        } else {
            b
        }
    };
    let n = xs.len();
    if n < 96 {
        return median(0, n / 2, n - 1);
    }
    let d = n / 8;
    median(
        median(0, d, 2 * d),
        median(3 * d, 4 * d, 5 * d),
        median(6 * d, 7 * d, n - 1),
    )
}

#[cold]
fn scatter(xs: &mut [i64]) {
    // Perturb future pivot candidates on the large side of a bad split.
    let n = xs.len();
    let mut x = n as u64;
    for i in [0, n / 2, n - 1] {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        xs.swap(i, x as usize % n);
    }
}

fn quick(
    mut xs: &mut [i64],
    mut lower: Option<i64>,
    mut budget: u32,
    less: impl Copy + Fn(i64, i64) -> bool,
) {
    while xs.len() > SMALL {
        if budget == 0 {
            // Rust's in-place unstable sort guarantees O(n log n) worst
            // case, including hostile inputs that defeat our sample pattern.
            xs.sort_unstable_by(|&a, &b| {
                if less(a, b) {
                    Ordering::Less
                } else if less(b, a) {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                }
            });
            return;
        }
        let n = xs.len();
        let i = choose(xs, less);
        let pivot = xs[i];
        if lower == Some(pivot) {
            // This entire child is >= lower, so discard all equal keys.
            let equal = partition(xs, pivot, |a, b| !less(b, a));
            xs = &mut xs[equal..];
            continue;
        }
        xs.swap(i, 0);
        let middle = partition(&mut xs[1..], pivot, less);
        xs.swap(0, middle);
        let (left, rest) = xs.split_at_mut(middle);
        let right = &mut rest[1..];
        if left.len().min(right.len()) < n / 8 {
            budget -= 1;
            scatter(if left.len() > right.len() {
                left
            } else {
                right
            });
        }
        // Recurse into the smaller side only, bounding native stack depth.
        if left.len() < right.len() {
            quick(left, lower, budget, less);
            lower = Some(pivot);
            xs = right;
        } else {
            quick(right, Some(pivot), budget, less);
            xs = left;
        }
    }
    for i in 1..xs.len() {
        let x = xs[i];
        let mut j = i;
        while j > 0 && less(x, xs[j - 1]) {
            xs[j] = xs[j - 1];
            j -= 1;
        }
        xs[j] = x;
    }
}

pub(crate) fn sort(xs: &mut [i64], less: impl Copy + Fn(i64, i64) -> bool) {
    if xs.len() < 2 || xs.windows(2).all(|w| !less(w[1], w[0])) {
        return;
    }
    if xs.windows(2).all(|w| !less(w[0], w[1])) {
        xs.reverse();
        return;
    }
    quick(xs, None, xs.len().ilog2(), less);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scalar_partitions_match_reference_for_short_and_adversarial_inputs() {
        let mut state = 31_u64;
        for n in (0..=256).chain([513, 4095, 131072]) {
            let mut values: Vec<i64> = (0..n)
                .map(|_| {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                    state as i64
                })
                .collect();
            let mut expected = values.clone();
            expected.sort_unstable();
            sort(&mut values, |a, b| a < b);
            assert_eq!(values, expected);
            values.reverse();
            sort(&mut values, |a, b| a < b);
            assert_eq!(values, expected);
        }
        let patterns: [fn(i64) -> i64; 5] = [
            |i| i % 2,
            |i| i % 97,
            |i| i.min(100000 - i),
            |i| i / 15,
            |_| 42,
        ];
        for key in patterns {
            let mut values: Vec<_> = (0..100000).map(key).collect();
            let mut expected = values.clone();
            expected.sort_unstable();
            sort(&mut values, |a, b| a < b);
            assert_eq!(values, expected);
        }
    }
    #[test]
    fn unsigned_and_float_sort_preserve_each_bit_pattern() {
        let input = [
            0,
            i64::MIN,
            -1,
            1,
            42,
            f64::NAN.to_bits() as i64,
            f64::INFINITY.to_bits() as i64,
        ]
        .repeat(100);
        let mut a = input.clone();
        let mut b = input.clone();
        sort(&mut a, |a, b| (a as u64) < b as u64);
        b.sort_unstable_by_key(|&x| x as u64);
        assert_eq!(a, b);
        let fp = |v: i64| f64::from_bits(v as u64);
        sort(&mut a, |a, b| fp(a).total_cmp(&fp(b)).is_lt());
        b.sort_unstable_by(|&a, &b| fp(a).total_cmp(&fp(b)));
        assert_eq!(a, b);
    }
}
