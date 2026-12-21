use crate::tool;
use serde::Serialize;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

type Answer<T> = Result<T, String>;
fn reason(e: impl ToString) -> String {
    e.to_string()
}
fn source(p: &Path) -> bool {
    p.is_absolute()
        && p.extension()
            .and_then(|x| x.to_str())
            .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "vl" | "vlh"))
}
#[derive(Serialize)]
pub struct Start {
    examples: PathBuf,
    active: PathBuf,
    root: PathBuf,
    drafts: PathBuf,
}
#[tauri::command]
pub async fn startup(app: AppHandle) -> Answer<Start> {
    let data = app.path().app_local_data_dir().map_err(reason)?;
    let examples = data.join("示例");
    let drafts = data.join("草稿");
    fs::create_dir_all(&examples).map_err(reason)?;
    fs::create_dir_all(&drafts).map_err(reason)?;
    let src = app
        .path()
        .resource_dir()
        .map_err(reason)?
        .join("resources/examples");
    for entry in fs::read_dir(&src).map_err(reason)? {
        let entry = entry.map_err(reason)?;
        if !source(&entry.path()) {
            continue;
        }
        let dest = examples.join(entry.file_name());
        if !dest.exists() {
            fs::copy(entry.path(), dest).map_err(reason)?;
        }
    }
    let active = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .find(|p| source(p) && p.is_file())
        .unwrap_or_else(|| examples.join("fibonacci.vl"));
    let parent = active.parent().unwrap();
    let root = crate::assets::project_dir(parent).to_owned();
    Ok(Start {
        examples,
        active,
        root,
        drafts,
    })
}
#[derive(Serialize)]
pub struct Entry {
    path: PathBuf,
    name: String,
    dir: bool,
    asset: Option<(PathBuf, String)>,
}
#[tauri::command]
pub async fn entries(path: PathBuf) -> Answer<Vec<Entry>> {
    let mut list = vec![];
    let assets = path.ancestors().find(|p| {
        p.file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("assets"))
    });
    for item in fs::read_dir(&path).map_err(reason)? {
        let item = item.map_err(reason)?;
        let name = item.file_name().to_string_lossy().into_owned();
        let meta = item.file_type().map_err(reason)?;
        if meta.is_symlink()
            || crate::assets::linked(&item.metadata().map_err(reason)?)
            || name.starts_with('.')
            || matches!(name.as_str(), "target" | "node_modules" | "dist")
        {
            continue;
        }
        let asset = assets
            .filter(|_| meta.is_file() && crate::assets::media_type(&item.path()).is_some())
            .and_then(|folder| {
                let relative = item
                    .path()
                    .strip_prefix(folder)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                Some((folder.parent()?.to_owned(), relative))
            });
        if meta.is_dir() || source(&item.path()) || name == "velo.toml" || asset.is_some() {
            list.push(Entry {
                path: item.path(),
                name,
                dir: meta.is_dir(),
                asset,
            });
        }
    }
    list.sort_by_key(|e| (!e.dir, e.name.to_lowercase()));
    Ok(list)
}
fn allowed(p: &Path) -> bool {
    source(p) || (p.is_absolute() && p.file_name().is_some_and(|f| f == "velo.toml"))
}
#[tauri::command]
pub async fn read_source(path: PathBuf) -> Answer<String> {
    if !allowed(&path) {
        return Err("只支持 Velo 脚本、头文件和项目清单".into());
    }
    fs::read_to_string(path).map_err(reason)
}
#[tauri::command]
pub async fn save_source(path: PathBuf, text: String, previous: Option<String>) -> Answer<()> {
    if !allowed(&path) {
        return Err("请选择 .vl 或 .vlh 文件".into());
    }
    if let Some(expected) = previous
        && fs::read_to_string(&path).map_err(reason)? != expected
    {
        return Err("磁盘文件已被其他程序修改。请另存为，或重新打开磁盘版本。".into());
    }
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut file = fs::File::create_new(&tmp).map_err(reason)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    result.and_then(|_| fs::rename(&tmp, &path)).map_err(|e| {
        let _ = fs::remove_file(tmp);
        reason(e)
    })
}
#[tauri::command]
pub async fn choose(kind: String, name: String, dir: String) -> Answer<Option<PathBuf>> {
    let mut picker = rfd::AsyncFileDialog::new();
    if Path::new(&dir).is_dir() {
        picker = picker.set_directory(dir);
    }
    let picked = match kind.as_str() {
        "folder" => {
            picker
                .set_title("打开文件夹或 Velo 工程")
                .pick_folder()
                .await
        }
        "project" => picker.set_title("选择新工程的父目录").pick_folder().await,
        "save" => {
            picker
                .set_file_name(name)
                .add_filter("Velo", &["vl", "vlh"])
                .save_file()
                .await
        }
        "open" => {
            picker
                .add_filter("Velo", &["vl", "vlh", "toml"])
                .pick_file()
                .await
        }
        "input" => {
            picker
                .set_title("选择调试输入")
                .add_filter("标准输入", &["in", "txt", "dat"])
                .pick_file()
                .await
        }
        _ => return Err("未知的文件操作".into()),
    };
    Ok(picked.map(|file| file.path().to_path_buf()))
}
#[tauri::command]
pub async fn new_project(
    app: AppHandle,
    dir: PathBuf,
    name: String,
    template: Option<String>,
) -> Answer<PathBuf> {
    if name.is_empty()
        || name.starts_with('-')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("工程名仅支持英文字母、数字、下划线和连字符".into());
    }
    let source = match template.as_deref() {
        Some("action" | "game2d") => Some(include_str!("../../examples/game2d.vl")),
        Some("tower") => Some(include_str!(
            "../../../../examples/games/showcase/tower_defense.vl"
        )),
        Some("game3d") => Some(include_str!("../../examples/game3d.vl")),
        Some("contest") => Some(include_str!("../../examples/contest.vl")),
        Some("script") | None => None,
        _ => return Err("未知的工程模板".into()),
    };
    let output = tool(&app, "velo")?
        .current_dir(&dir)
        .arg("new")
        .arg(&name)
        .output()
        .map_err(reason)?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    // velo new succeeds only when it creates a fresh project directory.
    let root = dir.join(name);
    let main = root.join("src/main.vl");
    if let Some(code) = source {
        fs::write(&main, code).map_err(reason)?;
    }
    if matches!(
        template.as_deref(),
        Some("action" | "game2d" | "tower" | "game3d")
    ) {
        let assets = root.join("assets");
        fs::create_dir(&assets).map_err(reason)?;
        fs::write(root.join("app.ico"), include_bytes!("../icons/velo.ico")).map_err(reason)?;
        if matches!(template.as_deref(), Some("action" | "game2d")) {
            fs::write(
                assets.join("beacon.png"),
                include_bytes!("../../public/velo-logo-128.png"),
            )
            .map_err(reason)?;
        }
        fs::OpenOptions::new()
            .append(true)
            .open(root.join(".gitignore"))
            .and_then(|mut f| f.write_all(b"/dist/\n"))
            .map_err(reason)?;
    }
    Ok(main)
}
