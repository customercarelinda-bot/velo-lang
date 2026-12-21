//! Strings are byte buffers. The print fast path formats into [256,448)
//! backwards and writes it directly without constructing a managed string.
use super::*;

#[rustfmt::skip]
pub(super) fn routine(name:&str,c:&Link<'_>)->Option<Body>{
    Some(match name {
        "$append" => (3,vec![
            get(0),get(0),wrap,load(8),tee(3),get(2),I64Add,i(1),c("$reserve"),Drop,
            get(0),wrap,load(0),get(3),I64Add,wrap,get(1),wrap,get(2),wrap,COPY,
            get(0),wrap,get(3),get(2),I64Add,store(8),i(0)
        ]),
        "velo_str_new" | "velo_str_intern" => (2,vec![
            i(40),i(memory::BUFFER),c("$object"),tee(2),get(0),get(1),c("$append"),Drop,get(2)
        ]),
        "velo_str_push_str" => (2,vec![
            get(0),get(1),wrap,load(0),get(1),wrap,load(8),c("$append")
        ]),
        "velo_str_concat" => (2,vec![
            get(0),wrap,load(0),get(0),wrap,load(8),c("velo_str_new"),tee(2),get(1),c("velo_str_push_str"),Drop,get(2)
        ]),
        "velo_str_slice" => (3,vec![
            get(1),get(2),I64GtU,get(2),get(0),wrap,load(8),I64GtU,I32Or,IF,Unreachable,End,
            get(0),wrap,load(0),set(3),
            get(1),get(0),wrap,load(8),I64LtU,IF,
                get(3),get(1),I64Add,wrap,byte(0),i(192),I64And,i(128),I64Eq,IF,Unreachable,End,
            End,
            get(2),get(0),wrap,load(8),I64LtU,IF,
                get(3),get(2),I64Add,wrap,byte(0),i(192),I64And,i(128),I64Eq,IF,Unreachable,End,
            End,
            get(3),get(1),I64Add,get(2),get(1),I64Sub,c("velo_str_new")
        ]),
        "velo_str_compare" => (2,vec![
            get(0),wrap,load(8),set(2),get(1),wrap,load(8),set(3),
            get(0),wrap,load(0),set(0),get(1),wrap,load(0),set(1),
            BLOCK,LOOP,
                get(4),get(2),I64GeU,BrIf(1),get(4),get(3),I64GeU,BrIf(1),
                get(0),get(4),I64Add,wrap,byte(0),tee(5),get(1),get(4),I64Add,wrap,byte(0),tee(6),I64Ne,IF,
                    i(-1),i(1),get(5),get(6),I64LtU,Select,Return,
                End,
                get(4),i(1),I64Add,set(4),Br(0),
            End,End,
            get(2),get(3),I64GtU,wide,get(2),get(3),I64LtU,wide,I64Sub
        ]),
        "velo_format_word" => (2,vec![
            get(0),get(1),c("$format"),tee(2),i(448),get(2),I64Sub,c("velo_str_new")
        ]),
        "$uint" => (2,vec![
            LOOP,
                get(1),i(1),I64Sub,tee(1),wrap,get(0),i(10),I64RemU,i(48),I64Add,put_byte(0),
                get(0),i(10),I64DivU,tee(0),I64Eqz,I32Eqz,BrIf(0),
            End,get(1)
        ]),
        "$format" => (2,vec![
            get(1),i(3),I64Eq,IF,
                get(0),I64Eqz,IF,k(443),k(69),k(5),COPY,i(443),Return,End,
                k(444),k(65),k(4),COPY,i(444),Return,
            End,
            get(1),i(4),I64Eq,IF,get(0),c("$char"),Return,End,
            get(1),i(2),I64Eq,IF,get(0),c("$float"),Return,End,
            get(1),I64Eqz,get(0),i(0),I64LtS,I32And,IF,
                i(0),get(0),I64Sub,i(448),c("$uint"),i(1),I64Sub,tee(2),wrap,i(45),put_byte(0),get(2),Return,
            End,get(0),i(448),c("$uint")
        ]),
        "$char" => (1,vec![
            get(0),i(128),I64LtU,IF,k(447),get(0),put_byte(0),i(447),Return,End,
            get(0),i(2048),I64LtU,IF,i(1),set(1),i(192),set(2),
            Else,get(0),i(65536),I64LtU,IF,i(2),set(1),i(224),set(2),
            Else,i(3),set(1),i(240),set(2),End,End,
            i(448),set(3),
            LOOP,get(3),i(1),I64Sub,tee(3),wrap,get(0),i(63),I64And,i(128),I64Or,put_byte(0),
                get(0),i(6),I64ShrU,set(0),get(1),i(1),I64Sub,tee(1),I64Eqz,I32Eqz,BrIf(0),
            End,get(3),i(1),I64Sub,tee(3),wrap,get(0),get(2),I64Or,put_byte(0),get(3)
        ]),
        // Normalize and round to fifteen significant digits. Exponents outside
        // [-100,100] use e notation to keep scratch storage bounded.
        "$float" => (1,vec![
            get(0),F64ReinterpretI64,get(0),F64ReinterpretI64,F64Ne,IF,k(445),k(74),k(3),COPY,i(445),Return,End,
            get(0),F64ReinterpretI64,F64Abs,I64ReinterpretF64,tee(1),i(0x7ff0_0000_0000_0000),I64Eq,
            IF,k(444),k(77),k(4),COPY,i(444),i(445),get(0),i(0),I64LtS,Select,Return,End,
            i(448),set(2),
            get(1),I64Eqz,IF,k(447),k(48),I32Store8(addr(0)),i(447),set(2),
            Else,
                BLOCK,LOOP,get(1),F64ReinterpretI64,real(10.0),F64Lt,BrIf(1),
                    get(1),F64ReinterpretI64,real(10.0),F64Div,I64ReinterpretF64,set(1),
                    get(3),i(1),I64Add,set(3),Br(0),End,End,
                BLOCK,LOOP,get(1),F64ReinterpretI64,real(1.0),F64Ge,BrIf(1),
                    get(1),F64ReinterpretI64,real(10.0),F64Mul,I64ReinterpretF64,set(1),
                    get(3),i(1),I64Sub,set(3),Br(0),End,End,
                get(1),F64ReinterpretI64,real(1e14),F64Mul,F64Nearest,I64TruncF64U,set(1),
                get(3),i(100),I64GtS,get(3),i(-100),I64LtS,I32Or,IF,
                    get(3),i(0),I64LtS,IF,
                        i(0),get(3),I64Sub,get(2),c("$uint"),i(1),I64Sub,tee(2),wrap,i(45),put_byte(0),
                    Else,get(3),get(2),c("$uint"),set(2),End,
                    get(2),i(1),I64Sub,tee(2),wrap,i(101),put_byte(0),i(0),set(3),
                End,
                i(14),get(3),I64Sub,set(3),
                BLOCK,LOOP,get(3),i(0),I64GeS,BrIf(1),
                    get(2),i(1),I64Sub,tee(2),wrap,i(48),put_byte(0),get(3),i(1),I64Add,set(3),Br(0),
                End,End,
                BLOCK,LOOP,get(3),I64Eqz,BrIf(1),get(1),i(10),I64RemU,I64Eqz,I32Eqz,BrIf(1),
                    get(1),i(10),I64DivU,set(1),get(3),i(1),I64Sub,set(3),Br(0),
                End,End,
                get(3),I64Eqz,IF,Else,
                    LOOP,get(2),i(1),I64Sub,tee(2),wrap,get(1),i(10),I64RemU,i(48),I64Add,put_byte(0),
                        get(1),i(10),I64DivU,set(1),get(3),i(1),I64Sub,tee(3),I64Eqz,I32Eqz,BrIf(0),
                    End,get(2),i(1),I64Sub,tee(2),wrap,i(46),put_byte(0),
                End,
                get(1),get(2),c("$uint"),set(2),
            End,
            get(0),i(0),I64LtS,IF,get(2),i(1),I64Sub,tee(2),wrap,i(45),put_byte(0),End,get(2)
        ]),
        _=>return None,
    })
}
