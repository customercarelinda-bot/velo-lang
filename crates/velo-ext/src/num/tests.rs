use super::*;

#[test]
fn packed_width_reshape_and_indexing() {
    let a = NDArray::from_fn(6, true, |i| 16777216.0 + i as f64).unwrap();
    assert_eq!(a.get(1).unwrap(), 16777216.0);
    let b = a.reshape(&[-1, 3]).unwrap();
    let (Storage::F32(x), Storage::F32(y)) = (&a.data, &b.data) else {
        panic!()
    };
    assert!(Arc::ptr_eq(x, y));
    assert_eq!(b.shape(), [2, 3]);
    assert_eq!(b.at(&[-1, -2]), b.get(4));
    assert!(b.at(&[2, 1]).is_err());
    assert!(b.get(-7).is_err());
    assert!(b.at(&[1]).is_err());
    assert!(b.reshape(&[-1, -1]).is_err());
    assert!(b.reshape(&[4, -1]).is_err());
    assert!(b.reshape(&[7]).is_err());
    assert!(NDArray::filled(&[i64::MAX, 2], 0.0, false).is_err());
    assert!(NDArray::filled(&[-1], 0.0, false).is_err());
}

#[test]
fn simd_arithmetic_broadcast_and_tail_against_scalar() {
    for single in [false, true] {
        for n in 1..36 {
            let a = NDArray::arange(1.0, 7.0, 1.0, single)
                .unwrap()
                .reshape(&[2, 1, 3, 1])
                .unwrap();
            let b = NDArray::arange(1.0, (4 * n + 1) as f64, 1.0, single)
                .unwrap()
                .reshape(&[4, 1, n])
                .unwrap();
            let total: f64 = b.partial_sums().into_iter().sum();
            assert_eq!(total, b.values().sum::<f64>());
            for op in [Binary::Add, Binary::Sub, Binary::Mul, Binary::Div] {
                let actual = a.binary(&b, op).unwrap();
                assert_eq!(actual.shape(), [2, 4, 3, n as usize]);
                for (i, value) in actual.values().enumerate() {
                    let j = i / n as usize;
                    let x = (j / 12 * 3 + j % 3 + 1) as f64;
                    let y = ((j / 3 % 4) * n as usize + i % n as usize + 1) as f64;
                    let expected = match op {
                        Binary::Add => x + y,
                        Binary::Sub => x - y,
                        Binary::Mul => x * y,
                        Binary::Div => x / y,
                    };
                    assert_eq!(
                        value,
                        if single {
                            expected as f32 as f64
                        } else {
                            expected
                        }
                    );
                }
            }
        }
    }
}

#[test]
fn matmul_vectors_batches_and_mixed_width() {
    for single in [false, true] {
        let v = NDArray::arange(1.0, 4.0, 1.0, single).unwrap();
        let dot = v.matmul(&v).unwrap();
        assert!(dot.shape().is_empty());
        assert_eq!(dot.at(&[]), Ok(14.0));
        let a = NDArray::arange(0.0, 12.0, 1.0, single)
            .unwrap()
            .reshape(&[2, 1, 2, 3])
            .unwrap();
        let b = NDArray::arange(0.0, 99.0, 1.0, single)
            .unwrap()
            .reshape(&[3, 3, 11])
            .unwrap();
        assert_eq!(v.matmul(&b).unwrap().shape(), [3, 11]);
        assert_eq!(a.matmul(&v).unwrap().shape(), [2, 1, 2]);
        let c = a.matmul(&b).unwrap();
        assert_eq!(c.shape(), [2, 3, 2, 11]);
        assert_eq!(c.single(), single);
        for i in 0..2 {
            for j in 0..3 {
                for r in 0..2 {
                    for s in 0..11 {
                        let expected: f64 = (0..3)
                            .map(|k| a.at(&[i, 0, r, k]).unwrap() * b.at(&[j, k, s]).unwrap())
                            .sum();
                        assert_eq!(c.at(&[i, j, r, s]), Ok(expected));
                    }
                }
            }
        }
        assert!(!a.matmul(&b.cast(!single).unwrap()).unwrap().single());
        assert!(a.matmul(&a).is_err());
    }
}

#[test]
fn ranges_empty_arrays_and_nan() {
    let a = NDArray::arange(5.0, 0.0, -2.0, false).unwrap();
    assert_eq!(a.values().collect::<Vec<_>>(), [5.0, 3.0, 1.0]);
    assert!(NDArray::arange(1.0, 3.0, 0.0, false).is_err());
    assert!(NDArray::arange(1.0, 3.0, -1.0, false).unwrap().is_empty());
    assert_eq!(
        NDArray::linspace(2.0, 9.0, 1, true).unwrap().get(0),
        Ok(2.0)
    );
    let empty = NDArray::linspace(2.0, 9.0, 0, false)
        .unwrap()
        .reshape(&[3, 0])
        .unwrap();
    assert!(empty.extreme(true).is_err());
    assert!(empty.reshape(&[0, -1]).is_err());
    assert!(empty.binary(&a, Binary::Add).is_err());
    let one = NDArray::filled(&[1], 1.0, true).unwrap();
    assert_eq!(empty.binary(&one, Binary::Sub).unwrap().shape(), [3, 0]);
    let zero = empty.matmul(&empty.reshape(&[0, 2]).unwrap()).unwrap();
    assert_eq!(zero.values().collect::<Vec<_>>(), vec![0.0; 6]);
    let nan = NDArray::from_fn(4, false, |i| [1.0, f64::NAN, 9.0, f64::NAN][i]).unwrap();
    assert_eq!(nan.extreme(true).unwrap().0, 1);
    assert!(nan.extreme(false).unwrap().1.is_nan());
}
