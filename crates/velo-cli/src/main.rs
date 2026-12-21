//! check、run 和 build 共用包加载、静态检查和 SSA 降级。

use velo_cli::{formatter, manifest};
mod bench;
mod bundle;
mod gpu;
mod hot;
mod package;
mod pch;
mod pkg;
mod profile;
mod project;
mod repl;
mod runner;
mod targets;

use clap::{Parser, Subcommand, ValueEnum};
use std::{fs, io::IsTerminal, num::NonZeroUsize, path::PathBuf, process::ExitCode, time::Instant};
use velo_ast::{Diagnostic, Language};
use velo_ir::OptLevel;

#[derive(Parser)]
#[command(
    name = "velo",
    version,
    about = "Velo 编程语言工具",
    after_help = "示例\n  velo new hello\n  velo run hello -- --name Ada\n  velo test hello -j 4\n  velo build hello -O3"
)]
struct Cli {
    /// 诊断语言
    #[arg(long, global = true, value_enum, default_value = "zh")]
    lang: Lang,
    /// 彩色诊断，默认检测标准错误终端
    #[arg(long, global = true, value_enum, default_value = "auto")]
    color: clap::ColorChoice,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum Lang {
    Zh,
    En,
}

#[derive(Subcommand)]
enum Command {
    /// 打包桌面单文件游戏，或导出可静态托管的 WebAssembly 游戏
    Bundle(bundle::Options),
    /// 列出目标，或安装及验证目标运行时。
    Target {
        #[command(subcommand)]
        command: targets::Manage,
    },
    /// 生成确定性数据，校验输出并比较优化前后的原生性能
    Bench(bench::Options),
    /// 在原生 JIT 上采集调用栈并保存离线火焰图
    Profile {
        #[command(flatten)]
        frontend: project::Frontend,
        #[arg(default_value = ".", value_name = "FILE|PROJECT")]
        file: PathBuf,
        #[arg(long, value_enum, default_value = "sample")]
        mode: profile::Mode,
        #[arg(short = 'o', long, default_value = "flamegraph.html")]
        output: PathBuf,
        /// 默认保留函数边界，更高等级可能内联调用
        #[arg(short='O', long="opt-level", default_value="0", value_name="0|1|2|3", value_parser=parse_opt_level)]
        level: OptLevel,
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// 新建带清单、可运行入口和测试的项目
    New {
        #[arg(value_name = "PROJECT_NAME")]
        path: PathBuf,
    },
    /// 通过 Cranelift 即时编译到内存并运行
    Run {
        #[command(flatten)]
        frontend: project::Frontend,
        /// 保留游戏窗口，在帧边界热更新代码、关卡、纹理和音频
        #[arg(long)]
        hot_reload: bool,
        #[arg(default_value = ".", value_name = "FILE|PROJECT")]
        file: PathBuf,
        /// 双横线之后的参数传给 Velo 的 std.cli
        #[arg(last = true)]
        args: Vec<String>,
        /// 中端优化等级
        #[arg(short='O', long="opt-level", default_value="0", value_name="0|1|2|3", value_parser=parse_opt_level)]
        level: OptLevel,
    },
    /// 构建本机、跨平台原生或 WebAssembly 产物
    Build {
        /// 本机极速预设：-O3 --lto -C target-cpu=native --unchecked-bounds。仅用于已验证下标的程序，越界可能损坏内存。
        #[arg(long)]
        fast: bool,
        /// 写入原生调试符号和源码断点。原生 -O0 默认启用
        #[arg(short = 'g', long, conflicts_with = "no_debug")]
        debug: bool,
        /// 关闭 -O0 默认的调试信息
        #[arg(long)]
        no_debug: bool,
        /// windows-x86_64、linux-x86_64、macos-arm64、wasm32-wasi、wasm32-wasip2 或 wasm32-browser
        #[arg(long, value_name = "TRIPLE")]
        target: Option<targets::Target>,
        /// 仅生成原生目标文件，跳过链接
        #[arg(long, alias = "emit-obj", conflicts_with = "emit_web_glue")]
        emit_object: bool,
        /// 附带可离线打开的 HTML 与包含浏览器模块的 JavaScript
        #[arg(long)]
        emit_web_glue: bool,
        /// 显示各阶段耗时、查询命中率和重编译的函数
        #[arg(long)]
        timings: bool,
        #[command(flatten)]
        frontend: project::Frontend,
        #[arg(default_value = ".", value_name = "FILE|PROJECT")]
        file: PathBuf,
        /// 可执行程序的输出路径，目标文件保存在同一目录
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
        /// 将优化前后的 Velo SSA 分别写入 .before.ir 和 .after.ir
        #[arg(long)]
        emit_ir: bool,
        /// 将本次构建传给 Cranelift 的 IR 写入 .clif
        #[arg(long)]
        emit_clif: bool,
        /// 将 Cranelift 本机汇编清单保存为与输出程序同名的 .s 文件
        #[arg(long)]
        emit_asm: bool,
        /// 将每个已验证的 GPU 内核保存为独立 .wgsl 文件
        #[arg(long)]
        emit_wgsl: bool,
        /// 将每个已验证的 GPU 内核保存为独立 SPIR-V 二进制文件
        #[arg(long)]
        emit_spirv: bool,
        /// 在合并后的全程序 SSA 上进行跨模块优化
        #[arg(long)]
        lto: bool,
        /// 生成带原子计数器的程序，正常结束时写入当前目录的 velo.profdata
        #[arg(long, conflicts_with = "pgo_use")]
        pgo_gen: bool,
        /// 使用同一程序生成的性能画像指导内联和基本块布局
        #[arg(long, value_name = "PATH")]
        pgo_use: Option<PathBuf>,
        /// 中端和机器码优化等级
        #[arg(short='O', long="opt-level", default_value="2", value_name="0|1|2|3", value_parser=parse_opt_level)]
        level: OptLevel,
    },
    /// 编译并运行每个带 @test 的无参数函数
    Test {
        /// 提取并运行 ### 文档中带 @test 标记的 Velo 代码块
        #[arg(long)]
        doc: bool,
        #[arg(long, hide = true, requires = "doc")]
        doc_stdin: bool,
        #[command(flatten)]
        frontend: project::Frontend,
        #[arg(default_value = ".", value_name = "FILE|PROJECT")]
        file: PathBuf,
        /// 按测试的完整名称筛选，如 math.addition
        #[arg(long)]
        exact: Option<String>,
        /// 测试并行度，默认使用系统可用逻辑处理器数
        #[arg(short = 'j', long)]
        jobs: Option<NonZeroUsize>,
        #[arg(short='O', long="opt-level", default_value="0", value_name="0|1|2|3", value_parser=parse_opt_level)]
        level: OptLevel,
    },
    /// 生成项目、头文件和内置标准库的离线 API 文档
    Doc {
        #[arg(default_value = ".", value_name = "FILE|PROJECT|std")]
        path: PathBuf,
        #[arg(short, long, default_value = "target/doc")]
        output: PathBuf,
        /// 生成后使用系统默认浏览器打开
        #[arg(long)]
        open: bool,
        /// 只包含指定输入，不额外加入内置标准库
        #[arg(long)]
        no_std: bool,
    },
    /// 格式化文件或项目，保留注释和字面量
    Fmt {
        #[arg(default_value = ".", value_name = "FILE|PROJECT")]
        path: PathBuf,
        /// 从标准输入接收单个未保存文档，仅将排版结果写入标准输出
        #[arg(long, conflicts_with_all = ["path", "check"])]
        stdin: bool,
        /// 仅报告需要格式化的文件，有差异时返回非零退出码
        #[arg(long)]
        check: bool,
    },
    /// 启动支持多行输入和持久绑定的原生 JIT 交互终端
    Repl,
    /// 检查整个包的词法、语法和静态语义
    Check {
        /// 显示各阶段耗时、查询命中率和重检查的函数
        #[arg(long)]
        timings: bool,
        #[command(flatten)]
        frontend: project::Frontend,
        #[arg(default_value = ".", value_name = "FILE|PROJECT")]
        file: PathBuf,
        /// 打印带有源码字节范围的语法树
        #[arg(long)]
        ast: bool,
        /// 打印常量、推导类型、实例化函数、类型布局和逃逸标记
        #[arg(long)]
        sema: bool,
        /// 显示经过验证的 SSA 基本块、指令和终结符
        #[arg(long)]
        ir: bool,
        /// 查看指定中端优化等级下的 IR
        #[arg(short='O', long="opt-level", default_value="0", value_name="0|1|2|3", value_parser=parse_opt_level)]
        level: OptLevel,
    },
    /// 解析、管理或发布项目依赖与 velo.lock
    Pkg(pkg::Options),
}

fn parse_opt_level(value: &str) -> Result<OptLevel, String> {
    match value {
        "0" => Ok(OptLevel::O0),
        "1" => Ok(OptLevel::O1),
        "2" => Ok(OptLevel::O2),
        "3" => Ok(OptLevel::O3),
        _ => Err("支持的优化等级为 -O0、-O1、-O2 和 -O3 / Use -O0, -O1, -O2 or -O3".into()),
    }
}

fn decode_source(
    name: &str,
    bytes: Vec<u8>,
    language: Language,
    color: bool,
) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|error| {
        let start = error.utf8_error().valid_up_to();
        let preview = String::from_utf8_lossy(error.as_bytes());
        Diagnostic {
            span: start..start + char::REPLACEMENT_CHARACTER.len_utf8(),
            message: "源文件含有无效的 UTF-8 字节 / Invalid UTF-8 in source file".into(),
            help: "将文件转换为 UTF-8 编码后重试 / Save the file as UTF-8 and retry",
        }
        .render_with(name, &preview, language, color)
    })
}

