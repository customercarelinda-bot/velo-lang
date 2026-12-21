use crate::project;
use std::path::{Path, PathBuf};
use velo_pkg::Dependency;

#[derive(clap::Args)]
#[command(subcommand_precedence_over_arg = true)]
pub struct Options {
    #[command(subcommand)]
    command: Option<Action>,
    #[arg(value_name = "PROJECT")]
    directory: Option<PathBuf>,
    /// 指定项目目录，默认使用当前项目
    #[arg(long, global = true)]
    project: Option<PathBuf>,
    /// 重新选择 Git 提交与注册表版本
    #[arg(long, conflicts_with = "offline")]
    update: bool,
    /// 仅使用本地路径和已有锁文件缓存
    #[arg(long, global = true)]
    offline: bool,
    /// 注册表目录或 HTTP 地址
    #[arg(long, global = true)]
    registry: Option<String>,
}

#[derive(clap::Subcommand)]
enum Action {
    /// 添加或修改依赖，支持 name@^1.2、--path 和 --git
    Add {
        name: String,
        #[arg(value_name = "REQUIREMENT", conflicts_with = "version")]
        requirement: Option<String>,
        #[arg(long)]
        version: Option<String>,
        #[arg(long, conflicts_with = "git")]
        path: Option<String>,
        #[arg(long)]
        git: Option<String>,
        #[arg(long, requires = "git")]
        branch: Option<String>,
        #[arg(long, requires = "git")]
        tag: Option<String>,
        #[arg(long, requires = "git")]
        rev: Option<String>,
    },
    /// 删除直接依赖并重新解析锁文件
    Remove { name: String },
    /// 更新全部依赖至兼容的最新版本
    Update { directory: Option<PathBuf> },
    /// 生成确定性源码包
    Pack {
        directory: Option<PathBuf>,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// 发布到 --registry 指定的目录或 HTTP 服务
    Publish { directory: Option<PathBuf> },
}

pub fn run(opts: &Options) -> Result<(), String> {
    let dir = match &opts.command {
        Some(
            Action::Pack { directory, .. }
            | Action::Publish { directory }
            | Action::Update { directory },
        ) => directory.as_deref(),
        _ => None,
    }
    .or(opts.directory.as_deref())
    .or(opts.project.as_deref())
    .unwrap_or(Path::new("."));
    let root = project::project_root(dir).ok_or_else(|| project::missing_manifest(dir))?;
    let update = opts.update || matches!(opts.command, Some(Action::Update { .. }));
    if opts.offline && (update || matches!(opts.command, Some(Action::Publish { .. }))) {
        return Err("cannot update or publish --offline".into());
    }
    let options = velo_pkg::Options {
        update,
        offline: opts.offline,
        registry: opts.registry.clone(),
    };
    match &opts.command {
        None | Some(Action::Update { .. }) if opts.registry.is_none() => {
            return project::resolve(&root, update, opts.offline);
        }
        None | Some(Action::Update { .. }) => {
            let deps = velo_pkg::resolve_with(&root, options)?;
            println!(
                "Locked {} dependencies in {}",
                deps.len(),
                project::label(&root.join("velo.lock"))
            );
        }
        Some(Action::Pack { output, .. }) => {
            let (path, hash) = velo_pkg::pack(&root, output.as_deref())?;
            println!("Packed {}  SHA-256 {hash}", project::label(&path))
        }
        Some(Action::Publish { .. }) => {
            let location = opts
                .registry
                .as_deref()
                .ok_or("publish requires --registry <path_or_url>")?;
            let (id, hash) = velo_pkg::publish(&root, location)?;
            println!("Published {id}  SHA-256 {hash}")
        }
        Some(Action::Remove { name }) => {
            let count = velo_pkg::remove(&root, name, options)?;
            println!("Removed {name}. Locked {count} dependencies");
        }
        Some(Action::Add {
            name,
            requirement,
            version,
            path,
            git,
            tag,
            branch,
            rev,
        }) => {
            let (alias, inline) = name
                .split_once('@')
                .map_or((name.as_str(), None), |(n, r)| (n, Some(r.to_owned())));
            if inline.is_some() && (requirement.is_some() || version.is_some()) {
                return Err("specify one version requirement".into());
            }
            let local = path.is_some() || git.is_some();
            let version = inline
                .or_else(|| version.clone())
                .or_else(|| requirement.clone())
                .or_else(|| (!local).then(|| "*".into()));
            let dep = Dependency {
                version,
                registry: opts.registry.clone().filter(|_| !local),
                path: path.clone(),
                git: git.clone(),
                tag: tag.clone(),
                branch: branch.clone(),
                rev: rev.clone(),
            };
            let count = velo_pkg::add(&root, alias, dep, options)?;
            println!("Added {alias}. Locked {count} dependencies");
        }
    }
    Ok(())
}
