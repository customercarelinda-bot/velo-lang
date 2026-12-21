use super::{RtError, VeloVec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeapOrder {
    Min,
    Max,
}

/// 完全二叉堆。索引计算不对值取负，最小有符号整数也可安全比较。
#[derive(Clone, Debug)]
pub struct VeloHeap<T> {
    values: VeloVec<T>,
    order: HeapOrder,
}

impl<T: Ord> VeloHeap<T> {
    pub const fn new(order: HeapOrder) -> Self {
        Self {
            values: VeloVec::new(),
            order,
        }
    }

    pub const fn min() -> Self {
        Self::new(HeapOrder::Min)
    }

    pub const fn max() -> Self {
        Self::new(HeapOrder::Max)
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn peek(&self) -> Option<&T> {
        self.values.first()
    }

    #[inline]
    fn precedes(&self, left: usize, right: usize) -> bool {
        match self.order {
            HeapOrder::Min => self.values[left] < self.values[right],
            HeapOrder::Max => self.values[left] > self.values[right],
        }
    }

    pub fn try_push(&mut self, value: T) -> Result<(), RtError> {
        let mut child = self.len();
        self.values.try_push(value)?;
        while child != 0 {
            let parent = (child - 1) / 2;
            if !self.precedes(child, parent) {
                break;
            }
            self.values.swap(child, parent);
            child = parent;
        }
        Ok(())
    }

    pub fn push(&mut self, value: T) {
        self.try_push(value).expect("VeloHeap growth");
    }

    pub fn pop(&mut self) -> Option<T> {
        let tail = self.values.pop()?;
        if self.is_empty() {
            return Some(tail);
        }
        let result = std::mem::replace(&mut self.values[0], tail);
        let len = self.len();
        let mut parent = 0;
        while parent < len / 2 {
            let mut child = 2 * parent + 1;
            if child + 1 < len && self.precedes(child + 1, child) {
                child += 1;
            }
            if !self.precedes(child, parent) {
                break;
            }
            self.values.swap(child, parent);
            parent = child;
        }
        Some(result)
    }
}
