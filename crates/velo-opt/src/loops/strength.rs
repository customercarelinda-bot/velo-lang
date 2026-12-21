use super::*;

struct Product {
    induction: Value,
    scale: i64,
    seed: i64,
    delta: i64,
    block: BlockId,
    pos: usize,
}

/// 用前次的乘积作块参数。在原乘法的位置检查加法，不在循环退出时
/// 多算一次。这样即使动态上界接近 i64::MAX 也不改变溢出行为。
pub fn strength_reduce(f: &mut Function) {
    let (cfg, dom, info) = analyze(f);
    if info.loops.is_empty() {
        return;
    }
    for lp in &info.loops {
        let Some(pre) = lp.preheader else { continue };
        // switch 无法传参，条件回边可能绕过乘法。只扩展已知的入口与回边。
        if !cfg.preds[lp.header].iter().all(|&p| {
            (p == pre || lp.latches.contains(&p))
                && matches!(f.blocks[p].term,Term::Jump(to,_) if to==lp.header)
        }) {
            continue;
        }
        let v = Values::new(f);
        let ivs: HashMap<_, _> = (0..f.blocks[lp.header].params.len())
            .filter_map(|pos| induction(f, &cfg, &v, lp, pos))
            .filter(|iv| iv.step != 0)
            .map(|iv| (iv.value, iv))
            .collect();
        let mut products = Vec::new();
        for &block in &lp.blocks {
            // 只有每次走回边都已经算过乘积时才能携带它。continue 可以跳过下标。
            if !lp.latches.iter().all(|&latch| dom.dominates(block, latch)) {
                continue;
            }
            for (pos, i) in f.blocks[block].insts.iter().enumerate() {
                let Op::Binary(Bin::Mul, x, y) = i.op else {
                    continue;
                };
                for (iv, c) in [(x, y), (y, x)] {
                    let (Some(iv), Some(scale)) = (ivs.get(&v.root(iv)), v.constant(c)) else {
                        continue;
                    };
                    if (-1..=1).contains(&scale) {
                        continue;
                    }
                    let Some(delta) = iv.step.checked_mul(scale) else {
                        continue;
                    };
                    let seed = (i128::from(iv.first) - i128::from(iv.step)) * i128::from(scale);
                    let Ok(seed) = i64::try_from(seed) else {
                        continue;
                    };
                    products.push(Product {
                        induction: iv.value,
                        scale,
                        seed,
                        delta,
                        block,
                        pos,
                    });
                }
            }
        }
        // 对同一循环的多次数组访问共享归纳变量，限制额外寄存器压力。
        let mut offsets = HashMap::new();
        for p in products {
            let key = (p.induction, p.scale);
            let (prior, step) = if let Some(&pair) = offsets.get(&key) {
                pair
            } else {
                if offsets.len() >= 8 {
                    continue;
                }
                let id = f.next_value;
                let Some(next) = id.checked_add(3) else {
                    return;
                };
                f.next_value = next;
                f.blocks[pre].insts.extend([
                    Inst {
                        id,
                        op: Op::Const(p.seed),
                    },
                    Inst {
                        id: id + 1,
                        op: Op::Const(p.delta),
                    },
                ]);
                f.blocks[lp.header].params.push(id + 2);
                let product = f.blocks[p.block].insts[p.pos].id;
                for &from in &cfg.preds[lp.header] {
                    if let Term::Jump(_, args) = &mut f.blocks[from].term {
                        args.push(if from == pre { id } else { product });
                    }
                }
                offsets.insert(key, (id + 2, id + 1));
                (id + 2, id + 1)
            };
            f.blocks[p.block].insts[p.pos].op = Op::Binary(Bin::Add, prior, step);
        }
    }
}
