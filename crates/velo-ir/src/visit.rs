//! 验证器和中端统一使用的 SSA 值访问与重命名操作。
use crate::ssa::*;
use std::collections::HashMap;

impl Op {
    pub fn operands(&self) -> impl Iterator<Item = Value> + '_ {
        let (first, second, tail): (_, _, &[Value]) = match self {
            Self::Count(_, Counter::Single) => (None, None, &[]),
            Self::Count(_, Counter::Branch(x) | Counter::Switch(x, _)) => (Some(*x), None, &[]),
            Self::Binary(_, a, b) | Self::Store(a, _, b, _) => (Some(*a), Some(*b), &[]),
            Self::Load(v, ..) | Self::Retain(v) | Self::Release(v) => (Some(*v), None, &[]),
            Self::Indirect(addr, args) => (Some(*addr), None, args),
            Self::Call(_, args)
            | Self::Runtime(_, args, _)
            | Self::Simd(_, _, args)
            | Self::Foreign(_, args) => (None, None, args),
            Self::Const(_) | Self::Data(_) | Self::Stack { .. } | Self::FuncAddr(_) => {
                (None, None, &[])
            }
        };
        first.into_iter().chain(second).chain(tail.iter().copied())
    }

    pub fn rename(&mut self, map: &HashMap<Value, Value>) {
        let replace = |v: &mut Value| {
            if let Some(&id) = map.get(v) {
                *v = id
            }
        };
        match self {
            Self::Count(_, Counter::Single) => {}
            Self::Count(_, Counter::Branch(v) | Counter::Switch(v, _)) => replace(v),
            Self::Binary(_, a, b) | Self::Store(a, _, b, _) => {
                replace(a);
                replace(b);
            }
            Self::Load(v, ..) | Self::Retain(v) | Self::Release(v) => replace(v),
            Self::Indirect(addr, args) => {
                replace(addr);
                args.iter_mut().for_each(replace);
            }
            Self::Call(_, args)
            | Self::Runtime(_, args, _)
            | Self::Simd(_, _, args)
            | Self::Foreign(_, args) => args.iter_mut().for_each(replace),
            Self::Const(_) | Self::Data(_) | Self::Stack { .. } | Self::FuncAddr(_) => {}
        }
    }

    // 没有被使用的结果仍然可能触发整数错误。此时必须保留指令本身。
    pub fn discardable(&self) -> bool {
        use Bin::*;
        match self {
            Self::Const(_) | Self::Data(_) | Self::Stack { .. } | Self::FuncAddr(_) => true,
            Self::Binary(op, ..) => !matches!(
                op,
                Add | Sub | Mul | Div | Rem | UAdd | USub | UMul | UDiv | URem
            ),
            Self::Count(..)
            | Self::Simd(..)
            | Self::Call(..)
            | Self::Runtime(..)
            | Self::Indirect(..)
            | Self::Foreign(..)
            | Self::Store(..)
            | Self::Retain(_)
            | Self::Release(_)
            | Self::Load(..) => false,
        }
    }
}

impl Term {
    pub fn selector(&self) -> Option<Value> {
        match self {
            Self::Return(v) | Self::Branch(v, ..) | Self::Switch { index: v, .. } => Some(*v),
            _ => None,
        }
    }

    pub fn edges(&self, mut visit: impl FnMut(BlockId, &[Value])) {
        match self {
            Self::Jump(t, args) => visit(*t, args),
            Self::Branch(_, a, yes, b, no) => {
                visit(*a, yes);
                visit(*b, no);
            }
            Self::Switch {
                targets, default, ..
            } => {
                for &t in targets {
                    visit(t, &[]);
                }
                visit(*default, &[]);
            }
            Self::Return(_) | Self::Unreachable => {}
        }
    }

    pub fn args_mut(&mut self, mut visit: impl FnMut(BlockId, &mut Vec<Value>)) {
        match self {
            Self::Jump(t, args) => visit(*t, args),
            Self::Branch(_, a, yes, b, no) => {
                visit(*a, yes);
                visit(*b, no);
            }
            _ => {}
        }
    }

    pub fn rename(&mut self, map: &HashMap<Value, Value>) {
        let replace = |v: &mut Value| {
            if let Some(&id) = map.get(v) {
                *v = id
            }
        };
        match self {
            Self::Return(v) | Self::Branch(v, ..) | Self::Switch { index: v, .. } => replace(v),
            _ => {}
        }
        self.args_mut(|_, args| args.iter_mut().for_each(replace));
    }
}
