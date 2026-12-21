use super::*;
use std::cmp::Ordering;
use std::collections::VecDeque;

struct Deque {
    data: VecDeque<i64>,
    refs: bool,
}
impl Drop for Deque {
    fn drop(&mut self) {
        if self.refs {
            for &x in &self.data {
                release(x);
            }
        }
    }
}
fn compare(a: i64, b: i64, kind: i64) -> Ordering {
    match kind {
        0 | 3 | 4 => a.cmp(&b),
        1 => (a as u64).cmp(&(b as u64)),
        2 => f64::from_bits(a as u64).total_cmp(&f64::from_bits(b as u64)),
        5 => text(a).unwrap().cmp(text(b).unwrap()),
        _ => unreachable!("invalid comparison kind"),
    }
}

std_exports! {
    fn velo_std_iter_snapshot(items, _kind) {
        // The private std.iter wrapper gives us a fresh, unaliased Vec.
        // Velo has already copied value records and retained reference items.
        let values = get_mut::<Words>(items)?;
        let data = std::mem::replace(&mut values.data, VeloVec::new().into());
        owned(crate::WordIterator::new(Words { data, refs: values.refs }))
    }
    fn velo_std_iter_remaining(items, _kind) {
        Ok(get::<crate::WordIterator>(items)?.remaining() as i64)
    }
    fn velo_std_map_keys(map,key_kind,_value_kind) {
        let d=get::<crate::Dictionary>(map)?;
        let mut out=Vec::with_capacity(d.data.len());
        for (k,_) in d.data.iter(){
            out.push(match k{
                crate::word::Key::Word(x)=>*x,
                crate::word::Key::Text(s)=>owned(s.clone())?
            });
        }
        words(out,key_kind==5)
    }
    fn velo_std_map_remove(map,key,k,v){
        let removed=match &mut get_mut::<crate::Dictionary>(map)?.data {
            crate::word::DictData::Text(data) if k==5=>data.remove(text(key)?),
            crate::word::DictData::Words(data) if k!=5=>data.remove(&key),
            _=>return Err(invalid("invalid map key kind")),
        };
        match removed {
            Some(x)=>some(x,is_ref(v)),
            None=>none()
        }
    }
    fn velo_std_reverse(vec,_kind){
        get_mut::<Words>(vec)?.data.reverse();
        Ok(0)
    }
    fn velo_std_sort(vec,kind){
        if !(0..=5).contains(&kind){return Err(invalid("use sort_by for this element type"));}
        let data=&mut get_mut::<Words>(vec)?.data;
        match kind {
            0 | 3 | 4=>crate::collections::pdqsort::sort(data, |a,b| a<b),
            1=>crate::collections::pdqsort::sort(data, |a,b| (a as u64)<b as u64),
            2=>crate::collections::pdqsort::sort(data, |a,b| f64::from_bits(a as u64).total_cmp(&f64::from_bits(b as u64)).is_lt()),
            // Equal text contents can still have distinct reference identity.
            // Keep stable semantics on the handle and comparator paths.
            _=>data.sort_by(|a,b|compare(*a,*b,kind)),
        }
        Ok(0)
    }
    fn velo_std_less(a,b,kind){
        if !(0..=5).contains(&kind){return Err(invalid("use an explicit comparator"));}
        Ok(compare(a,b,kind).is_lt() as i64)
    }
    fn velo_std_deque_new(kind){
        owned(Deque{data:VecDeque::new(),refs:is_ref(kind)})
    }
    fn velo_std_deque_len(h,_kind){Ok(get::<Deque>(h)?.data.len() as i64)}
    fn velo_std_deque_push(h,x,front,_kind){
        let q=get_mut::<Deque>(h)?;
        let x=if q.refs{retain(x)}else{x};
        if front!=0{q.data.push_front(x)}else{q.data.push_back(x)}
        Ok(0)
    }
    fn velo_std_deque_pop(h,front,_kind){
        let q=get_mut::<Deque>(h)?;
        match if front!=0{q.data.pop_front()}else{q.data.pop_back()}{
            Some(x)=>some(x,q.refs),None=>none()
        }
    }
    fn velo_std_deque_items(h,_kind){
        let q=get::<Deque>(h)?;
        words(q.data.iter().map(|&x|if q.refs{retain(x)}else{x}).collect(),q.refs)
    }
}
