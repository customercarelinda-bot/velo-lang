//! 整个 Velo 程序是闭合的链接单元。入口为 main；间接调用、析构与
//! 调度器回调的地址均通过 FuncAddr 形成，不能依靠函数名字或声明顺序猜测。
mod constants;
mod fields;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use velo_ir::*;

/// SSA 值编号只在函数内唯一，保留不可定义的最大编号作为函数返回值汇合点。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Id(usize, Value);
const RESULT: Value = Value::MAX;

fn symbols(p: &Program) -> HashMap<String, usize> {
    p.functions
        .keys()
        .enumerate()
        .map(|(i, name)| (name.clone(), i))
        .collect()
}

pub(crate) fn propagate(p: &mut Program) {
    constants::run(p);
}

fn sweep(p: &mut Program) {
    let mut live = HashSet::new();
    let mut work: Vec<_> = p
        .functions
        .iter()
        .filter(|(id, f)| id.as_str() == "main" || f.hints.exported)
        .map(|(id, _)| id.as_str())
        .collect();
    while let Some(name) = work.pop() {
        if live.insert(name) {
            for i in p.functions[name].blocks.iter().flat_map(|b| &b.insts) {
                if let Op::Call(n, _) | Op::FuncAddr(n) = &i.op {
                    work.push(n);
                }
            }
        }
    }
    if live.len() < p.functions.len() {
        let names: HashSet<_> = live.into_iter().map(str::to_owned).collect();
        p.functions.retain(|name, _| names.contains(name));
    }
}

pub(crate) fn eliminate(p: &mut Program) {
    for f in p.functions.values_mut() {
        crate::cfg::prune(f);
        crate::cfg::dce(f);
    }
    sweep(p);
    if fields::compact(p) {
        // 删除写入无人读取的字段后，原先写入的方法地址可能也不再可达。
        for f in p.functions.values_mut() {
            crate::cfg::dce(f);
        }
        sweep(p);
    }
}
