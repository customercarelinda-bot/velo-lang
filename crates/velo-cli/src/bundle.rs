//! Build in a private sibling directory so failed links and icon edits never
//! truncate a previous release, and native .obj files stay out of dist/.
mod desktop;
use crate::project::{self, Input};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use velo_game::vpak;
use velo_ir::Program;

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Preset {
    Desktop,
    ItchWeb,
}

#[derive(clap::Args)]
pub struct Options {
    #[command(flatten)]
    pub frontend: project::Frontend,
    #[arg(default_value = ".", value_name = "FILE|PROJECT")]
    pub project: PathBuf,
    /// 导出浏览器目录，包含 WebGPU/WebGL2 和 Web Audio 运行时
    #[arg(long)]
    web: bool,
    /// 发布到本机独立游戏目录，或生成 itch.io HTML5 ZIP
    #[arg(long, value_enum, conflicts_with = "web")]
    preset: Option<Preset>,
    /// 桌面游戏的 Windows .ico 图标
    #[arg(long, conflicts_with = "web")]
    icon: Option<PathBuf>,
    /// 游戏资源目录，默认查找项目下的 assets/
    #[arg(long)]
    assets: Option<PathBuf>,
    /// 输出路径。desktop 为目录，itch-web 为 .zip，--web 为网站目录
    #[arg(short = 'o', long)]
    output: Option<PathBuf>,
}

impl Options {
    pub fn is_web(&self) -> bool {
        self.web || self.preset == Some(Preset::ItchWeb)
    }
}

fn itch_archive(dir: &Path, files: &[&str], out: &Path) -> Result<(), String> {
    use zip::{ZipWriter, write::SimpleFileOptions};
    let path = dir.join("itch.zip");
    let mut archive = ZipWriter::new(fs::File::create(&path).map_err(io_error)?);
    let mut total = 0;
    for &name in files {
        let mut file = fs::File::open(dir.join(name)).map_err(io_error)?;
        let len = file.metadata().map_err(io_error)?.len();
        total += len;
        if len > 200_000_000 || total > 500_000_000 {
            return Err(format!(
                "itch.io HTML5 size limit exceeded at {name} (200 MB per file, 500 MB total)"
            ));
        }
        archive
            .start_file(
                name,
                SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .last_modified_time(zip::DateTime::default()),
            )
            .map_err(|e| format!("ZIP {name}: {e}"))?;
        io::copy(&mut file, &mut archive).map_err(io_error)?;
    }
    archive
        .finish()
        .map_err(|e| format!("ZIP: {e}"))?
        .sync_all()
        .map_err(io_error)?;
    fs::rename(path, out).map_err(io_error)
}

fn io_error(e: io::Error) -> String {
    format!("bundle: {e}")
}
struct Staging(PathBuf);
impl Staging {
    fn new(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(io_error)?;
        for n in 0..100 {
            let path = dir.join(format!(".velo-bundle-{}-{n}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io_error(e)),
            }
        }
        Err("cannot create bundle staging directory".into())
    }
}
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
fn web_runtime() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(io_error)?;
    let dir = parent(&exe);
    let mut paths = vec![dir.join("web-runtime"), parent(dir).join("web-runtime")];
    if dir.ends_with("deps") {
        paths.push(parent(parent(dir)).join("web-runtime"));
    }
    paths.into_iter().find(|d|d.join("velo_play.js").is_file()&&d.join("velo_play_bg.wasm").is_file())
        .ok_or_else(||"未找到 web-runtime，请运行 scripts/build-game-web.ps1 或安装含 web-runtime 的 Velo 工具包".into())
}

