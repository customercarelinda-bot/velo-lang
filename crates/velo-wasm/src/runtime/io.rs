//! WASI preview 1 uses one iovec at 16 and the result count at 24.
//! stdin is shared by scanners via a cursor at 128, stdout at 192.
//! Standalone hosts own no object references, only memory offsets.
use super::*;

pub(super) fn browser_api(
    alloc: u32,
    imports: u32,
    types: &mut TypeSection,
    functions: &mut FunctionSection,
    exports: &mut ExportSection,
    code: &mut CodeSection,
) {
    let mut add = |name: &str, arity: usize, result: bool, ops: Vec<Op>| {
        exports.export(name, ExportKind::Func, imports + functions.len());
        functions.function(types.len());
        types
            .ty()
            .function(std::iter::repeat_n(I32, arity), result.then_some(I32));
        let mut body = Function::new([]);
        for op in ops {
            body.instruction(&op);
        }
        body.instruction(&End);
        code.function(&body);
    };
    add("velo_alloc", 1, true, vec![get(0), wide, Call(alloc), wrap]);
    add(
        "velo_input",
        2,
        false,
        vec![
            k(128),
            get(0),
            wide,
            store(0),
            k(128),
            get(1),
            wide,
            store(8),
            k(128),
            i(0),
            store(16),
            k(192),
            i(0),
            store(8),
        ],
    );
    add("velo_output_ptr", 0, true, vec![k(192), load(0), wrap]);
    add("velo_output_len", 0, true, vec![k(192), load(8), wrap]);
}

