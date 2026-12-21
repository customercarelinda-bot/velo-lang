//! Recyclable size classes for heap objects, and per-depth bump arenas.
//! A normal handle points just past [free list, count, kind, destructor].
//! Raw buffers and metadata use the same allocator, with kind 0.
use super::*;

pub(super) const RECORD: i64 = 1;
pub(super) const BUFFER: i64 = 2;
pub(super) const MAP: i64 = 3;
const HOST: i64 = 4;

#[rustfmt::skip]
pub(super) fn routine(name:&str, c:&Link<'_>, has_drop:bool, host_objects:bool)->Option<Body>{
    Some(match name {
        "velo_std_wasm_memory_pages" => (0,vec![MemorySize(0),wide]),
        "velo_std_wasm_alloc" => (1,vec![get(0),c("$alloc")]),
        "$alloc" => (1,vec![
            get(0),i((1<<31)-32),I64GtU,IF,Unreachable,End,
            i(64),get(0),i(31),I64Add,I64Clz,I64Sub,set(1),
            // Free list for 2^class byte blocks, including their headers.
            get(1),i(8),I64Mul,i(512),I64Add,tee(2),wrap,load(0),tee(3),I64Eqz,IF,
                GlobalGet(0),wide,tee(3),i(1),get(1),I64Shl,I64Add,tee(4),
                i(0xffff_ffff),I64GtU,IF,Unreachable,End,
                get(4),i(65535),I64Add,i(16),I64ShrU,wrap,MemorySize(0),I32Sub,
                k(0),I32GtS,IF,
                    get(4),i(65535),I64Add,i(16),I64ShrU,wrap,MemorySize(0),I32Sub,
                    MemoryGrow(0),k(-1),I32Eq,IF,Unreachable,End,
                End,
                get(4),wrap,GlobalSet(0),
            Else,
                get(2),wrap,get(3),wrap,load(0),store(0),
                get(3),wrap,k(0),get(0),i(32),I64Add,wrap,MemoryFill(0),
            End,
            get(3),wrap,get(2),store(0),
            get(3),wrap,i(1),store(8),
            get(3),i(32),I64Add,
        ]),
        "$free" => (1,vec![
            get(0),I64Eqz,IF,i(0),Return,End,
            get(0),i(32),I64Sub,tee(1),wrap,load(0),set(2),
            get(1),wrap,get(2),wrap,load(0),store(0),
            get(2),wrap,get(1),store(0),i(0),
        ]),
        "$object" => (2,vec![
            get(0),c("$alloc"),tee(2),i(16),I64Sub,wrap,get(1),store(0),get(2)
        ]),
        "$game_handle" => (0,vec![i(8),i(HOST),c("$object")]),
        "velo_record_new"|"velo_record_new_with_drop" => {
            let destructor=name.ends_with("_with_drop");
            (if destructor{4}else{3},vec![
                get(0),i(16),I64Add,get(2),i(4),I64Mul,I64Add,i(RECORD),c("$object"),tee(4),
                i(8),I64Sub,wrap,if destructor{get(3)}else{i(0)},store(0),
                get(4),wrap,get(0),store(0),get(4),wrap,get(2),store(8),
                get(4),i(16),I64Add,get(0),I64Add,wrap,get(1),wrap,get(2),i(4),I64Mul,wrap,COPY,get(4)
            ])
        }
        "velo_arc_retain" => (1,vec![
            get(0),I64Eqz,IF,i(0),Return,End,
            get(0),i(24),I64Sub,tee(1),wrap,get(1),wrap,load(0),i(1),I64Add,store(0),get(0)
        ]),
        "velo_record_begin_drop" => (1,vec![
            get(0),i(24),I64Sub,wrap,load(0),i(1),I64Eq,CHOOSE,
                get(0),i(8),I64Sub,wrap,i(0),store(0),i(1),
            Else,i(0),End
        ]),
        "velo_unique_check" => (1,vec![
            get(0),I64Eqz,IF,i(0),Return,End,get(0),c("$is_unique")
        ]),
        "velo_arc_release" => (1,vec![
            get(0),I64Eqz,IF,i(0),Return,End,
            get(0),i(24),I64Sub,tee(1),wrap,get(1),wrap,load(0),i(1),I64Sub,tee(2),store(0),
            get(2),I64Eqz,IF,get(0),c("$drop_last"),Drop,End,i(0)
        ]),
        // Specialize this walk for each ownership mode at emission. Checking
        // the entire tree is mandatory before accepting an ARC -> noarc move.
        // Destroying a unique tree must not touch descendant strong counts.
        "$drop_last" | "velo_unique_destroy" | "$is_unique" => {
            let check=name=="$is_unique";
            let child=match name {
                "$is_unique"=>vec![c("$is_unique"),I64Eqz,IF,i(0),Return,End],
                "velo_unique_destroy"=>vec![c("velo_unique_destroy"),Drop],
                _=>vec![c("velo_arc_release"),Drop],
            };
            let mut ops=vec![get(0),I64Eqz,IF,i(check as i64),Return,End];
            if check {
                ops.extend([get(0),i(24),I64Sub,wrap,load(0),i(1),I64Ne,IF,i(0),Return,End]);
            }
            ops.extend([get(0),i(16),I64Sub,wrap,load(0),tee(1),i(RECORD),I64Eq,IF]);
            if has_drop && !check {
                // __drop__(mut self) takes an address of a handle slot.
                ops.extend([
                    get(0),i(8),I64Sub,wrap,load(0),tee(2),I64Eqz,If(Empty),Else,
                        i(8),c("$alloc"),tee(3),wrap,get(0),store(0),
                        get(3),get(2),wrap,CallIndirect{type_index:0, table_index:0},Drop,
                        get(3),c("$free"),Drop,
                    End
                ]);
            }
            ops.extend([
                    get(0),i(16),I64Add,tee(2),get(0),wrap,load(0),I64Add,set(3),
                    get(0),wrap,load(8),set(4),
                    BLOCK,LOOP,get(4),I64Eqz,BrIf(1),
                        get(2),get(3),get(4),i(1),I64Sub,tee(4),i(4),I64Mul,I64Add,
                        wrap,I64Load32U(addr(0)),I64Add,wrap,load(0)
            ]);
            ops.extend_from_slice(&child);
            ops.extend([
                        Br(0),
                    End,End,
                End,
                get(1),i(BUFFER),I64Eq,IF,
                    get(0),wrap,load(24),I64Eqz,IF,Else,
                        get(0),wrap,load(8),set(2),
                        BLOCK,LOOP,get(2),I64Eqz,BrIf(1),
                            get(0),wrap,load(0),get(2),i(1),I64Sub,tee(2),i(8),I64Mul,I64Add,
                            wrap,load(0),
            ]);
            ops.extend_from_slice(&child);
            ops.extend([Br(0),End,End,End,End,get(1),i(MAP),I64Eq,IF]);
            dictionary::visit_children(&mut ops, &child);
            ops.push(End);
            if check {
                ops.push(i(1));
            } else {
                if host_objects {
                    // Notify the browser host before the allocator reuses
                    // this object's address for another table or machine.
                    ops.extend([get(1),i(HOST),I64Eq,IF,
                        get(0),c("velo_game_release_host"),Drop,End]);
                }
                ops.extend([
                    get(1),i(BUFFER),I64Eq,get(1),i(MAP),I64Eq,I32Or,IF,
                        get(0),wrap,load(0),c("$free"),Drop,
                    End,get(0),c("$free")
                ]);
            }
            (1,ops)
        }
        // Frame = parent, child, first block, current block, cursor.
        // Block = next, limit, payload. On exit only the active frame changes.
        "velo_region_enter" => (0,vec![
            GlobalGet(1),wide,tee(0),I64Eqz,CHOOSE,GlobalGet(2),wide,Else,get(0),wrap,load(8),End,
            tee(1),I64Eqz,IF,
                i(40),c("$alloc"),tee(1),wrap,get(0),store(0),
                get(0),I64Eqz,IF,get(1),wrap,GlobalSet(2),
                Else,get(0),wrap,get(1),store(8),End,
            End,
            get(1),wrap,GlobalSet(1),get(1),c("$rewind"),Drop,get(1)
        ]),
        "$rewind" => (1,vec![
            get(0),I64Eqz,IF,Unreachable,End,
            get(0),wrap,get(0),wrap,load(16),tee(1),store(24),
            get(0),wrap,get(1),i(16),I64Add,store(32),i(0)
        ]),
        "velo_region_reset" => (0,vec![GlobalGet(1),wide,c("$rewind")]),
        "velo_region_exit" => (1,vec![
            GlobalGet(1),wide,get(0),I64Ne,IF,Unreachable,End,
            get(0),wrap,load(0),wrap,GlobalSet(1),i(0)
        ]),
        "velo_region_alloc" => (2,vec![
            GlobalGet(1),wide,get(0),get(1),c("$bump")
        ]),
        "$bump" => (3,vec![
            get(0),I64Eqz,get(2),I64Eqz,I32Or,get(1),i(0x7fff_0000),I64GtU,I32Or,
            get(2),i(65536),I64GtU,I32Or,IF,Unreachable,End,
            get(0),wrap,load(24),set(3),get(0),wrap,load(32),set(4),
            BLOCK,LOOP,
                get(3),I64Eqz,IF,
                    get(1),get(2),I64Add,i(16),I64Add,tee(5),i(65536),I64LtU,IF,i(65536),set(5),End,
                    get(5),c("$alloc"),tee(3),wrap,get(3),get(5),I64Add,store(8),
                    get(0),wrap,load(24),tee(6),I64Eqz,
                    IF,get(0),wrap,get(3),store(16),Else,get(6),wrap,get(3),store(0),End,
                    get(3),i(16),I64Add,set(4),
                End,
                get(0),wrap,get(3),store(24),
                get(4),get(2),I64Add,i(1),I64Sub,i(0),get(2),I64Sub,I64And,tee(4),
                get(1),I64Add,tee(5),get(3),wrap,load(8),I64LeU,BrIf(1),
                get(3),wrap,load(0),tee(3),i(16),I64Add,set(4),Br(0),
            End,End,
            get(0),wrap,get(5),store(32),
            get(4),wrap,k(0),get(1),wrap,MemoryFill(0),get(4)
        ]),
        _=>return None,
    })
}