pub fn emit(
    opts: &Options,
    input: &Input,
    program: &Program,
    link: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let entry = input.entry()?.canonicalize().map_err(io_error)?;
    let root = project::project_root(&entry).unwrap_or_else(|| parent(&entry).to_owned());
    let executable = input.output()?;
    let name = executable.file_name().ok_or("missing output name")?;
    let zipped = opts.preset == Some(Preset::ItchWeb);
    let desktop_dir = opts.preset == Some(Preset::Desktop);
    let mut out = match &opts.output {
        Some(path) => path.clone(),
        None if opts.web => root.join("dist/web"),
        None if zipped => root.join("dist").join(name).with_extension("zip"),
        None if desktop_dir => root.join("dist/desktop"),
        None => root.join("dist").join(name),
    };
    if zipped
        && (opts.icon.is_some()
            || out.is_dir()
            || !out
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")))
    {
        return Err("--preset itch-web requires a .zip output and does not accept --icon".into());
    }
    if desktop_dir {
        if out.try_exists().map_err(io_error)? {
            for file in fs::read_dir(&out).map_err(io_error)? {
                let file = file.map_err(io_error)?;
                if file.file_name() != name || !file.file_type().map_err(io_error)?.is_file() {
                    return Err(format!(
                        "desktop output contains unrelated files: {}",
                        out.display()
                    ));
                }
            }
        }
        out.push(name);
    }
    if !opts.is_web() {
        if cfg!(windows) && out.extension().is_none() {
            out.set_extension("exe");
        }
        if out.file_name().is_none()
            || out.is_dir()
            || out
                .extension()
                .is_some_and(|e| !e.eq_ignore_ascii_case("exe"))
            || out.canonicalize().ok().is_some_and(|p| {
                p == entry
                    || opts
                        .icon
                        .as_ref()
                        .is_some_and(|i| i.canonicalize().ok() == Some(p.clone()))
            })
        {
            return Err(format!("invalid game executable path: {}", out.display()));
        }
    }
    let assets = opts.assets.clone().unwrap_or_else(|| root.join("assets"));
    let output_dir = if opts.web {
        out.as_path()
    } else {
        parent(&out)
    };
    let data = if opts.assets.is_some() || assets.try_exists().map_err(io_error)? {
        let assets_path = assets.canonicalize().map_err(io_error)?;
        if !assets_path.is_dir() {
            return Err(format!("invalid assets: {}", assets.display()));
        }
        // Check the nearest existing ancestor before creating any directories.
        // A rejected export must not add empty directories to the input pack.
        let check_output = |dir: &Path| -> Result<(), String> {
            if dir
                .canonicalize()
                .map_err(io_error)?
                .starts_with(&assets_path)
            {
                return Err("输出目录不能位于 assets 内 / output must be outside assets".into());
            }
            Ok(())
        };
        for ancestor in std::path::absolute(output_dir)
            .map_err(io_error)?
            .ancestors()
        {
            if ancestor.try_exists().map_err(io_error)? {
                check_output(ancestor)?;
                break;
            }
        }
        fs::create_dir_all(output_dir).map_err(io_error)?;
        check_output(output_dir)?;
        vpak::pack(&assets)?
    } else {
        vpak::empty()
    };
    let staging = Staging::new(output_dir)?;
    if opts.is_web() {
        let wasm = velo_wasm::lower(program, velo_wasm::Mode::Game, &Default::default())?;
        let host = web_runtime()?;
        let js = fs::read_to_string(host.join("velo_play.js")).map_err(io_error)?;
        velo_wasm::validate_game_imports(&wasm, &js)?;
        let files = [
            "velo_play.js",
            "velo_play_bg.wasm",
            "game.wasm",
            "assets.vpak",
            "index.html",
        ];
        for name in files {
            if !zipped && out.join(name).is_dir() {
                return Err(format!("directory blocks web output {name}"));
            }
        }
        fs::write(staging.0.join(files[0]), js).map_err(io_error)?;
        fs::copy(host.join(files[1]), staging.0.join(files[1])).map_err(io_error)?;
        fs::write(staging.0.join(files[2]), wasm).map_err(io_error)?;
        fs::write(staging.0.join(files[3]), &data).map_err(io_error)?;
        fs::write(staging.0.join(files[4]), include_str!("bundle/index.html")).map_err(io_error)?;
        if zipped {
            itch_archive(&staging.0, &files, &out)?;
        } else {
            for name in files {
                fs::rename(staging.0.join(name), out.join(name)).map_err(io_error)?;
            }
        }
    } else {
        let temp = staging
            .0
            .join(if cfg!(windows) { "game.exe" } else { "game" });
        link(&temp)?;
        let app_icon = root.join("app.ico");
        let icon = opts.icon.as_deref().or_else(|| {
            (cfg!(windows) && desktop_dir && app_icon.is_file()).then_some(app_icon.as_path())
        });
        desktop::finish(&temp, icon, &data, input.game_version())?;
        fs::rename(&temp, &out).map_err(io_error)?;
    }
    println!(
        "Bundled {}  {} assets  {} bytes VPAK",
        out.display(),
        vpak::Archive::parse(&data)?.names().count(),
        data.len()
    );
    Ok(())
}
