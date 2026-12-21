use std::{fs, io, path::Path};

/// 仅用于本进程创建的临时目录。Windows 的 Git 对象通常带只读属性。
pub(super) fn remove_tree(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    fn clear_readonly(dir: &Path) -> io::Result<()> {
        use std::os::windows::fs::MetadataExt;
        for file in fs::read_dir(dir)? {
            let file = file?;
            let metadata = file.metadata()?;
            if metadata.file_attributes() & 0x400 != 0 {
                continue; // 不跟随重解析点。
            }
            if metadata.is_dir() {
                clear_readonly(&file.path())?;
            } else if metadata.permissions().readonly() {
                let mut perms = metadata.permissions();
                perms.set_readonly(false);
                fs::set_permissions(file.path(), perms)?;
            }
        }
        Ok(())
    }

    match fs::remove_dir_all(path) {
        #[cfg(windows)]
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            clear_readonly(path)?;
            fs::remove_dir_all(path)
        }
        other => other,
    }
}
