//! 通过管道格式化内存中的版本，永远不把文档路径传给会修改文件的 CLI。
use crate::text::Lines;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use tower_lsp::{
    jsonrpc::{Error, Result},
    lsp_types::TextEdit,
};
use velo_ast::Language;

fn executable() -> PathBuf {
    let name = format!("velo{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = std::env::current_exe() {
        let local = exe.with_file_name(&name);
        if local.is_file() {
            return local;
        }
    }
    name.into()
}

fn error(msg: impl ToString) -> Error {
    Error {
        message: format!("velo fmt: {}", msg.to_string().trim()).into(),
        ..Error::internal_error()
    }
}

async fn invoke(source: &str, configured: Option<&Path>, lang: Language) -> Result<String> {
    let path = configured.map(Path::to_owned).unwrap_or_else(executable);
    let cmd = Command::new(path)
        .args([
            "fmt",
            "--stdin",
            "--color",
            "never",
            "--lang",
            lang.select("zh / en"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let mut child = match cmd {
        Ok(child) => child,
        // 用户只安装了语言服务器时仍可用同一版 AST 格式化器。
        Err(e) if configured.is_none() && e.kind() == ErrorKind::NotFound => {
            return velo_cli::formatter::format("<stdin>", source, lang, false).map_err(error);
        }
        Err(e) => return Err(error(e)),
    };
    let mut input = child.stdin.take().unwrap();
    // 并发排空 stdout/stderr，以便处理超过管道缓冲区的大文件。
    let (written, output) = tokio::join!(
        async {
            let r = input.write_all(source.as_bytes()).await;
            drop(input);
            r
        },
        child.wait_with_output()
    );
    let output = output.map_err(error)?;
    if !output.status.success() {
        return Err(error(String::from_utf8_lossy(&output.stderr)));
    }
    written.map_err(error)?;
    String::from_utf8(output.stdout).map_err(error)
}

pub async fn edits(
    source: &str,
    configured: Option<&Path>,
    lang: Language,
    header: bool,
) -> Result<Vec<TextEdit>> {
    // --stdin 缺少文件扩展名，头文件用同一份 CLI 格式化器的显式头文件模式。
    let formatted = if header {
        velo_cli::formatter::format("buffer.vlh", source, lang, false).map_err(error)?
    } else {
        timeout(Duration::from_secs(10), invoke(source, configured, lang))
            .await
            .map_err(|_| error("formatter timed out"))??
    };
    if source == formatted {
        return Ok(vec![]);
    }
    Ok(vec![TextEdit::new(
        Lines::new(source).range(source, 0..source.len()),
        formatted,
    )])
}
