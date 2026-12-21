//! 缓存不可变的 Git 提交。只在新建的临时目录内运行检出命令，已有缓存
//! 不运行 Git，不读取其中的 Git 配置，也不递归检出子模块。

use super::{Dependency, Origin, Resolver, canonical};
use percent_encoding::percent_decode_str;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn is_commit(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn selector(dep: &Dependency, local: bool) -> Result<(&str, String), String> {
    let (kind, name, prefix) = match (
        dep.branch.as_deref(),
        dep.tag.as_deref(),
        dep.rev.as_deref(),
    ) {
        (None, None, None) => return Ok(("HEAD", "HEAD".into())),
        (Some(b), None, None) => (
            "branch",
            b,
            if local {
                "refs/heads/"
            } else {
                "refs/remotes/origin/"
            },
        ),
        (None, Some(t), None) => ("tag", t, "refs/tags/"),
        (None, None, Some(r)) => ("rev", r, ""),
        _ => {
            return Err(
                "Git 依赖只能指定一个 branch、tag 或 rev / conflicting Git selectors".into(),
            );
        }
    };
    if name.is_empty()
        || name.starts_with('-')
        || name.contains("..")
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || "._-/+".contains(c))
    {
        return Err(format!("非法 Git 引用 / invalid Git {kind}: {name}"));
    }
    Ok((kind, format!("{prefix}{name}")))
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    // 不继承调用方仓库、Git hooks、过滤器和协议重写设置。
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_ALLOW_PROTOCOL", "file:https:ssh")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args([
            "-c",
            "core.hooksPath=.git/disabled-hooks",
            "-c",
            "core.symlinks=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .output()
        .map_err(|e| format!("无法启动 Git / cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = super::cleanup::remove_tree(&self.0);
    }
}

// 直接借用本地仓库的对象库，不复制历史，不写入它的索引或工作区。
// 临时仓库拥有自己的配置，检出时不会运行源仓库的过滤器。
fn local_objects(repo: &Path, tmp: &Path, reference: &str) -> Result<String, String> {
    let git_dir = if repo.join(".git").exists() {
        "--git-dir=.git"
    } else {
        "--git-dir=."
    };
    let commit = git(
        repo,
        &[
            git_dir,
            "rev-parse",
            "--verify",
            "--end-of-options",
            reference,
        ],
    )?;
    let objects = git(
        repo,
        &[
            git_dir,
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ],
    )?;
    if objects.contains(['\n', '\r']) || !Path::new(&objects).is_absolute() {
        return Err("非法 Git 对象路径 / invalid Git objects path".into());
    }
    let format = if commit.len() == 64 {
        "--object-format=sha256"
    } else {
        "--object-format=sha1"
    };
    git(tmp, &["init", "--quiet", "--template=", format, "."])?;
    let info = tmp.join(".git/objects/info");
    fs::create_dir_all(&info)
        .and_then(|_| fs::write(info.join("alternates"), objects))
        .map_err(|e| format!("Git objects: {e}"))?;
    Ok(commit)
}

fn fetch(
    dir: &Path,
    url: &str,
    cache: &Path,
    reference: &str,
    local: bool,
) -> Result<String, String> {
    fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let tmp = cache.join(format!(".clone-{}", std::process::id()));
    fs::create_dir(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let staging = Staging(tmp);
    let reference = format!("{reference}^{{commit}}");
    let commit = if local {
        let repo = canonical(&dir.join(url))?;
        local_objects(&repo, &staging.0, &reference)?
    } else {
        git(
            &staging.0,
            &[
                "clone",
                "--quiet",
                "--template=",
                "--no-local",
                "--no-checkout",
                "--",
                url,
                ".",
            ],
        )?;
        git(
            &staging.0,
            &["rev-parse", "--verify", "--end-of-options", &reference],
        )?
    };
    if !is_commit(&commit) {
        return Err("无法解析 Git 提交 / invalid Git commit".into());
    }
    let dst = cache.join(&commit);
    if !dst.exists() {
        git(&staging.0, &["read-tree", "--reset", "-u", &commit])?;
        super::cleanup::remove_tree(&staging.0.join(".git"))
            .map_err(|e| format!("Git cache: {e}"))?;
        if let Err(e) = fs::rename(&staging.0, &dst) {
            // 允许并行的解析进程先完成同一提交。
            if !dst.is_dir() {
                return Err(format!("{}: {e}", dst.display()));
            }
        }
    }
    Ok(commit)
}

// 本机 file:///... 与路径使用相同的只读对象访问方式。
fn file_path(url: &str) -> Result<String, String> {
    let path = url
        .strip_prefix("localhost/")
        .map_or_else(|| url.to_owned(), |s| format!("/{s}"));
    let decoded = percent_decode_str(&path)
        .decode_utf8()
        .map_err(|_| "invalid UTF-8 in file URL")?;
    let decoded = decoded.as_ref();
    #[cfg(windows)]
    let decoded = decoded.strip_prefix('/').unwrap_or(decoded);
    if !Path::new(decoded).is_absolute()
        || decoded.starts_with("//")
        || decoded.starts_with(r"\\")
        || decoded.chars().any(char::is_control)
    {
        return Err("file:// 依赖需要本机绝对路径 / expected an absolute local file URL".into());
    }
    Ok(decoded.to_string())
}

impl Resolver {
    pub(super) fn git(
        &mut self,
        parent: &Origin,
        url: &str,
        dep: &Dependency,
    ) -> Result<Origin, String> {
        let scp = url
            .strip_prefix("git@")
            .and_then(|s| s.split_once(':'))
            .is_some_and(|(host, path)| {
                !host.is_empty() && !host.contains(['/', '\\']) && !path.is_empty()
            });
        let remote = url.starts_with("https://") || url.starts_with("ssh://") || scp;
        let local = !remote;
        let credentials = url
            .split_once("://")
            .and_then(|(_, s)| s.split('/').next())
            .and_then(|host| host.rsplit_once('@'));
        if url.trim().is_empty()
            || url.starts_with('-')
            || url.contains(['#', '?'])
            || url.chars().any(char::is_control)
            || (!remote
                && (parent.checkout.is_some()
                    || (url.contains("://") && !url.starts_with("file://"))))
            || url.starts_with("ext::")
            || credentials.is_some_and(|(user, _)| !url.starts_with("ssh://") || user.contains(':'))
        {
            return Err(
                "非法 Git 来源 / invalid Git source (use HTTPS, SSH or a local repository)".into(),
            );
        }
        let (kind, reference) = selector(dep, local)?;
        let path = url.strip_prefix("file://").map(file_path).transpose()?;
        let location = if local && path.is_none() {
            format!("git+{}", parent.source_path(url))
        } else {
            format!("git+{url}")
        };
        let source = format!("{location}#{kind}={reference}");
        let key = format!("{:x}", Sha256::digest(location.as_bytes()));
        let cache = self.cache.join(&key[..24]);
        let pinned = dep
            .rev
            .as_ref()
            .filter(|r| is_commit(r))
            .map(|r| r.to_ascii_lowercase())
            .or_else(|| self.pins.get(&source).cloned());
        let rev = match pinned {
            Some(ref sha) if cache.join(sha).is_dir() => sha.clone(),
            _ if self.offline => {
                return Err(format!("离线缓存缺失 / offline cache miss: {source}"));
            }
            _ => fetch(
                &parent.dir,
                path.as_deref().unwrap_or(url),
                &cache,
                pinned.as_deref().unwrap_or(&reference),
                local,
            )?,
        };
        self.pins.insert(source.clone(), rev.clone());
        let dir = canonical(&cache.join(&rev))?;
        Ok(Origin {
            registry: None,
            checkout: Some(dir.clone()),
            dir,
            source,
            rev: Some(rev),
        })
    }
}
