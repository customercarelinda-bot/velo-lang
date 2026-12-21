//! CLI glue for the native runtime profiler. No writer is opened until the
//! program and the collector have both completed successfully.
mod flame;
use std::path::Path;
use velo_rt::{
    Frame,
    profiler::{self, Session},
};

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub(crate) enum Mode {
    /// 每毫秒记录活跃线程的调用栈
    Sample,
    /// 记录每次函数进入和退出的耗时
    Instrument,
}

pub(crate) fn record(
    mode: Mode,
    output: &Path,
    source: &Path,
    frames: &[Frame],
    run: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let mode = match mode {
        Mode::Sample => profiler::Mode::Sample,
        Mode::Instrument => profiler::Mode::Instrument,
    };
    if output == source
        || output
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["vl", "vlh", "pch", "toml", "lock"]
                    .iter()
                    .any(|s| ext.eq_ignore_ascii_case(s))
            })
        || output
            .canonicalize()
            .is_ok_and(|a| source.canonicalize().is_ok_and(|b| a == b))
    {
        return Err("输出将覆盖源文件或项目配置 / Choose a separate HTML output file".into());
    }
    let session = Session::start(mode)?;
    run()?;
    let report = session.finish()?;
    let html = flame::html(&report, frames, source)?;
    crate::targets::publish(output, html.as_bytes())?;
    eprintln!(
        "Flame graph  {}  {:.3} ms  {} thread(s)  {:?}",
        crate::project::label(output),
        report.wall.as_secs_f64() * 1000.0,
        report.threads.len(),
        mode
    );
    Ok(())
}
