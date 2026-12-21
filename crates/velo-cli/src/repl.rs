//! 会话只保存声明和绑定。类型检查可以看到它们，JIT 只执行本次输入。
mod input;

use input::{Continuation, Submission};
use std::io::{self, IsTerminal, Write};
use velo_ast::{Diagnostic, Language};
use velo_codegen::JitCode;
use velo_ir::{Op, ReplSlot};

#[derive(Default)]
struct Values(Vec<ReplSlot>);

impl Drop for Values {
    fn drop(&mut self) {
        for slot in self.0.iter().rev() {
            if let Some(handle) = slot.handle() {
                // SAFETY: lower_repl 给每个托管槽转交一个独立的 ARC 引用。
                unsafe { velo_rt::velo_arc_release(handle) };
            }
        }
    }
}

#[derive(Default)]
struct Session {
    declarations: String,
    bindings: String,
    values: Values,
    // 字段按声明顺序销毁，先释放所有可能保存闭包或虚表指针的值。
    code: Vec<JitCode>,
}

impl Session {
    fn submit(
        &mut self,
        text: &str,
        language: Language,
        color: bool,
        can_continue: bool,
    ) -> Result<Continuation, String> {
        let input = Submission::new(text, &self.declarations, &self.bindings)
            .map_err(|error| error.render_with("<repl>", text, language, color))?;
        let report = |errors: &[Diagnostic]| input.report(errors, language, color);
        let parsed = velo_parser::parse_recovering(&input.source);
        if !parsed.diagnostics.is_empty() {
            return Err(report(&parsed.diagnostics));
        }
        let analysis = velo_sema::analyze(&parsed.module);
        if !analysis.diagnostics.is_empty() {
            if can_continue && input.needs_type(&analysis) {
                return Ok(Continuation::Inference);
            }
            return Err(report(&analysis.diagnostics));
        }
        if input.declaration {
            self.declarations.push_str(text);
            return Ok(Continuation::Done);
        }

        let mut next = Values::default();
        let program = velo_ir::lower_repl(&analysis, input.start, &self.values.0, &mut next.0)
            .map_err(|e| report(&[e]))?;
        let frames = input.frames(&analysis);
        let code = JitCode::compile(&program, &frames)?;
        // SAFETY: 输入已通过前端检查。槽在调用期间不移动，旧代码和旧值均存活，
        // 任务在入口返回前已回收。可能通过引用逃逸的函数地址随会话保留。
        let result = unsafe { code.run() };
        if program
            .functions
            .values()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i.op, Op::FuncAddr(_)))
        {
            self.code.push(code);
        }
        result?;
        if next.0.len() > self.values.0.len() || input.moves {
            self.bindings.push_str(&input.source[input.start..]);
        }
        self.values = next;
        Ok(Continuation::Done)
    }
}

pub fn run(language: Language, color: bool) -> Result<(), String> {
    let stdin = io::stdin();
    let tty = stdin.is_terminal();
    let mut session = Session::default();
    let mut pending = String::new();
    let mut more = Continuation::Done;
    let submit = |session: &mut Session, pending: &mut String, can_continue| {
        if !pending.trim().is_empty() {
            match session.submit(pending, language, color, can_continue) {
                Ok(Continuation::Inference) => return Continuation::Inference,
                Ok(_) => {}
                Err(err) => eprintln!("{}", err.trim_end()),
            }
        }
        pending.clear();
        Continuation::Done
    };
    velo_rt::set_program_args(Vec::new());
    loop {
        if tty {
            print!("{}", if pending.is_empty() { ">>> " } else { "... " });
            io::stdout().flush().map_err(|e| e.to_string())?;
        }
        let mut line = String::new();
        if stdin.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            submit(&mut session, &mut pending, false);
            break;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if more != Continuation::Literal && line.trim() == ":cancel" {
            pending.clear();
            more = Continuation::Done;
            continue;
        }
        if (more == Continuation::Block && input::ends_block(line))
            || (more == Continuation::Inference
                && (line.trim().is_empty() || line.starts_with(':')))
        {
            more = submit(&mut session, &mut pending, false);
        }
        if pending.is_empty() {
            match line.trim() {
                ":quit" | ":q" | ":exit" | "exit()" | "quit()" => break,
                ":reset" => {
                    session = Session::default();
                    continue;
                }
                ":help" => {
                    println!("{}", language.select(
                        "空行提交缩进块，:cancel 取消输入，:reset 清空会话，:quit 退出。 / End a block with a blank line. :cancel discards the input, :reset clears the session, :quit exits."
                    ));
                    continue;
                }
                "" => continue,
                s if s.starts_with('#') => continue,
                _ => {}
            }
        }
        pending.push_str(line);
        pending.push('\n');
        more = input::continuation(&pending);
        if more == Continuation::Done {
            more = submit(&mut session, &mut pending, true);
        }
    }
    Ok(())
}
