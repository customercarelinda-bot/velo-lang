//! Studio-local compatibility surface for embed-resource 3.0.12 on MSVC.
//! Its fallback expects a versioned Lib directory. It walks up two levels,
//! then looks up the host's resource compiler in bin/<version> or bin.
//! Tauri and embed-resource still compile and link the actual resources.

#![cfg(windows)]
#![forbid(unsafe_code)]

use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};
use winreg::{
    RegKey,
    enums::{HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY},
};

pub struct VsFindResult {
    pub windows_sdk_root: Option<OsString>,
}

impl VsFindResult {
    pub fn search() -> Option<Self> {
        let version = ["WindowsSDKLibVersion", "WindowsSDKVersion"]
            .into_iter()
            .filter_map(|key| env::var(key).ok())
            .find_map(|v| sdk_version(v.trim_end_matches(['\\', '/'])));
        let library = kit_roots()
            .into_iter()
            .find_map(|root| find_lib(&root, version))?;
        Some(Self {
            windows_sdk_root: Some(library.into_os_string()),
        })
    }
}

fn kit_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push = |root: PathBuf| {
        if root.is_absolute() && !roots.contains(&root) {
            roots.push(root);
        }
    };
    for key in ["WindowsSdkDir", "UniversalCRTSdkDir"] {
        if let Some(root) = env::var_os(key) {
            push(PathBuf::from(root));
        }
    }
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    for (value, folder) in [("KitsRoot10", "10"), ("KitsRoot81", "8.1")] {
        for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
            if let Ok(root) = machine
                .open_subkey_with_flags(
                    r"SOFTWARE\Microsoft\Windows Kits\Installed Roots",
                    KEY_QUERY_VALUE | view,
                )
                .and_then(|key| key.get_value::<OsString, _>(value))
            {
                push(PathBuf::from(root));
            }
        }
        for name in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(dir) = env::var_os(name) {
                push(PathBuf::from(dir).join("Windows Kits").join(folder));
            }
        }
    }
    roots
}

fn sdk_version(name: &str) -> Option<[u32; 4]> {
    let (name, count) = match name.strip_prefix("winv") {
        Some(old) => (old, 2),
        None => (name, 4),
    };
    let mut parts = name.split('.');
    let mut version = [0; 4];
    for field in &mut version[..count] {
        *field = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

// This crate is a build dependency, so its architecture is the build host's.
const ARCH: &str = if cfg!(target_arch = "x86_64") {
    "x64"
} else if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x86"
};

fn find_lib(root: &Path, preferred: Option<[u32; 4]>) -> Option<PathBuf> {
    let bin = root.join("bin");
    let legacy = bin.join(ARCH).join("rc.exe").is_file();
    fs::read_dir(root.join("Lib"))
        .ok()?
        .flatten()
        .filter_map(|d| {
            let name = d.file_name();
            let version = sdk_version(name.to_str()?)?;
            if !d
                .path()
                .join("um")
                .join(ARCH)
                .join("kernel32.lib")
                .is_file()
                || (!legacy && !bin.join(name).join(ARCH).join("rc.exe").is_file())
            {
                return None;
            }
            Some(((Some(version) == preferred, version), d.path()))
        })
        .max_by_key(|(priority, _)| *priority)
        .map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_sdk_is_a_versioned_library_directory() {
        let lib = PathBuf::from(
            VsFindResult::search()
                .expect("Windows SDK")
                .windows_sdk_root
                .unwrap(),
        );
        let version = lib.file_name().unwrap();
        let bin = lib.parent().unwrap().parent().unwrap().join("bin");
        assert!(lib.join("um").join(ARCH).join("kernel32.lib").is_file());
        assert!(
            [bin.join(version), bin]
                .iter()
                .any(|dir| dir.join(ARCH).join("rc.exe").is_file())
        );
        println!("Studio SDK {}", lib.display());
    }

    #[test]
    fn sdk_selection_prefers_a_pin_then_the_newest_usable_version() {
        let kit = env::temp_dir().join(format!("velo-sdk-{}", std::process::id()));
        fs::create_dir(&kit).unwrap();
        let touch = |path: PathBuf| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, []).unwrap();
        };
        let um = Path::new("um").join(ARCH).join("kernel32.lib");
        let rc = Path::new(ARCH).join("rc.exe");
        let lib = kit.join("Lib");
        let bin = kit.join("bin");
        let old = "10.0.9000.0";
        let new = "10.0.10000.0";
        for v in [old, new, "10.0.26100.0", "10.0.99999.0-preview"] {
            touch(lib.join(v).join(&um));
        }
        assert_eq!(find_lib(&kit, None), None);
        for v in [old, new, "10.0.99999.0-preview"] {
            touch(bin.join(v).join(&rc));
        }
        assert_eq!(find_lib(&kit, None), Some(lib.join(new)));
        assert_eq!(find_lib(&kit, sdk_version(old)), Some(lib.join(old)));
        assert_eq!(
            find_lib(&kit, sdk_version("10.0.26100.0")),
            Some(lib.join(new))
        );
        let legacy = "winv6.3";
        touch(lib.join(legacy).join(&um));
        touch(bin.join(&rc));
        assert_eq!(find_lib(&kit, sdk_version(legacy)), Some(lib.join(legacy)));
        fs::remove_dir_all(kit).unwrap();
    }
}
