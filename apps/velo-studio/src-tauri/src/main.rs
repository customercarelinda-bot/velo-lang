#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod assets;
mod files;
mod rpc;
mod runner;

use std::{os::windows::process::CommandExt, process::Command};
use tauri::{AppHandle, Manager};

fn tool(app: &AppHandle, name: &str) -> Result<Command, String> {
    let root = app
        .path()
        .resource_dir()
        .map_err(|e| e.to_string())?
        .join("resources/tools");
    let exe = root.join(format!("{name}.exe"));
    if !exe.is_file() {
        return Err(format!("工具链不完整，缺少 {}", exe.display()));
    }
    let mut command = Command::new(exe);
    let mut paths = vec![root.clone()];
    paths.extend(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute()),
    );
    command
        .env(
            "PATH",
            std::env::join_paths(paths).map_err(|e| e.to_string())?,
        )
        .env("VELO_RT_LIB", root.join("velo_rt.lib"))
        .env(
            "VELO_HOME",
            app.path()
                .app_local_data_dir()
                .map_err(|e| e.to_string())?
                .join("velo"),
        )
        .current_dir(&root)
        .creation_flags(0x08000000);
    Ok(command)
}

fn main() {
    tauri::Builder::default()
        .manage(runner::Runner::default())
        .manage(rpc::Services::default())
        .invoke_handler(tauri::generate_handler![
            files::startup,
            files::entries,
            files::read_source,
            files::save_source,
            files::choose,
            files::new_project,
            assets::asset_catalog,
            assets::preview_asset,
            assets::preview_table,
            rpc::rpc_send,
            runner::execute,
            runner::stdin_write,
            runner::stop
        ])
        .on_window_event(|window, e| {
            if matches!(e, tauri::WindowEvent::Destroyed) {
                window.state::<runner::Runner>().shutdown();
                window.state::<rpc::Services>().shutdown();
            }
        })
        .run(tauri::generate_context!())
        .expect("Velo Studio 无法启动");
}