fn execute(mut cli: Cli) -> Result<(), String> {
    // Resolve the preset before @cfg, cache keys, debug defaults and target
    // validation so all four options reach exactly the same pipeline.
    if let Command::Build {
        fast: true,
        frontend,
        level,
        lto,
        ..
    } = &mut cli.command
    {
        *level = OptLevel::O3;
        *lto = true;
        frontend.fast_native();
    }
    let language = match cli.lang {
        Lang::Zh => Language::Chinese,
        Lang::En => Language::English,
    };
    let color = match cli.color {
        clap::ColorChoice::Always => true,
        clap::ColorChoice::Never => false,
        clap::ColorChoice::Auto => {
            std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none()
        }
    };
    let start = Instant::now();
    let (path, level, frontend) = match &cli.command {
        Command::Bundle(options) => (&options.project, OptLevel::O3, &options.frontend),
        Command::Target { command } => return command.execute(),
        Command::Bench(options) => return bench::run(options),
        Command::Repl => return repl::run(language, color),
        Command::New { path } => return project::new(path),
        Command::Fmt { stdin: true, .. } => {
            use std::io::{Read, Write};
            let mut bytes = Vec::new();
            std::io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            let source = decode_source("<stdin>", bytes, language, color)?;
            let text = formatter::format("<stdin>", &source, language, color)?;
            return std::io::stdout()
                .write_all(text.as_bytes())
                .map_err(|e| e.to_string());
        }
        Command::Fmt { path, check, .. } => return project::format(path, *check, language, color),
        Command::Pkg(options) => return pkg::run(options),
        Command::Doc {
            path,
            output,
            open,
            no_std,
        } => {
            let site = velo_doc::generate(&velo_db::VeloDb::new(), path, output, !no_std)?;
            println!(
                "{} modules, {} items, {} doc tests  {}",
                site.modules,
                site.items,
                site.tests,
                site.index.display()
            );
            if *open {
                velo_doc::open(&site.index)?;
            }
            return Ok(());
        }
        Command::Test {
            doc,
            doc_stdin,
            file,
            exact,
            jobs,
            level,
            frontend,
        } => {
            if *doc_stdin {
                // A synthetic example has no on-disk entry. Locate its real
                // project at the containing directory to preserve imports.
                let base = file.parent().filter(|p| p.is_dir()).unwrap_or(file);
                let mut input = project::Input::open(base, frontend, *level)?;
                input.path = file.clone();
                return runner::example(&input, *level, language, color);
            }
            let input = project::Input::open(file, frontend, *level)?;
            return runner::run(
                &input,
                exact.as_deref(),
                *jobs,
                *level,
                language,
                color,
                *doc,
            );
        }
        Command::Profile {
            file,
            level,
            frontend,
            ..
        }
        | Command::Run {
            file,
            level,
            frontend,
            ..
        }
        | Command::Build {
            file,
            level,
            frontend,
            ..
        }
        | Command::Check {
            file,
            level,
            frontend,
            ..
        } => (file, *level, frontend),
    };
    let mut input = project::Input::open(path, frontend, level)?;
    if let Some(target) = targets::selected(&cli.command)? {
        target.configure(&mut input.cfg);
    }
    if matches!(
        cli.command,
        Command::Build { .. } | Command::Check { .. } | Command::Bundle(_)
    ) {
        input.enable_disk_cache();
    }
    let result = compile(&cli.command, &input, level, language, color, start);
    if matches!(
        cli.command,
        Command::Build { timings: true, .. } | Command::Check { timings: true, .. }
    ) {
        print!(
            "{}Total {:.3} ms\n",
            input.db.timings(),
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    result
}

fn compile(
    command: &Command,
    input: &project::Input,
    level: OptLevel,
    language: Language,
    color: bool,
    start: Instant,
) -> Result<(), String> {
    let frontend = &input.frontend;
    let file = input.entry()?;
    if input.is_root()
        && file.is_file()
        && matches!(
            command,
            Command::Check {
                ast: false,
                sema: false,
                ir: false,
                ..
            }
        )
    {
        return input.visit_targets(language, color, |_, _, _| Ok(()));
    }
    let (mut package, analysis) = input.analyze(file, language, color)?;
    if let Command::Build {
        emit_wgsl,
        emit_spirv,
        output,
        pgo_use,
        ..
    } = command
    {
        if *emit_wgsl || *emit_spirv {
            let only_shaders =
                !analysis.instances.contains_key("main") && analysis.exports.is_empty();
            let base = match output {
                Some(path) => path.clone(),
                None => input.output()?,
            };
            gpu::emit(
                &analysis,
                &base,
                *emit_wgsl,
                *emit_spirv,
                only_shaders,
                pgo_use.as_deref(),
            )?;
            if only_shaders {
                return Ok(());
            }
        }
    }
    let mut target = targets::selected(command)?;
    if target.is_none() && !analysis.exports.is_empty() && matches!(command, Command::Build { .. })
    {
        target = Some(targets::Target::host()?);
    }
    if matches!(command, Command::Run { .. })
        && !analysis.instances.contains_key("main")
        && !analysis.exports.is_empty()
    {
        return Err("运行程序需要入口 / Add fn main() or use velo build for a library".into());
    }
    if let Command::Check { ast, sema, ir, .. } = command {
        if *ast {
            println!("{:#?}", package.module);
        }
        if *sema {
            print_analysis(&analysis);
        }
        if !ir {
            return Ok(());
        }
        for (name, device) in &analysis.kernels {
            println!("Device IR {name} {:#?}", device.ir);
        }
        if !analysis.kernels.is_empty()
            && !analysis.instances.contains_key("main")
            && analysis.exports.is_empty()
        {
            return Ok(());
        }
    }
    if matches!(
        target,
        Some(targets::Target::Wasi | targets::Target::Preview2 | targets::Target::Browser)
    ) {
        if let Some((&(start, end), _)) = analysis
            .instances
            .values()
            .flat_map(|f| &f.plans)
            .find(|(_, p)| p.dispatch.is_some())
        {
            return Err(package.render(&[Diagnostic {
                span:start..end,
                message:"当前 Wasm 目标没有原生 GPU 运行时 / Native GPU dispatch is unavailable on Wasm".into(),
                help:"请选择原生目标，或用 @cfg 排除宿主 GPU 调用 / Choose a native target or guard GPU calls with @cfg",
            }], language, color));
        }
    }
    let native = matches!(target, None | Some(targets::Target::Native(_)));
    let debug = match command {
        Command::Build { debug: true, .. } if !native => {
            return Err("调试信息仅适用于原生目标 / Select a native target for -g".into());
        }
        Command::Build {
            debug, no_debug, ..
        } => native && (*debug || !no_debug && level == OptLevel::O0),
        _ => false,
    };
    let mut program = if debug {
        input
            .db
            .lower_debug(&analysis, "main", &package.debug_locations())
    } else {
        input.db.lower_ir(&analysis, "main")
    }
    .map_err(|error| package.render(&[error], language, color))?;
    let mut options = frontend.optimizations();
    // The compact ELF and Wasm sysroots have distinct allocation ABIs.
    options.native_regions = target.is_none();
    if let Some(t) = target {
        t.validate_options(command, frontend.cpu())?;
    }
    let mut training = None;
    let mut feedback = None;
    let mut listings = velo_codegen::Listings::default();
    let mut source_map = None;
    if let Command::Build {
        lto,
        pgo_gen,
        pgo_use,
        emit_ir,
        emit_clif,
        emit_asm,
        ..
    } = command
    {
        options.lto = *lto;
        let baseline = if debug && (*pgo_gen || pgo_use.is_some()) {
            Some(
                input
                    .db
                    .lower_ir(&analysis, "main")
                    .map_err(|e| package.render(&[e], language, color))?,
            )
        } else {
            None
        };
        if *pgo_gen {
            training = Some(velo_opt::pgo::instrument_with_baseline(
                &mut program,
                baseline.as_ref(),
            )?);
        } else if let Some(path) = pgo_use {
            let profile =
                fs::File::open(path).map_err(|e| format!("{}: {e}", project::label(path)))?;
            feedback=Some(velo_opt::pgo::apply_with_baseline(&mut program,profile,baseline.as_ref()).map_err(|e|
                format!("{}: {e}。请用当前源码重新构建并运行 --pgo-gen / Rebuild and run with --pgo-gen",project::label(path)))?);
        }
        listings = velo_codegen::Listings::new(*emit_clif, *emit_asm);
        if *emit_ir {
            let frames = package.source_map(&analysis, &program);
            listings.capture_ir(&program, level, &frames);
            source_map = Some(frames);
        }
    }
    let before = program.functions.len();
    // Inlining, TCO and loop cloning can destroy the one-to-one source step
    // boundaries. Keep the requested backend machine optimization level.
    let midlevel = if debug { OptLevel::O0 } else { level };
    input.db.optimize_ir(
        &analysis,
        &mut program,
        midlevel,
        options,
        feedback.as_ref(),
    )?;
    match command {
        Command::Bundle(opts) => {
            bundle::emit(opts, input, &program, |path| {
                let frames = package.source_map(&analysis, &program);
                let bytes = input.db.codegen_unit(
                    &analysis,
                    &program,
                    &mut listings,
                    velo_db::NativeBuild {
                        level,
                        frames: &frames,
                        cpu: frontend.cpu(),
                        training: None,
                    },
                )?;
                velo_codegen::link_game(path, bytes)
            })?;
        }
        Command::Profile {
            mode, output, args, ..
        } => {
            velo_rt::set_program_args(args.clone());
            let sources = package.source_map(&analysis, &program);
            let frames = program
                .functions
                .keys()
                .map(|symbol| {
                    sources
                        .get(symbol)
                        .cloned()
                        .unwrap_or_else(|| velo_rt::Frame {
                            function: symbol.clone(),
                            file: project::label(file),
                            line: 1,
                            column: 1,
                        })
                })
                .collect::<Vec<_>>();
            velo_ir::instrument_calls(&mut program);
            let code = velo_codegen::JitCode::compile_for_cpu(&program, &sources, frontend.cpu())?;
            // SAFETY: JIT code comes from verified Velo IR and remains alive
            // until the main function and all spawned tasks have completed.
            profile::record(*mode, output, file, &frames, || unsafe { code.run() })?;
        }
        Command::Check { .. } => println!("{program:#?}"),
        Command::Run { args, hot_reload, .. } => {
            velo_rt::set_program_args(args.clone());
            let frames = package.source_map(&analysis, &program);
            if *hot_reload {
                return hot::run(input, level, language, color, &program, &frames, &mut package);
            }
            // SAFETY: 只执行从已通过语义检查的包降级并验证的 IR，不接受外部原始 IR。
            unsafe {
                velo_codegen::run_jit_for_cpu(&program, &frames, frontend.cpu())?;
            }
        }
        Command::Build {
            output, pgo_use, ..
        } => {
            let mut path = match output {
                Some(path) => path.clone(),
                None => input.output()?,
            };
            if let Some(t) = target {
                path = t.output(
                    &path,
                    output.is_some(),
                    command,
                    program.functions.contains_key("main"),
                )?;
            } else if cfg!(windows) && path.extension().is_none() {
                path.set_extension("exe");
            }
            if let Some(profile) = pgo_use {
                // Protect renamed profiles too, including relative paths and symlinks.
                let profile = profile.canonicalize().map_err(|e| e.to_string())?;
                let object = path.with_extension(velo_codegen::OBJECT);
                if [path.clone(), object]
                    .into_iter()
                    .chain(debug.then(|| path.with_extension("pdb")))
                    .chain(listings.files().map(|(_, ext, _)| path.with_extension(ext)))
                    .any(|artifact| artifact.canonicalize().is_ok_and(|p| p == profile))
                {
                    return Err(
                        "输出路径会覆盖性能画像 / Output would overwrite the PGO profile".into(),
                    );
                }
            }
            if path == file
                || path.extension().and_then(|s| s.to_str()).is_some_and(|e| {
                    ["vl", "vlh", "pch", "toml", "lock"]
                        .iter()
                        .any(|x| e.eq_ignore_ascii_case(x))
                })
            {
                return Err(
                    "输出路径会覆盖源码或清单 / Output would overwrite a source or manifest".into(),
                );
            }
            let frames = source_map.unwrap_or_else(|| package.source_map(&analysis, &program));
            if let Some(t) = target {
                targets::Build {
                    db: &input.db,
                    checked: &analysis,
                    program: &program,
                    frames: &frames,
                    level,
                    cpu: frontend.cpu(),
                    listings: &mut listings,
                }
                .emit(t, &path, command)?;
            } else {
                input.db.build(
                    &analysis,
                    &program,
                    &path,
                    &mut listings,
                    velo_db::NativeBuild {
                        level,
                        frames: &frames,
                        cpu: frontend.cpu(),
                        training,
                    },
                )?;
            }
            if options.lto {
                println!("LTO  {before} -> {} functions", program.functions.len());
            }
            if let Some(schema) = training {
                println!("PGO  {} counters  velo.profdata", schema.slots);
            }
            if let Some(profile) = feedback {
                println!(
                    "PGO  {} hot functions  {} cold blocks  {} blocks  {} edges",
                    profile.hot.len(),
                    profile.cold_blocks,
                    profile.block_slots,
                    profile.edge_slots
                );
            }
            for (label, ext, _) in listings.files() {
                println!("{label} {}", project::label(&path.with_extension(ext)));
            }
            let bytes = fs::metadata(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .len();
            println!(
                "Built {}  {bytes} bytes  {} ms  -{level:?}",
                project::label(&path),
                start.elapsed().as_millis()
            );
        }
        _ => unreachable!("non-compilation commands returned before lowering"),
    }
    Ok(())
}

fn print_analysis(analysis: &velo_sema::Analysis) {
    for (name, k) in &analysis.kernels {
        println!(
            "@kernel {name}  workgroup={:?}  buffers={}",
            k.ir.workgroup,
            k.ir.buffers.len()
        );
    }
    for (name, value) in &analysis.constants {
        println!("const {name} = {value:?}");
    }
    for layout in analysis.layouts.values() {
        println!("type {}", layout.ty);
        for (name, ty) in &layout.fields {
            println!("    {name}: {ty}");
        }
        for (variant, fields) in &layout.variants {
            let types = fields.iter().map(ToString::to_string).collect::<Vec<_>>();
            println!("    {variant}({})", types.join(", "));
        }
    }
    for instance in analysis.instances.values() {
        let signature =
            velo_sema::Ty::Fn(instance.params.clone(), Box::new(instance.result.clone()));
        let mode = if instance.hints.noarc { "@noarc " } else { "" };
        println!("{mode}{}: {signature}", instance.symbol);
        for local in &instance.locals {
            println!(
                "    {}: {}  [{:?}]",
                local.name.text, local.ty, local.placement
            );
        }
        for ((start, end), target) in &instance.calls {
            println!("    @{start}..{end} -> {target}");
        }
    }
}

fn main() -> ExitCode {
    let result = execute(Cli::parse());
    let audit = velo_rt::velo_audit_finish();
    match result {
        Ok(()) if audit == 0 => ExitCode::SUCCESS,
        Ok(()) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[test]
fn invalid_utf8_points_at_the_first_bad_byte() {
    let error = decode_source(
        "bad.vl",
        b"fn main():\r\n    \xff".to_vec(),
        Language::Chinese,
        false,
    )
    .unwrap_err();
    assert!(error.contains("bad.vl:2:5"));
    assert!(error.contains("~\n建议："));
}
