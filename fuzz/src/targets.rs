use super::*;
use velo_ir::{OptLevel,Term};
use velo_wasm::{ValType,Mode};

fn diag(layer:&str,msg:&str)->Result<String>{
    if msg.trim().is_empty(){return Err(format!("empty diagnostic at {layer}").into())}
    Ok(format!("err {layer} {}",msg.chars().take(96).collect::<String>()))
}
fn file(data:&[u8])->Result<String>{
    use velo_ext::{archive,table,img::Image,save::SaveFile};
    let Some((&kind,b))=data.split_first() else{return diag("ext","missing format")};
    let result=match kind%5 {
        0=>{fs::write("asset.png",b)?; Image::open("asset.png").map(|im|format!("png {}x{}",im.width(),im.height()))}
        1=>table::read_csv(b).map(|table|format!("csv {} {}",table.headers().len(),table.len())).map_err(|e|e.to_string()),
        2=>{fs::write("asset.zip",b)?;archive::read_bytes(Path::new("asset.zip"),"a.txt").map(|v|format!("zip {}",v.len())).map_err(|e|e.to_string())}
        3=>serde_json::from_slice::<serde_json::Value>(b).map(|v|format!("json {}",v.is_object())).map_err(|e|e.to_string()),
        _=>{let file=SaveFile::new("fuzz",".")?;fs::write(file.path(),b)?;file.load("").map(|s|format!("save {}",s.len()))}
    };
    match result{Ok(value)=>Ok(format!("ok {value}")),Err(msg)=>diag(&format!("ext-{kind}"),&msg)}
}
pub fn check(t:Target,b:&[u8])->Result<String>{
    if t==Target::Ext{return file(b)}
    let src=String::from_utf8_lossy(b);
    let lex=velo_lexer::lex(&src);
    let mut tokens=BTreeSet::new();
    for token in &lex.tokens {
        if src.get(token.span.clone()).is_none(){return Err(format!("invalid token range {:?}",token.span).into())}
        tokens.insert(format!("{:?}",token.kind));
    }
    let parsed=velo_parser::parse_recovering(&src);
    if t==Target::Frontend{
        let header=velo_parser::parse_header_at(&src,0);
        let expr=velo_parser::parse_expression(&src);
        let mut path=String::new();
        for d in lex.diagnostics.iter().chain(&parsed.diagnostics).chain(&header.diagnostics){
            if d.message.is_empty()||src.get(d.span.clone()).is_none(){return Err(format!("bad diagnostic {:?}",d).into())}
            if path.is_empty(){path=diag("frontend",&d.message)?}
        }
        let state=if parsed.diagnostics.is_empty()&&lex.diagnostics.is_empty()&&std::str::from_utf8(b).is_ok(){"ok"}else{"err"};
        return Ok(format!("{state} {tokens:?} {} {} {path}",parsed.module.items.len(),expr.is_ok()))
    }
    if let Some(d)=parsed.diagnostics.first(){return diag("parse",&d.message)}
    let a=velo_sema::analyze(&parsed.module);
    if let Some(d)=a.diagnostics.first(){return diag("sema",&d.message)}
    if t==Target::Sema{return Ok(format!("ok sema {} {} {}",a.layouts.len(),a.instances.len(),a.constants.len()))}
    if t==Target::Gpu{
        if a.kernels.is_empty(){return Ok("ok no-kernels".into())}
        let mut n=0;
        for k in a.kernels.values(){
            let shader=velo_gpu::compile(&k.ir)?;
            if !shader.wgsl.contains("@compute")||shader.spirv.first()!=Some(&0x07230203){return Err("invalid shader output".into())}
            n+=shader.spirv.len();
            let mut malformed=k.ir.clone();
            malformed.workgroup[0]=0;
            if velo_gpu::compile(&malformed).is_ok(){return Err("zero workgroup accepted by GPU encoder".into())}
        }
        return Ok(format!("ok shader {n}"))
    }
    let p=match velo_ir::lower_program(&a){Ok(p)=>p,Err(d)=>return diag("lower",&d.message)};
    velo_opt::verify(&p)?;
    if t==Target::Opt{
        let mut shapes=Vec::new();
        for (level,lto,unchecked) in [(OptLevel::O2,false,false),(OptLevel::O3,false,false),(OptLevel::O3,true,true)] {
            let mut ir=p.clone();
            let options=velo_opt::Options{lto,verify_each:true,unchecked_bounds:unchecked,native_regions:true,..Default::default()};
            velo_opt::optimize_with_options(&mut ir,level,options)?;
            velo_opt::verify(&ir)?;
            shapes.push(ir.functions.values().flat_map(|f|&f.blocks).map(|b|b.insts.len()).sum::<usize>());
        }
        // Negative control: a new phi argument with no corresponding block parameter.
        if let Some(f)=p.functions.get("main"){
            let mut bad=p.clone();
            let func=bad.functions.get_mut("main").unwrap();
            func.blocks[0].term=Term::Jump(0,vec![f.next_value]);
            if velo_opt::verify(&bad).is_ok(){return Err("invalid phi edge accepted".into())}
        }
        return Ok(format!("ok opt {shapes:?}"))
    }
    let mut types=BTreeMap::new();
    for name in a.exports.keys() {
        let f=a.instances.get(name).ok_or("unresolved export")?;
        let val=|ty:&velo_sema::Ty| if *ty==velo_sema::Ty::Float{ValType::F64}else{ValType::I64};
        types.insert(name.clone(),(f.params.iter().map(|(_,ty)|val(ty)).collect(),(f.result!=velo_sema::Ty::Unit).then(||val(&f.result))));
    }
    let mut size=0;
    for mode in [Mode::Wasi,Mode::Browser]{
        let bytes=match velo_wasm::lower_typed(&p,mode,&a.exports,&types){
            Ok(b)=>b,Err(e)=>return diag("wasm",&e)
        };
        velo_wasm::validate(&bytes,false)?; size+=bytes.len();
        let mut bad=types.clone();
        if let Some((_,(args,_)))=bad.iter_mut().next(){
            args.push(ValType::V128);
            if velo_wasm::lower_typed(&p,mode,&a.exports,&bad).is_ok(){return Err("invalid export ABI accepted".into())}
        }
    }
    Ok(format!("ok wasm {size}"))
}
