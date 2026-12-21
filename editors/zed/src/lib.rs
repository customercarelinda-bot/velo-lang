//! Zed 负责标准输入输出传输。扩展只定位本地程序并转发初始化选项。
use zed_extension_api::{self as zed, settings::LspSettings};

struct Velo;

impl zed::Extension for Velo {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> zed::Result<zed::Command> {
        let (path, args, env) = LspSettings::for_worktree(id.as_ref(), worktree)?
            .binary
            .map(|binary| (binary.path, binary.arguments, binary.env))
            .unwrap_or_default();
        let command = path
            .filter(|path| !path.is_empty())
            .or_else(|| worktree.which("velo-lsp"))
            .ok_or("Add velo-lsp to PATH or set lsp.velo-lsp.binary.path in Zed settings")?;
        Ok(zed::Command {
            command,
            args: args.unwrap_or_default(),
            env: env.unwrap_or_default().into_iter().collect(),
        })
    }

    fn language_server_initialization_options(
        &mut self,
        id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        Ok(LspSettings::for_worktree(id.as_ref(), worktree)?.initialization_options)
    }
}

zed::register_extension!(Velo);