#[rustfmt::skip]
pub(super) fn routine(name:&str,c:&Link<'_>,mode:Mode)->Option<Body>{
    Some(match name {
        // A browser game has an empty process environment. In particular,
        // native smoke-test flags must never leak into a published page.
        "velo_std_os_getenv" if mode==Mode::Game => (1,vec![i(1),i(0),i(0),c("$tag")]),
        "velo_write" if mode==Mode::Wasi => (2,vec![
            // fd_write may consume only a prefix. A zero write would livelock.
            BLOCK,LOOP,get(1),I64Eqz,BrIf(1),
                k(16),get(0),wrap,I32Store(addr(0)),k(16),get(1),wrap,I32Store(addr(4)),
                k(1),k(16),k(1),k(24),c("fd_write"),IF,Unreachable,End,
                k(24),I64Load32U(addr(0)),tee(2),I64Eqz,get(2),get(1),I64GtU,I32Or,IF,Unreachable,End,
                get(0),get(2),I64Add,set(0),get(1),get(2),I64Sub,set(1),Br(0),
            End,End,i(0)
        ]),
        "velo_write" => (2,vec![i(192),get(0),get(1),c("$append")]),
        "velo_panic" => (2,vec![get(0),get(1),c("velo_write"),Drop,Unreachable]),
        "velo_std_io_write" => (1,vec![get(0),wrap,load(0),get(0),wrap,load(8),c("velo_write")]),
        // Prelude and FastScanner share the same stdin cursor, including
        // across short WASI reads and calls with no allocated scanner handle.
        "velo_std_input_int" => (0,vec![i(128),c("velo_std_scanner_int")]),
        "velo_std_input_float" => (0,vec![i(128),c("velo_std_scanner_float")]),
        "velo_std_input_token" => (0,vec![i(128),c("velo_std_scanner_token")]),
        "velo_std_input" => (1,vec![get(0),c("velo_std_io_write"),Drop,c("$input_line")]),
        "$input_line" => (0,vec![
            // Wasm token readers consume one separator. Restore it when
            // the token ended mid-line, including a CR before the LF.
            k(128),load(16),tee(0),I64Eqz,IF,Else,
                get(0),i(1),I64Sub,set(0),
                k(128),load(0),get(0),I64Add,wrap,byte(0),tee(1),i(10),I64Ne,
                get(1),i(32),I64LeU,I32And,IF,
                    k(128),get(0),store(16),i(1),set(2),
                End,
            End,
            i(128),i(128),c("$read"),i(1),c("$token"),set(3),
            get(2),wrap,IF,
                BLOCK,LOOP,get(4),get(3),wrap,load(8),I64GeU,BrIf(1),
                    get(3),wrap,load(0),get(4),I64Add,wrap,byte(0),i(32),I64GtU,IF,get(3),Return,End,
                    get(4),i(1),I64Add,set(4),Br(0),
                End,End,
                get(3),c("velo_arc_release"),Drop,
                i(128),i(128),c("$read"),i(1),c("$token"),Return,
            End,get(3)
        ]),
        "velo_std_input_ints" => (0,vec![
            c("$input_line"),set(0),
            i(0),i(0),c("velo_words_with_capacity"),set(1),
            // Use the private line buffer as a scanner. Once complete, its
            // capacity slot can hold the cursor, as in scanner_text.
            get(0),wrap,load(8),I64Eqz,IF,Else,
                get(0),wrap,i(0),store(16),
                BLOCK,LOOP,get(0),c("$skip"),tee(2),i(-1),I64Eq,BrIf(1),
                    get(1),get(0),get(2),i(0),c("$int"),c("velo_words_push"),Drop,Br(0),
                End,End,
            End,get(0),c("velo_arc_release"),Drop,get(1)
        ]),
        "velo_print_word" => (2,vec![
            get(1),i(5),I64Eq,IF,get(0),c("velo_std_io_write"),Drop,
            Else,
                get(0),get(1),c("$format"),tee(2),i(448),get(2),I64Sub,c("velo_write"),Drop,
            End,i(64),i(1),c("velo_write")
        ]),
        "velo_std_scanner_stdin"|"velo_std_reader_stdin" => (0,vec![i(24),c("$alloc")]),
        "velo_std_scanner_text"|"velo_std_reader_text" => (1,vec![
            get(0),wrap,load(0),get(0),wrap,load(8),c("velo_str_new"),tee(1),
            i(1),i(1),c("$reserve"),Drop,get(1),wrap,i(0),store(16),get(1)
        ]),
        "$read" => {
            // Local string scanners have their own cursor. Stdin can be refilled
            // between any two bytes, including inside a UTF-8 code point.
            let mut ops=vec![
                get(0),wrap,load(0),I64Eqz,IF,i(128),set(0),End,
                get(0),wrap,load(16),tee(1),get(0),wrap,load(8),I64GeU,IF,
            ];
            if mode==Mode::Wasi {
                ops.extend([
                    get(0),i(128),I64Ne,IF,i(-1),Return,End,
                    k(16),k(1024),I32Store(addr(0)),k(16),k(64512),I32Store(addr(4)),
                    k(0),k(16),k(1),k(24),c("fd_read"),IF,Unreachable,End,
                    k(24),I64Load32U(addr(0)),tee(2),I64Eqz,IF,i(-1),Return,End,
                    get(2),i(64512),I64GtU,IF,Unreachable,End,
                    k(128),i(1024),store(0),k(128),get(2),store(8),i(0),set(1),
                ]);
            } else {
                ops.extend([i(-1),Return]);
            }
            ops.extend([
                End,get(0),wrap,get(1),i(1),I64Add,store(16),
                get(0),wrap,load(0),get(1),I64Add,wrap,byte(0)
            ]);
            (1,ops)
        }
        "$skip" => (1,vec![
            LOOP,get(0),c("$read"),tee(1),i(32),I64LeU,BrIf(0),End,get(1)
        ]),
        "velo_std_scanner_int"|"velo_std_scanner_uint" => (1,vec![
            get(0),get(0),c("$skip"),i((name=="velo_std_scanner_uint") as i64),c("$int")
        ]),
        // Accumulate an unsigned magnitude so i64::MIN is representable.
        "$int" => (3,vec![
            get(0),get(1),get(2),c("$parse_int"),k(112),I32Load(addr(0)),IF,Unreachable,End
        ]),
        // A failed try_int consumes the entire invalid token. Return status
        // separately, since every possible 64-bit value is a valid integer.
        "$parse_int" => (3,vec![
            k(112),k(0),I32Store(addr(0)),
            BLOCK,
            get(1),i(45),I64Eq,wide,set(3),
            get(3),get(2),I64And,wrap,BrIf(0),
            get(1),i(43),I64Eq,get(3),wrap,I32Or,IF,get(0),c("$read"),set(1),End,
            get(2),I64Eqz,CHOOSE,i(i64::MAX),get(3),I64Add,Else,i(-1),End,set(4),
            LOOP,
                get(1),i(48),I64Sub,tee(6),i(9),I64GtU,BrIf(1),
                get(5),get(4),get(6),I64Sub,i(10),I64DivU,I64GtU,BrIf(1),
                get(5),i(10),I64Mul,get(6),I64Add,set(5),
                get(0),c("$read"),tee(1),i(32),I64GtS,BrIf(0),
            End,
            get(3),I64Eqz,CHOOSE,get(5),Else,i(0),get(5),I64Sub,End,Return,
            End,
            BLOCK,LOOP,get(1),i(32),I64LeS,BrIf(1),get(0),c("$read"),set(1),Br(0),End,End,
            k(112),k(1),I32Store(addr(0)),i(0)
        ]),
        "velo_std_scanner_float" => (1,vec![
            get(0),c("$skip"),tee(1),i(45),I64Eq,wide,set(2),
            get(1),i(43),I64Eq,get(2),wrap,I32Or,IF,get(0),c("$read"),set(1),End,
            BLOCK,LOOP,
                get(1),i(46),I64Eq,IF,
                    get(3),wrap,IF,Unreachable,End,i(1),set(3),
                Else,
                    get(1),i(48),I64Sub,tee(4),i(9),I64GtU,BrIf(2),
                    get(5),F64ReinterpretI64,real(10.0),F64Mul,get(4),F64ConvertI64U,F64Add,I64ReinterpretF64,set(5),
                    get(6),get(3),I64Sub,set(6),i(1),set(7),
                End,
                get(0),c("$read"),set(1),Br(0),
            End,End,
            get(7),I64Eqz,IF,Unreachable,End,
            get(1),i(32),I64Or,i(101),I64Eq,IF,
                get(0),get(0),c("$read"),i(0),c("$int"),get(6),I64Add,set(6),
            Else,get(1),i(32),I64GtS,IF,Unreachable,End,End,
            // Scale with exponentiation by squaring. No per-token strings.
            get(6),i(0),I64LtS,CHOOSE,i(0),get(6),I64Sub,Else,get(6),End,set(7),
            real(1.0),I64ReinterpretF64,set(8),real(10.0),I64ReinterpretF64,set(9),
            BLOCK,LOOP,get(7),I64Eqz,BrIf(1),
                get(7),i(1),I64And,wrap,IF,
                    get(8),F64ReinterpretI64,get(9),F64ReinterpretI64,F64Mul,I64ReinterpretF64,set(8),
                End,
                get(9),F64ReinterpretI64,get(9),F64ReinterpretI64,F64Mul,I64ReinterpretF64,set(9),
                get(7),i(1),I64ShrU,set(7),Br(0),
            End,End,
            get(6),i(0),I64LtS,CHOOSE,
                get(5),F64ReinterpretI64,get(8),F64ReinterpretI64,F64Div,I64ReinterpretF64,
            Else,
                get(5),F64ReinterpretI64,get(8),F64ReinterpretI64,F64Mul,I64ReinterpretF64,
            End,get(2),i(63),I64Shl,I64Or
        ]),
        "velo_scanner_pack" => (3,vec![
            get(0),I64Eqz,IF,i(128),set(0),End,
            get(0),c("velo_std_scanner_int"),set(3),
            BLOCK,LOOP,get(2),i(1),I64LeS,BrIf(1),
                get(1),wrap,get(0),c("velo_std_scanner_int"),store(0),
                get(1),i(8),I64Add,set(1),get(2),i(1),I64Sub,set(2),Br(0),
            End,End,get(3)
        ]),
        "velo_std_scanner_ints" => (2,vec![
            i(0),get(1),c("velo_words_with_capacity"),set(2),
            BLOCK,LOOP,get(1),I64Eqz,BrIf(1),
                get(2),get(0),c("velo_std_scanner_int"),c("velo_words_push"),Drop,
                get(1),i(1),I64Sub,set(1),Br(0),
            End,End,get(2)
        ]),
        "velo_std_scanner_token" => (1,vec![
            get(0),get(0),c("$skip"),i(0),c("$token")
        ]),
        "$token" => (3,vec![
            get(1),i(-1),I64Eq,IF,Unreachable,End,
            i(0),i(0),c("velo_str_new"),set(3),
            BLOCK,LOOP,
                get(1),i(-1),I64Eq,BrIf(1),
                get(2),I64Eqz,IF,get(1),i(32),I64LeU,BrIf(2),
                Else,get(1),i(10),I64Eq,BrIf(2),End,
                get(1),i(13),I64Ne,IF,k(120),get(1),put_byte(0),get(3),i(120),i(1),c("$append"),Drop,End,
                get(0),c("$read"),set(1),Br(0),
            End,End,get(3)
        ]),
        "velo_std_io_read_line" => (0,vec![i(128),c("velo_std_reader_line")]),
        "$invalid_input" => (0,vec![i(0),i(88),i(15),c("velo_str_new"),i(1),c("$tag")]),
        "velo_std_scanner_try_int" => (1,vec![
            get(0),c("$skip"),tee(1),i(-1),I64Eq,CHOOSE,
                i(1),i(0),i(0),c("$tag"),
            Else,
                get(0),get(1),i(0),c("$parse_int"),set(2),
                k(112),I32Load(addr(0)),IF,c("$invalid_input"),Return,End,
                i(0),get(2),i(0),c("$tag"),
            End,set(1),i(1),get(1),i(1),c("$tag")
        ]),
        "velo_std_scanner_try_ints" => (2,vec![
            get(1),i(0),I64LtS,IF,c("$invalid_input"),Return,End,
            i(0),get(1),c("velo_words_with_capacity"),set(2),
            BLOCK,LOOP,get(1),I64Eqz,BrIf(1),
                get(0),get(0),c("$skip"),i(0),c("$parse_int"),set(3),
                k(112),I32Load(addr(0)),IF,get(2),c("velo_arc_release"),Drop,c("$invalid_input"),Return,End,
                get(2),get(3),c("velo_words_push"),Drop,get(1),i(1),I64Sub,set(1),Br(0),
            End,End,i(1),get(2),i(1),c("$tag")
        ]),
        "velo_std_scanner_try_token"|"velo_std_scanner_line"|"velo_std_reader_line" => {
            let line=name.ends_with("_line");
            (1,vec![
                get(0),c(if line{"$read"}else{"$skip"}),tee(1),i(-1),I64Eq,CHOOSE,
                    i(1),i(0),i(0),c("$tag"),
                Else,
                    i(0),get(0),get(1),i(line as i64),c("$token"),i(1),c("$tag"),
                End,set(2),i(1),get(2),i(1),c("$tag")
            ])
        }
        "velo_std_fast_writer_stdout"|"velo_std_writer_stdout" => (0,vec![i(48),c("$alloc")]),
        "velo_std_fast_writer_memory"|"velo_std_writer_memory" => (0,vec![
            i(48),i(memory::BUFFER),c("$object"),tee(0),wrap,i(1),store(40),get(0)
        ]),
        "$writer" => (3,vec![
            get(0),wrap,load(40),I64Eqz,CHOOSE,get(1),get(2),c("velo_write"),
            Else,get(0),get(1),get(2),c("$append"),End
        ]),
        "velo_std_fast_writer_bytes" => (2,vec![
            get(0),get(1),wrap,load(0),get(1),wrap,load(8),c("$writer")
        ]),
        "velo_std_fast_writer_int" => (3,vec![
            get(0),get(1),i(0),c("$format"),tee(3),i(448),get(3),I64Sub,c("$writer"),Drop,
            get(2),I64Eqz,IF,Else,get(0),i(64),i(1),c("$writer"),Drop,End,i(0)
        ]),
        // Writes are synchronous, so flushing never has pending bytes.
        "velo_std_fast_writer_flush" => (1,vec![i(0)]),
        "velo_std_fast_writer_contents" => (1,vec![
            get(0),wrap,load(40),I64Eqz,IF,Unreachable,End,
            get(0),wrap,load(0),get(0),wrap,load(8),c("velo_str_new")
        ]),
        "velo_std_writer_bytes" => (2,vec![
            get(0),get(1),c("velo_std_fast_writer_bytes"),Drop,i(1),i(0),i(0),c("$tag")
        ]),
        "velo_std_writer_int" => (2,vec![
            get(0),get(1),i(0),c("velo_std_fast_writer_int"),Drop,i(1),i(0),i(0),c("$tag")
        ]),
        "velo_std_writer_flush" => (1,vec![i(1),i(0),i(0),c("$tag")]),
        "velo_std_writer_contents" => (1,vec![
            i(1),get(0),c("velo_std_fast_writer_contents"),i(1),c("$tag")
        ]),
        _=>return None,
    })
}
