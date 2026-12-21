//! Real JIT, real file edits and resource decoders. The default CI path only
//! skips the platform window. Set VELOPLAY_HOT_DISPLAY=1 for a native run.
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const GAME: &str = r#"import std.fs
from std.game.audio import Sound

@game(title: "Reload fixture", width: 320, height: 200, fps: 60, vsync: false)
fn init():
    std.game.scenes().push("alive")
    Texture.load("mark.png")
    Sound.load("cue.wav")
    fs.append_text("boot.txt", "started")

fn version() -> String:
    return "v1"

fn on_reload():
    try:
        let tex = Texture.load("mark.png")
        let name = std.game.scenes().current()
        let csv = fs.read_text("data.csv")?
        let json = fs.read_text("level.json")?
        let wide = tex.width() > 2.0
        fs.append_text("reload.txt", f"{version()}:{name}:{tex.id}:{wide}:{csv}:{json}|")?
    catch detail:
        fs.append_text("errors.txt", detail)

fn update(dt: f32):
    if fs.exists("ping"):
        fs.write_text("pong.txt", version())
    if fs.exists("done"):
        std.game.request_close()

fn draw(g: Canvas):
    g.clear(0.2, 0.3, 0.4)
    g.sprite(Texture.load("mark.png"), 4.0, 4.0)
"#;

struct Running {
    dir: PathBuf,
    child: Child,
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn wav(sample: i16) -> Vec<u8> {
    let mut bytes = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data\x02\0\0\0");
    bytes.extend(sample.to_le_bytes());
    bytes
}

impl Running {
    fn start() -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("stage42-hot-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        fs::write(dir.join("main.vl"), GAME).unwrap();
        fs::write(dir.join("cue.wav"), wav(0)).unwrap();
        fs::write(dir.join("data.csv"), "x").unwrap();
        fs::write(dir.join("level.json"), "{}").unwrap();
        image::RgbaImage::new(2, 2)
            .save(dir.join("mark.png"))
            .unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_velo"));
        if std::env::var_os("VELOPLAY_HOT_DISPLAY").is_none() {
            cmd.env("VELOPLAY_HEADLESS", "1");
        }
        let child = cmd
            .args(["run", "--hot-reload", "main.vl"])
            .env("VELOPLAY_AUDIO", "silent")
            .current_dir(&dir)
            .stderr(Stdio::from(fs::File::create(dir.join("log.txt")).unwrap()))
            .spawn()
            .unwrap();
        Self { dir, child }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }
    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.dir.join(name), content).unwrap();
    }
    fn until(&mut self, message: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            if start.elapsed() > Duration::from_secs(35) || self.child.try_wait().unwrap().is_some()
            {
                panic!(
                    "{message}: {} / {} / {}",
                    self.read("log.txt"),
                    self.read("reload.txt"),
                    self.read("errors.txt")
                );
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

#[test]
fn live_edits_preserve_the_window_scene_and_last_good_callbacks() {
    let mut p = Running::start();
    p.until("startup", |p| p.read("boot.txt") == "started");
    p.write("data.csv", "xy");
    p.until("csv", |p| {
        p.read("reload.txt").contains("v1:alive:1:false:xy:{}|")
    });
    p.write("level.json", "[42]");
    p.until("json", |p| p.read("reload.txt").contains(":xy:[42]|"));
    p.write("mark.png", "unfinished");
    p.until("corrupt texture", |p| {
        p.read("log.txt").contains("kept previous asset")
    });
    image::RgbaImage::new(4, 3)
        .save(p.dir.join("mark.png"))
        .unwrap();
    p.until("resized texture", |p| {
        p.read("reload.txt").contains(":alive:1:true:xy:[42]|")
    });
    p.write("cue.wav", "unfinished");
    p.until("corrupt audio", |p| {
        p.read("log.txt").matches("kept previous asset").count() == 2
    });
    let before = p.read("reload.txt").len();
    p.write("cue.wav", wav(1234));
    p.until("repaired audio", |p| p.read("reload.txt").len() > before);
    p.write("main.vl", "fn broken(");
    p.until("invalid edit", |p| {
        p.read("log.txt").contains("keeping current game")
    });
    p.write("ping", "");
    p.until("old code", |p| p.read("pong.txt") == "v1");
    p.write("main.vl", GAME.replace("v1", "v2"));
    p.until("successful edit", |p| {
        p.read("pong.txt") == "v2" && p.read("reload.txt").contains("v2:alive:1:true:xy:[42]|")
    });
    assert_eq!(p.read("boot.txt"), "started", "init must run exactly once");
    assert_eq!(p.read("errors.txt"), "");
    p.write("done", "");
    let limit = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limit {
        if let Some(status) = p.child.try_wait().unwrap() {
            assert!(status.success(), "{}", p.read("log.txt"));
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("game failed to stop");
}
