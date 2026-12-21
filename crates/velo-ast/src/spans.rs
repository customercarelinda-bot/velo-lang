//! 缓存重定位、宏展开及声明比较共用的强类型源码区间遍历。
use crate::*;

pub trait VisitSpans {
    fn visit_spans(&mut self, f: &mut dyn FnMut(&mut Span));
}

pub fn map_spans<T: VisitSpans + ?Sized>(node: &mut T, mut f: impl FnMut(&mut Span)) {
    node.visit_spans(&mut f);
}

impl VisitSpans for Span {
    fn visit_spans(&mut self, f: &mut dyn FnMut(&mut Span)) {
        f(self);
    }
}
impl<T: VisitSpans> VisitSpans for Vec<T> {
    fn visit_spans(&mut self, f: &mut dyn FnMut(&mut Span)) {
        for value in self {
            value.visit_spans(f);
        }
    }
}
impl<T: VisitSpans> VisitSpans for Option<T> {
    fn visit_spans(&mut self, f: &mut dyn FnMut(&mut Span)) {
        if let Some(value) = self {
            value.visit_spans(f);
        }
    }
}
impl<T: VisitSpans> VisitSpans for Box<T> {
    fn visit_spans(&mut self, f: &mut dyn FnMut(&mut Span)) {
        (**self).visit_spans(f);
    }
}
impl<A: VisitSpans, B: VisitSpans> VisitSpans for (A, B) {
    fn visit_spans(&mut self, f: &mut dyn FnMut(&mut Span)) {
        self.0.visit_spans(f);
        self.1.visit_spans(f);
    }
}
macro_rules! fields {
    ($($ty:ty => $($field:ident),*;)*) => {$(
        impl VisitSpans for $ty {
            fn visit_spans(&mut self,_f:&mut dyn FnMut(&mut Span)){
                $(self.$field.visit_spans(_f);)*
            }
        }
    )*};
}
fields! {
    String => ;
    Name => span;
    GenericParam => name;
    Module => span,includes,macros,std_references,items,docs;
    Include => span;
    DocComment => span;
    MacroDef => span,name,params,body;
    Item => span,kind;
    Imported => span,name,alias;
    TypeHeader => span,name,generics,bounds;
    Field => span,name,ty;
    Variant => span,name,payload;
    Bound => span,parameter,traits;
    Method => span,function;
    Function => span,signature,body;
    Signature => span,name,generics,params,result,bounds;
    Param => span,name,ty,default;
    Type => span,kind;
    ParamType => span,ty;
    Block => span,statements;
    Stmt => span,kind;
    Pattern => span,kind;
    MatchArm => span,pattern,guard,body;
    Handler => span,pattern,body;
    Expr => span,kind;
    Argument => span,name,value;
    Stage => span,path,type_args,args;
    LambdaParam => span,name,ty;
}
macro_rules! variants {
    ($ty:ident { $($p:pat => [$($field:ident),*]),* $(,)? }) => {
        impl VisitSpans for $ty {
            fn visit_spans(&mut self,f:&mut dyn FnMut(&mut Span)){
                use $ty::*;
                match self {
                    $($p=>{$($field.visit_spans(f);)*})*
                }
            }
        }
    };
}
variants!(MacroBody{ Expr(e)=>[e], Block(b)=>[b] });
variants!(TypeKind{
    Borrow{region,inner,..}=>[region,inner],
    Const(e)=>[e],
    Named{path,args}=>[path,args],
    Function{params,result}=>[params,result]
});
variants!(StringPart{ Text(_,s)=>[s],Expr(e)=>[e] });
variants!(ItemKind{
    Comptime(body)=>[body],
    Module(n)=>[n],
    Import{path,alias}=>[path,alias],
    FromImport{path,names}=>[path,names],
    Global{name,ty,value,..}=>[name,ty,value],
    Alias{name,generics,ty}=>[name,generics,ty],
    Function(f)=>[f],
    Struct{header,fields}|Class{header,fields}=>[header,fields],
    Enum{header,variants}=>[header,variants],
    Trait{header,requirements}=>[header,requirements],
    Impl{generics,trait_ty,target,bounds,methods}=>[generics,trait_ty,target,bounds,methods]
});
variants!(PatternKind{
    Literal(_)|Wildcard=>[],
    Binding(n)=>[n],
    Constructor{path,fields}=>[path,fields]
});
variants!(StmtKind{
    Region{name,body}=>[name,body],
    LocalFunction(f)=>[f],
    Multi{targets,value,..}=>[targets,value],
    Binding{name,ty,value,..}=>[name,ty,value],
    Assign{target,value}=>[target,value],
    Expr(e)|Yield(e)|Raise(e)=>[e],
    Return(e)=>[e],
    Break|Continue=>[],
    If{branches,otherwise}=>[branches,otherwise],
    Match{value,arms}=>[value,arms],
    While{condition,body}=>[condition,body],
    For{pattern,iterable,body}=>[pattern,iterable,body],
    Loop(b)|Defer(b)|Unsafe(b)=>[b],
    Try{body,handlers}=>[body,handlers]
});
variants!(ExprKind{
    Comptime(body)=>[body],
    Literal(_)=>[], Name(n)=>[n],
    Group(e)|Propagate(e)|Unary{operand:e,..}=>[e],
    Tuple(items)|Vector(items)=>[items],
    Dictionary(pairs)=>[pairs],
    Range{start,end,..}=>[start,end],
    Comprehension{key,value,pattern,iterable,filter}=>[key,value,pattern,iterable,filter],
    Interpolated(parts)=>[parts],
    Comparison{operands,..}=>[operands],
    Binary{left,right,..}|Coalesce{left,right}=>[left,right],
    Member{object,field}|OptionalField{object,field}=>[object,field],
    Call{callee,type_args,args}=>[callee,type_args,args],
    Index{object,index}=>[object,index],
    Slice{object,start,end}=>[object,start,end],
    Lambda{params,body,..}=>[params,body],
    Pipe{input,stage}=>[input,stage]
});
