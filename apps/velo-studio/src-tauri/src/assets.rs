//! Only expose project artwork to WebView2. Never hand out a directory URL or
//! a handle that could reach a sibling file through a junction or NTFS stream.
mod table;

use serde::Serialize;
use std::{
    fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

#[derive(Serialize)]
pub struct Asset {
    path: String,
    size: u64,
    mime: &'static str,
}

#[derive(Serialize)]
pub struct Catalog {
    directory: PathBuf,
    files: Vec<Asset>,
}

pub(crate) fn media_type(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "svg" => "image/svg+xml",
            "csv" => "text/csv",
            "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "ico" => "image/x-icon",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            "wav" => "audio/wav",
            "ogg" => "audio/ogg",
            "mp3" => "audio/mpeg",
            "flac" => "audio/flac",
            "m4a" => "audio/mp4",
            _ => return None,
        },
    )
}

pub fn project_dir(folder: &Path) -> &Path {
    folder
        .ancestors()
        .find(|dir| dir.join("velo.toml").is_file())
        .unwrap_or(folder)
}

fn assets(folder: &Path) -> io::Result<PathBuf> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(io::Error::other("请选择已保存的游戏工程。"));
    }
    let dir = project_dir(folder).join("assets");
    if dir.try_exists()? && (!dir.is_dir() || linked(&dir.symlink_metadata()?)) {
        return Err(io::Error::other("assets 必须是普通目录。"));
    }
    Ok(dir)
}

pub(crate) fn linked(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT, including junctions
}

fn catalog(folder: &Path) -> io::Result<Catalog> {
    let directory = assets(folder)?;
    let mut files = Vec::new();
    if directory.try_exists()? {
        let mut dirs = vec![directory.clone()];
        let mut visited = 0;
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                visited += 1;
                if visited > MAX_ENTRIES {
                    return Err(io::Error::other("资产预览最多支持 4096 个文件和目录。"));
                }
                let meta = entry.metadata()?;
                if linked(&meta) || entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if meta.is_dir() {
                    dirs.push(path);
                } else if let Some(mime) = media_type(&path) {
                    let relative = path.strip_prefix(&directory).unwrap();
                    files.push(Asset {
                        path: relative.to_string_lossy().replace('\\', "/"),
                        size: meta.len(),
                        mime,
                    });
                }
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(Catalog { directory, files })
}

fn preview(folder: &Path, relative: &str) -> io::Result<Vec<u8>> {
    let dir = assets(folder)?;
    let mut path = dir.clone();
    for part in relative.split('/') {
        if part.is_empty()
            || part.starts_with('.')
            || part.ends_with([' ', '.'])
            || part.contains([':', '\\'])
        {
            return Err(io::Error::other("无效的资产路径。"));
        }
        path.push(part);
        if linked(&path.symlink_metadata()?) {
            return Err(io::Error::other("资产路径不允许包含链接。"));
        }
    }
    if media_type(&path).is_none()
        || !path.is_file()
        || !path.canonicalize()?.starts_with(dir.canonicalize()?)
    {
        return Err(io::Error::other("无法预览此文件。"));
    }
    let max = match media_type(&path) {
        Some("text/csv" | "image/svg+xml") => 4 * 1024 * 1024,
        _ => MAX_BYTES,
    };
    let file = fs::File::open(path)?;
    let limit = || {
        io::Error::other(format!(
            "文件超过 {} MiB，无法在侧栏预览。",
            max / 1024 / 1024
        ))
    };
    if file.metadata()?.len() > max {
        return Err(limit());
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(limit());
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn asset_catalog(folder: PathBuf) -> Result<Catalog, String> {
    catalog(&folder).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn preview_asset(
    folder: PathBuf,
    relative: String,
) -> Result<tauri::ipc::Response, String> {
    preview(&folder, &relative)
        .map(tauri::ipc::Response::new)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn preview_table(folder: PathBuf, relative: String) -> Result<table::Grid, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = preview(&folder, &relative).map_err(|e| e.to_string())?;
        table::parse(&relative, &bytes)
    })
    .await
    .map_err(|_| "工作表内容无效，无法预览。".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_assets_are_sorted_bounded_and_confined() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("studio-assets-{}", std::process::id()));
        fs::create_dir(&root)?;
        let src = root.join("src");
        let dir = root.join("assets");
        fs::create_dir(&src)?;
        fs::write(root.join("velo.toml"), "")?;
        assert!(catalog(&src)?.files.is_empty());
        fs::create_dir_all(dir.join("音效"))?;
        fs::write(dir.join("音效/铃声.WAV"), b"tone")?;
        fs::write(dir.join("hero.PNG"), b"image")?;
        fs::write(dir.join("script.html"), b"denied")?;
        fs::write(root.join("private.jpg"), b"denied")?;
        fs::File::create(dir.join("type.otf"))?.set_len(MAX_BYTES + 1)?;
        let items = catalog(&src)?.files;
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].mime, "image/png");
        assert_eq!(items[1].mime, "font/otf");
        assert_eq!(items[2].mime, "audio/wav");
        assert_eq!(preview(&src, &items[2].path)?, b"tone");
        for path in [
            "../private.jpg",
            "..\\private.jpg",
            "C:/private.jpg",
            "hero.PNG:alt.png",
            "script.html",
            "type.otf",
        ] {
            assert!(preview(&src, path).is_err(), "{path}");
        }
        fs::remove_dir_all(root)
    }
}
