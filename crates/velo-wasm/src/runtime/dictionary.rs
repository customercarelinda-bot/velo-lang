//! Power-of-two open-addressed table in linear memory. A map stores its slot
//! pointer, length, capacity, text-key and managed-value flags. Each slot is
//! [hash, key, value]. Zero hash marks an empty slot. Text keys are owned
//! copies, so mutation of the original string cannot change hash identity.
use super::*;

#[rustfmt::skip]
pub(super) fn routine(name:&str,c:&Link<'_>)->Option<Body>{
    Some(match name {
        "velo_dict_new" => (2,vec![get(0),get(1),i(0),c("velo_dict_with_capacity")]),
        "velo_dict_with_capacity" => (3,vec![
            get(2),i(1<<25),I64GtU,IF,Unreachable,End,
            i(40),i(memory::MAP),c("$object"),tee(3),wrap,get(0),store(24),
            get(3),wrap,get(1),store(32),
            i(8),set(4),BLOCK,LOOP,
                get(4),get(2),i(2),I64Mul,I64GeU,BrIf(1),
                get(4),i(2),I64Mul,set(4),Br(0),
            End,End,
            get(3),get(4),c("$dict_resize"),Drop,get(3)
        ]),
        // FNV-1a on text bytes. Integer keys use a multiplicative mix.
        "$dict_hash" => (2,vec![
            get(0),wrap,load(24),wrap,IF,
                get(1),wrap,load(0),tee(2),get(1),wrap,load(8),I64Add,set(3),
                i(0xcbf29ce484222325u64 as i64),set(1),
                BLOCK,LOOP,get(2),get(3),I64GeU,BrIf(1),
                    get(1),get(2),wrap,byte(0),I64Xor,i(0x100000001b3),I64Mul,set(1),
                    get(2),i(1),I64Add,set(2),Br(0),
                End,End,
            Else,
                get(1),i(0x9e3779b97f4a7c15u64 as i64),I64Mul,set(1),
            End,
            get(1),get(1),i(32),I64ShrU,I64Xor,tee(1),I64Eqz,CHOOSE,i(1),Else,get(1),End
        ]),
        "$dict_key" => (2,vec![
            get(0),wrap,load(24),wrap,CHOOSE,
                get(1),wrap,load(0),get(1),wrap,load(8),c("velo_str_new"),
            Else,get(1),End
        ]),
        // probe(dict,key,hash) returns the matching or first vacant slot.
        "$dict_probe" => (3,vec![
            get(0),wrap,load(16),i(1),I64Sub,set(3),
            get(2),get(3),I64And,set(4),
            BLOCK,LOOP,
                get(0),wrap,load(0),get(4),i(24),I64Mul,I64Add,tee(5),
                wrap,load(0),tee(6),I64Eqz,BrIf(1),
                get(6),get(2),I64Eq,IF,
                    get(5),wrap,load(8),set(7),
                    get(0),wrap,load(24),wrap,IF,
                        get(7),get(1),c("velo_str_compare"),I64Eqz,BrIf(3),
                    Else,get(7),get(1),I64Eq,BrIf(3),End,
                End,
                get(4),i(1),I64Add,get(3),I64And,set(4),Br(0),
            End,End,get(5)
        ]),
        "$dict_find" => (2,vec![get(0),get(1),get(0),get(1),c("$dict_hash"),c("$dict_probe")]),
        "$dict_resize" => (2,vec![
            get(0),wrap,load(0),tee(2),tee(3),get(0),wrap,load(16),i(24),I64Mul,I64Add,set(4),
            get(0),wrap,get(1),i(24),I64Mul,c("$alloc"),store(0),
            get(0),wrap,get(1),store(16),
            BLOCK,LOOP,get(3),get(4),I64GeU,BrIf(1),
                get(3),wrap,load(0),tee(5),I64Eqz,IF,Else,
                    get(0),get(3),wrap,load(8),get(5),c("$dict_probe"),wrap,get(3),wrap,k(24),COPY,
                End,
                get(3),i(24),I64Add,set(3),Br(0),
            End,End,get(2),c("$free")
        ]),
        "velo_dict_insert"|"velo_unique_dict_insert" => (3,vec![
            get(0),wrap,load(8),tee(3),i(2),I64Mul,get(0),wrap,load(16),tee(4),I64GeU,IF,
                get(0),get(4),i(2),I64Mul,c("$dict_resize"),Drop,
            End,
            get(0),get(1),get(0),get(1),c("$dict_hash"),tee(5),c("$dict_probe"),tee(6),
            wrap,load(0),I64Eqz,IF,
                get(6),wrap,get(5),store(0),
                get(6),wrap,get(0),get(1),c("$dict_key"),store(8),
                get(0),wrap,get(3),i(1),I64Add,store(8),
            Else,
                get(0),wrap,load(32),wrap,IF,
                    get(6),wrap,load(16),c(if name=="velo_unique_dict_insert"{"velo_unique_destroy"}else{"velo_arc_release"}),Drop,
                End,
            End,get(6),wrap,get(2),store(16),i(0)
        ]),
        "velo_dict_get" => (3,vec![
            get(0),get(1),c("$dict_find"),tee(3),wrap,load(0),I64Eqz,IF,i(1),Return,End,
            get(2),wrap,get(3),wrap,load(16),store(0),i(0)
        ]),
        "velo_dict_next" => (4,vec![
            get(1),wrap,load(0),set(4),
            BLOCK,LOOP,
                get(4),get(0),wrap,load(16),I64GeU,IF,i(1),Return,End,
                get(0),wrap,load(0),get(4),i(24),I64Mul,I64Add,set(5),
                get(4),i(1),I64Add,set(4),
                get(5),wrap,load(0),I64Eqz,BrIf(0),
            End,End,
            get(1),wrap,get(4),store(0),
            get(2),wrap,get(0),get(5),wrap,load(8),c("$dict_key"),store(0),
            get(3),wrap,get(5),wrap,load(16),store(0),i(0)
        ]),
        "velo_std_map_keys" => (3,vec![
            get(0),wrap,load(24),get(0),wrap,load(8),c("velo_words_with_capacity"),set(3),
            get(0),wrap,load(0),tee(4),get(0),wrap,load(16),i(24),I64Mul,I64Add,set(5),
            BLOCK,LOOP,get(4),get(5),I64GeU,BrIf(1),
                get(4),wrap,load(0),I64Eqz,IF,Else,
                    get(3),get(0),get(4),wrap,load(8),c("$dict_key"),c("velo_words_push"),Drop,
                End,
                get(4),i(24),I64Add,set(4),Br(0),
            End,End,get(3)
        ]),
        "velo_std_map_remove" => (4,vec![
            get(0),get(1),c("$dict_find"),tee(4),wrap,load(0),I64Eqz,IF,
                i(1),i(0),i(0),c("$tag"),Return,
            End,
            get(4),wrap,load(16),set(5),
            get(0),wrap,load(24),wrap,IF,get(4),wrap,load(8),c("velo_arc_release"),Drop,End,
            get(4),wrap,i(0),store(0),
            get(0),wrap,get(0),wrap,load(8),i(1),I64Sub,store(8),
            // Repair the following cluster. Move slots without acquiring or
            // dropping a second reference to the key or value.
            get(0),wrap,load(0),tee(6),get(0),wrap,load(16),i(24),I64Mul,I64Add,set(7),
            BLOCK,LOOP,
                get(4),i(24),I64Add,tee(4),get(7),I64Eq,IF,get(6),set(4),End,
                get(4),wrap,load(0),tee(8),I64Eqz,BrIf(1),
                get(4),wrap,i(0),store(0),
                get(0),get(4),wrap,load(8),get(8),c("$dict_probe"),tee(9),wrap,get(4),wrap,k(24),COPY,
                get(9),wrap,get(8),store(0),Br(0),
            End,End,
            i(0),get(5),get(0),wrap,load(32),c("$tag")
        ]),
        _=>return None,
    })
}

// Op[0] contains a map handle. Leave local 1 (the object's kind) intact.
// Keys are owned copies, and values only need visiting when refs is true.
#[rustfmt::skip]
pub(super) fn visit_children(ops:&mut Vec<Op>,child:&[Op]) {
    ops.extend([
        get(0),wrap,load(0),tee(2),get(0),wrap,load(16),i(24),I64Mul,I64Add,set(3),
        BLOCK,LOOP,get(2),get(3),I64GeU,BrIf(1),
            get(2),wrap,load(0),I64Eqz,IF,Else,
    ]);
    for (flag,offset) in [(24,8),(32,16)] {
        ops.extend([get(0),wrap,load(flag),wrap,IF,get(2),wrap,load(offset)]);
        ops.extend_from_slice(child);
        ops.push(End);
    }
    ops.extend([End,get(2),i(24),I64Add,set(2),Br(0),End,End]);
}
