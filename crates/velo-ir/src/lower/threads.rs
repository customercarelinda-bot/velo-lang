//! 可在多个线程中同时存活的 Velo 值。Send 只要求所有权可以移动，
//! 在通过 ARC 共享同一对象时还必须排除未同步的可变别名。
use super::*;

pub(super) fn shareable(analysis: &Analysis, ty: &Ty, seen: &mut BTreeSet<String>) -> bool {
    match ty {
        Ty::Int | Ty::UInt | Ty::Float | Ty::String | Ty::Bool | Ty::Char | Ty::Unit => true,
        Ty::Named(name, args) => match name.as_str() {
            "std.net.TcpStream" | "std.net.TcpListener" | "std.net.UdpSocket" => true,
            "std.sync.Channel" | "std.sync.Mutex" | "Option" | "Result" => {
                args.iter().all(|t| shareable(analysis, t, seen))
            }
            _ => {
                let key = ty.to_string();
                let Some(def) = analysis.layouts.get(&key) else {
                    return false;
                };
                // 不透明类型没有字段定义，须由上面的显式白名单决定。
                if def.is_class || (def.fields.is_empty() && def.variants.is_empty()) {
                    return false;
                }
                if !seen.insert(key) {
                    return true;
                }
                def.fields
                    .iter()
                    .map(|(_, t)| t)
                    .chain(def.variants.values().flatten())
                    .all(|t| shareable(analysis, t, seen))
            }
        },
        _ => false,
    }
}

fn unsafe_value(ty: &Ty, span: &Span) -> Diagnostic {
    Diagnostic {
        span: span.clone(),
        message: format!("类型 {ty} 无法安全地跨线程共享 / Cannot share {ty} across threads")
            .into(),
        help: "传递不可变值，或用 Channel 和 Mutex 同步访问 / Pass immutable values or synchronize with Channel and Mutex",
    }
}

impl Builder<'_, '_> {
    /// 对实际单态化类型执行检查。取函数值也必须走同一入口，否则调用者
    /// 可通过间接调用绕过 spawn 对闭包来源的限制。
    pub(super) fn validate_thread_call(
        &self,
        f: &Instance,
        args: &[&Expr],
        span: &Span,
    ) -> Result<()> {
        let Some(symbol) = f.external.as_deref() else {
            return Ok(());
        };
        if !matches!(
            symbol,
            "velo_std_spawn" | "velo_std_channel" | "velo_std_mutex"
        ) {
            return Ok(());
        }
        for t in &f.args {
            if !shareable(self.module.analysis, t, &mut BTreeSet::new()) {
                return Err(unsafe_value(t, span));
            }
        }
        if symbol != "velo_std_spawn" {
            return Ok(());
        }
        let mut job = args.first().copied();
        while let Some(Expr {
            kind: E::Group(inner),
            ..
        }) = job
        {
            job = Some(inner);
        }
        if let Some(expr) = job {
            if let E::Lambda { body, .. } = &expr.kind {
                // 与 lambda 降级使用同一份自由变量映射，包括嵌套闭包的捕获。
                for (&at, &key) in self.inst.names.range(body.span.clone()) {
                    if let Some(v) = self.find(key) {
                        let end = self
                            .inst
                            .locals
                            .iter()
                            .find(|l| l.name.span.start == key)
                            .map_or(at, |l| at + l.name.text.len());
                        if v.mutable || v.cell {
                            return Err(Diagnostic {
                                span: at..end,
                                message:
                                    "任务不能捕获可变绑定 / A task cannot capture a mutable binding"
                                        .into(),
                                help: "使用 let 捕获独立的值，或通过 Mutex 共享状态 / Capture a let binding or share state using Mutex",
                            });
                        }
                        if !shareable(self.module.analysis, &v.ty, &mut BTreeSet::new()) {
                            return Err(unsafe_value(&v.ty, &(at..end)));
                        }
                    }
                }
                return Ok(());
            }
            if matches!(expr.kind, E::Name(_) | E::Member { .. })
                && self
                    .inst
                    .calls
                    .contains_key(&(expr.span.start, expr.span.end))
            {
                return Ok(());
            }
        }
        Err(Diagnostic {
            span: job.map_or_else(|| span.clone(), |e| e.span.clone()),
            message: "无法验证任务闭包的捕获 / Cannot verify spawn closure captures".into(),
            help: "直接调用 spawn 并传入具名函数或 lambda 表达式 / Call spawn directly with a named function or a lambda expression",
        })
    }
}
