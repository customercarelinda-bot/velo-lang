use super::*;
use velo_ext::{archive,img::Image,save::SaveFile};

pub fn seeds(t:Target,dir:&Path)->Result<(usize,Vec<Vec<u8>>)>{
    let mut bytes=Vec::new();
    let text=match t{
        Target::Frontend=>{
            bytes.push(vec![0xff,0xf0,0x80,0x80,0xec,0xbf,0,0x80]);
            let mut deep=String::new();
            for n in 0..200{deep+=&format!("{}if true:\n","    ".repeat(n))}
            deep+=&format!("{}print(0)\n","    ".repeat(200));
            vec![deep,"fn main():\n    print(f\"{{汉🙂 {1 + 4}\")\n".into(),"macro wrap(expr) = ((".into(),
                "name = r\"\"\"未闭合\n".into(),"(".repeat(5000),"let x = 1".to_string()+&" + 1".repeat(5000),
                "x = 0\nprint(x)\n".into(),"@derive(Debug)\nstruct A:\n    hp: Int\n".into(),
                "if \"\\u{D800}\" not in [\"abc\"]:\n    print(1)\n".into()]
        }
        Target::Sema=>vec![
            "fn grow[T](arg: T):\n    grow([arg])\nfn main():\n    grow(1)\n".into(),
            "@noarc fn main():\n    var n = 1\n    let a = ref mut n\n    let b = ref n\n    print(a + b)\n".into(),
            "comptime fn hang() -> Int:\n    while true:\n        continue\n    return 0\nconst X = hang()\nfn main():\n    print(X)\n".into(),
            "struct R:\n    child: R\nfn main():\n    print(1)\n".into(),
            "fn main():\n    let a = 1".to_owned()+&".x".repeat(250),
            "fn main():\n    print(1".to_owned()+&" + 1".repeat(250)+")\n",
            "type A = B\ntype B = A\nfn f(x: A):\n    print(0)\n".into(),
            "macro m(x) = m!(x)\nfn main():\n    print(m!(1))\n".into(),
            "@noarc fn main():\n    region pool:\n        let a = pool.alloc([2, 3])\n        print(a[0])\n".into()],
        Target::Opt=>vec![loop_case(8,3,9,4),loop_case(0,9,8,1),
            "fn sum(n: Int, a: Int) -> Int:\n    if n < 1:\n        return a\n    return sum(n - 1, a + n)\nfn main():\n    print(sum(20, 0))\n".into(),
            "fn main():\n    var data = [0] * 30\n    for i in 0..data.len():\n        data[i] = i + 5\n    print(data[1])\n".into(),
            include_str!("../../examples/phase42/soa.vl").into(),
            include_str!("../../examples/phase42/syntax.vl").into()],
        Target::Wasm=>["Int","f64","i32","Bool","Vec[Int]","String","Option[Int]","(Int, Int)","f32"].iter().map(|ty|
            format!("@export(\"compute\")\nfn identity(n: {ty}) -> {ty}:\n    return n\nfn main():\n    print(42)\n")).collect(),
        Target::Gpu=>["4, 1, 1","0, 1, 1","1, 256, 256","-2, 4, 8","4294967295, 4294967295, 32","16, 16, 1"].iter()
            .map(|x| format!("@kernel(workgroup = [{x}])\nfn scale(mut a: Buffer[f32]):\n    let i = gpu.global_id().x\n    if i < a.len():\n        a[i] = a[i] * 2.0\n"))
            .chain(["@kernel\nfn bad():\n    if gpu.global_id().x == 0:\n        gpu.barrier()\n".into(),
                "@kernel\nfn recur():\n    recur()\n".into(),"@kernel\nfn f(v: vec4):\n    print(v)\n".into()]).collect(),
        Target::Ext=>{
            let path=dir.join("seed.png");
            Image::new(2,2,0x33ff00ff)?.save(path.to_str().ok_or("UTF-8 temp directory")?)?;
            let source=dir.join("archive");fs::create_dir_all(&source)?;
            fs::write(source.join("a.txt"),"hello")?;
            let zip=dir.join("seed.zip");archive::compress(&source,&zip)?;
            let save=SaveFile::new("seed",dir.to_str().ok_or("UTF-8 temp directory")?)?;
            save.save("level-5","")?;
            let good=vec![fs::read(path)?,b"name,hp\nship,3\n".to_vec(),fs::read(zip)?,br#"{"level":5}"#.to_vec(),fs::read(save.path())?];
            for (kind,payload) in good.into_iter().enumerate(){
                let mut packet=vec![kind as u8];packet.extend(payload);
                bytes.push(packet.clone());packet.truncate((packet.len()/2).max(1));bytes.push(packet);
            }
            bytes.extend([b"\x01x,y\n\xff,z".to_vec(),[vec![3],vec![b'[';4096]].concat(),b"\x02PK\x03\x04".to_vec()]);
            vec![]
        }
    };
    bytes.extend(text.into_iter().map(String::into_bytes));
    Ok((bytes.len(),bytes))
}

fn loop_case(n:i64,m:i64,k:i64,c:i64)->String{
    format!("fn mix(i: Int) -> Int:\n    if i % {m} == 0:\n        return i * {k}\n    return i - {c}\nfn main():\n    var s = 0\n    for i in 0..{n}:\n        s = s + mix(i)\n    print(s)\n")
}
pub fn mutate(t:Target,b:&mut Vec<u8>,r:&mut fastrand::Rng,round:usize){
    // Preserve enough grammar to reach late passes. Random bit edits alone
    // mostly exercise the parser's first error instead of the selected API.
    if round%2==0 {
        let n=r.u32(1..=256);
        let example=match t{
            Target::Sema=>{
                let body=match r.u8(0..4) {
                    0=>format!("let data = [{n}, 1]\n    let alias = move data\n    print(data.len())"),
                    1=>format!("var a = {n}\n    let reader = ref a\n    let writer = ref mut a\n    print(reader)"),
                    2=>format!("let a = [{n}, 2]\n    print(a[0])"),
                    _=>format!("let x = {n}\n    let writer = ref mut x\n    print(x)")
                };
                Some(format!("@noarc fn main():\n    {body}\n"))
            }
            Target::Gpu=>{
                let len=if r.bool(){n}else{r.u32(0..=1024)};
                let side=if r.bool(){1}else{r.u32(1..=10)};
                let ty=if r.bool(){"i32"}else{"u32"};
                Some(format!("@kernel(workgroup = [{len}, {side}, 1])\nfn step(mut a: Buffer[{ty}]):\n    let i = gpu.global_id().x\n    if i < a.len():\n        a[i] = a[i] + {n}\n"))
            }
            Target::Wasm=>{
                let ty=["i64","f64","Bool","i32","UInt","String","Vec[Int]"][r.usize(0..7)];
                let name=["op","_start","memory","calc","velo_input","例"][r.usize(0..6)];
                Some(format!("@export(\"{name}\")\nfn entry(v: {ty}) -> {ty}:\n    return v\nfn main():\n    print({n})\n"))
            }
            Target::Frontend=>Some(format!("fn main():\n    print({}123{})\n","(".repeat(n as usize),")".repeat(r.usize(0..=n as usize)))),
            _=>None,
        };
        if let Some(source)=example{ *b=source.into_bytes();return }
    }
    if t==Target::Opt && round%2==0{
        *b=loop_case(r.i64(0..256),r.i64(1..17),r.i64(0..1024),r.i64(1..1000)).into_bytes();return
    }
    if t==Target::Frontend && round%5==0 {
        b.resize(r.usize(1..4096),0);r.fill(b);return
    }
    const TOKENS:&[&str]=&["    ","\n","{","=>","x","]",":","(",")","-1","0","?","in ","true","@kernel","mut ","Ω","\"\"\"","1e999","\\u{","@noarc","ref ","@soa","9223372036854775808"];
    let start=usize::from(t==Target::Ext);
    for _ in 0..r.usize(1..=4){
        if b.len()<=start {b.push(r.u8(..));}
        let i=r.usize(start..b.len());
        let end=(i+r.usize(1..=16)).min(b.len());
        match r.u8(0..7){
            0=>b[i]^=1<<r.u8(0..8),
            1=>{b.drain(i..end);},
            2=>b.insert(i,r.u8(..)),
            3=>{let at=r.usize(start..=b.len()-(end-i));b.copy_within(i..end,at)},
            4=>b[i]=b'0'+r.u8(0..10),
            _=>{b.splice(i..i,TOKENS[r.usize(..TOKENS.len())].bytes());}
        }
    }
    b.truncate(96*1024);
}
