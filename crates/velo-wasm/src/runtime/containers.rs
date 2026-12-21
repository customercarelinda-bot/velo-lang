//! Packed buffer layout shared by Vec, strings, fast writers, and deques:
//! data address, length, capacity, owns_handles, region frame. Units are
//! bytes for text and 64-bit words for collections.
use super::*;

#[rustfmt::skip]
pub(super) fn routine(name:&str,c:&Link<'_>)->Option<Body>{
    Some(match name {
        // Owned result buffers for the browser host. The guest allocator
        // owns both the handle and its storage, including ARC destruction.
        "$game_buffer" => (2, vec![
            i(40),i(memory::BUFFER),c("$object"),tee(2),get(0),get(1),c("$reserve"),Drop,
            get(2),wrap,get(0),store(8),get(2)
        ]),
        "$game_owned_words" => (1,vec![
            get(0),i(8),c("$game_buffer"),tee(1),wrap,i(1),store(24),get(1)
        ]),
        // reserve(owner, minimum, element width)
        "$reserve" => (3,vec![
            get(0),wrap,load(16),tee(3),get(1),I64GeU,IF,i(0),Return,End,
            get(3),i(2),I64Mul,tee(3),i(4),I64LtU,IF,i(4),set(3),End,
            get(3),get(1),I64LtU,IF,get(1),set(3),End,
            get(3),i(0x7fff_ffff),I64GtU,IF,Unreachable,End,
            get(0),wrap,load(32),tee(4),I64Eqz,CHOOSE,
                get(3),get(2),I64Mul,c("$alloc"),
            Else,
                get(4),get(3),get(2),I64Mul,i(16),c("$bump"),
            End,set(5),
            get(5),wrap,get(0),wrap,load(0),tee(6),wrap,get(0),wrap,load(8),get(2),I64Mul,wrap,COPY,
            get(4),I64Eqz,IF,get(6),c("$free"),Drop,End,
            get(0),wrap,get(5),store(0),get(0),wrap,get(3),store(16),i(0)
        ]),
        "velo_words_new"|"velo_region_words_new" => (1,vec![
            get(0),i(0),c(if name.starts_with("velo_region"){"velo_region_words_with_capacity"}else{"velo_words_with_capacity"})
        ]),
        "velo_words_with_capacity"|"velo_region_words_with_capacity" => {
            let mut body=if name.starts_with("velo_region"){
                vec![i(40),i(8),c("velo_region_alloc"),tee(2),wrap,GlobalGet(1),wide,store(32)]
            }else{
                vec![i(40),i(memory::BUFFER),c("$object"),tee(2),wrap,get(0),store(24)]
            };
            body.extend([get(2),get(1),i(8),c("$reserve"),Drop,get(2)]);
            (2,body)
        }
        "velo_words_filled"|"velo_region_words_filled" => (2,vec![
            get(1),i(0),I64LtS,IF,i(0),set(1),End,
            i(0),get(1),c(if name.starts_with("velo_region"){"velo_region_words_with_capacity"}else{"velo_words_with_capacity"}),
            tee(2),wrap,get(1),store(8),
            get(0),I64Eqz,IF,get(2),Return,End,
            get(2),wrap,load(0),set(3),
            BLOCK,LOOP,get(1),I64Eqz,BrIf(1),
                get(3),wrap,get(0),store(0),get(3),i(8),I64Add,set(3),
                get(1),i(1),I64Sub,set(1),Br(0),
            End,End,get(2)
        ]),
        "velo_words_len"|"velo_str_len"|"velo_dict_len" => (1,vec![get(0),wrap,load(8)]),
        "velo_words_data" => (1,vec![get(0),wrap,load(0)]),
        "velo_words_push" => (2,vec![
            get(0),get(0),wrap,load(8),tee(2),i(1),I64Add,i(8),c("$reserve"),Drop,
            get(0),wrap,load(0),get(2),i(8),I64Mul,I64Add,wrap,get(1),store(0),
            get(0),wrap,get(2),i(1),I64Add,store(8),i(0)
        ]),
        "$element" => (2,vec![
            get(1),get(0),wrap,load(8),I64GeU,IF,Unreachable,End,
            get(0),wrap,load(0),get(1),i(8),I64Mul,I64Add
        ]),
        "velo_words_get" => (2,vec![get(0),get(1),c("$element"),wrap,load(0)]),
        "velo_words_set"|"velo_unique_words_set" => (3,vec![
            get(0),get(1),c("$element"),set(3),
            get(0),wrap,load(24),I64Eqz,IF,Else,
                get(3),wrap,load(0),c(if name.starts_with("velo_unique"){"velo_unique_destroy"}else{"velo_arc_release"}),Drop,
            End,
            get(3),wrap,get(2),store(0),i(0)
        ]),
        "velo_words_pop" => (2,vec![
            get(0),wrap,load(8),tee(2),I64Eqz,IF,i(1),Return,End,
            get(1),wrap,get(0),get(2),i(1),I64Sub,tee(2),c("velo_words_get"),store(0),
            get(0),wrap,get(2),store(8),i(0)
        ]),
        "velo_std_less" => (3,vec![
            get(2),i(5),I64Eq,IF,get(0),get(1),c("velo_str_compare"),i(0),I64LtS,wide,Return,End,
            get(2),i(1),I64Eq,IF,get(0),get(1),I64LtU,wide,Return,End,
            get(2),i(2),I64Eq,IF,get(0),F64ReinterpretI64,get(1),F64ReinterpretI64,F64Lt,wide,Return,End,
            get(0),get(1),I64LtS,wide
        ]),
        "$swap" => (3,vec![
            get(0),get(1),c("$element"),tee(1),wrap,load(0),set(3),
            get(1),wrap,get(0),get(2),c("$element"),tee(2),wrap,load(0),store(0),
            get(2),wrap,get(3),store(0),i(0)
        ]),
        "velo_std_reverse" => (2,vec![
            get(0),wrap,load(8),set(2),
            BLOCK,LOOP,get(3),get(2),I64GeU,BrIf(1),
                get(0),get(3),get(2),i(1),I64Sub,tee(2),c("$swap"),Drop,
                get(3),i(1),I64Add,set(3),Br(0),
            End,End,i(0)
        ]),
        // In-place max-heap sort. No heap allocations and no recursive calls.
        "$sift" => (4,vec![
            BLOCK,LOOP,
                get(1),i(2),I64Mul,i(1),I64Add,tee(4),get(2),I64GeU,BrIf(1),
                get(4),i(1),I64Add,tee(5),get(2),I64LtU,IF,
                    get(0),get(4),c("velo_words_get"),get(0),get(5),c("velo_words_get"),get(3),c("velo_std_less"),
                    I64Eqz,IF,Else,get(5),set(4),End,
                End,
                get(0),get(1),c("velo_words_get"),get(0),get(4),c("velo_words_get"),get(3),c("velo_std_less"),I64Eqz,BrIf(1),
                get(0),get(1),get(4),c("$swap"),Drop,get(4),set(1),Br(0),
            End,End,i(0)
        ]),
        "velo_std_sort" => (2,vec![
            get(0),wrap,load(8),tee(2),i(2),I64DivU,set(3),
            BLOCK,LOOP,get(3),I64Eqz,BrIf(1),
                get(0),get(3),i(1),I64Sub,tee(3),get(2),get(1),c("$sift"),Drop,Br(0),
            End,End,
            BLOCK,LOOP,get(2),i(2),I64LtU,BrIf(1),
                get(0),i(0),get(2),i(1),I64Sub,tee(2),c("$swap"),Drop,
                get(0),i(0),get(2),get(1),c("$sift"),Drop,Br(0),
            End,End,i(0)
        ]),
        // Option: Some = 0, none = 1. Result: Err = 0, Ok = 1.
        "$tag" => (3,vec![
            k(32),k(8),I32Store(addr(0)),
            i(16),i(32),get(2),c("velo_record_new"),tee(3),wrap,get(0),store(16),
            get(3),wrap,get(1),store(24),get(3)
        ]),
        "velo_std_deque_new" => (1,vec![get(0),i(5),I64GeU,wide,c("velo_words_new")]),
        "velo_std_deque_len" => (2,vec![get(0),wrap,load(8)]),
        "velo_std_deque_push" => (4,vec![
            get(3),i(5),I64GeU,IF,get(1),c("velo_arc_retain"),Drop,End,
            get(0),get(1),c("velo_words_push"),Drop,
            get(2),I64Eqz,IF,Else,
                get(0),wrap,load(0),tee(4),i(8),I64Add,wrap,get(4),wrap,
                get(0),wrap,load(8),i(1),I64Sub,i(8),I64Mul,wrap,COPY,
                get(4),wrap,get(1),store(0),
            End,i(0)
        ]),
        "velo_std_deque_pop" => (3,vec![
            get(0),wrap,load(8),tee(3),I64Eqz,IF,i(1),i(0),i(0),c("$tag"),Return,End,
            get(3),i(1),I64Sub,set(3),
            get(1),I64Eqz,IF,
                get(0),get(3),c("velo_words_get"),set(4),
            Else,
                get(0),wrap,load(0),tee(5),wrap,load(0),set(4),
                get(5),wrap,get(5),i(8),I64Add,wrap,get(3),i(8),I64Mul,wrap,COPY,
            End,
            get(0),wrap,get(3),store(8),i(0),get(4),get(2),i(5),I64GeU,wide,c("$tag")
        ]),
        "velo_std_deque_items" => (2,vec![
            get(1),i(5),I64GeU,wide,get(0),wrap,load(8),tee(2),c("velo_words_with_capacity"),set(3),
            BLOCK,LOOP,get(4),get(2),I64GeU,BrIf(1),
                get(0),get(4),c("velo_words_get"),set(5),
                get(1),i(5),I64GeU,IF,get(5),c("velo_arc_retain"),Drop,End,
                get(3),get(5),c("velo_words_push"),Drop,get(4),i(1),I64Add,set(4),Br(0),
            End,End,get(3)
        ]),
        _=>return None,
    })
}
