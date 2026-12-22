// The release script sends the JSON from inside the VSIX on stdin.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const snippets = Object.values(JSON.parse(fs.readFileSync(0, "utf8")));
const cli = process.argv[2];
// An isolated VSIX job can use a downloaded CLI before any Cargo build.
const target = path.resolve(__dirname, "../../../target");
fs.mkdirSync(target, { recursive: true });
const cwd = fs.mkdtempSync(path.join(target, "vsix-snippets-"));

function verify(prefix, example, expected) {
    const { body } = snippets.find(s => s.prefix === prefix);
    const source = body.join("\n").replaceAll("\t", "    ").replace(/\$\{\d+:([^{}]+)\}/g, "$1");
    const file = prefix + ".vl";
    fs.writeFileSync(path.join(cwd, file), source + "\n" + example + "\n");
    const run = step => execFileSync(cli, [step, file], {
        cwd, windowsHide: true, encoding: "utf8", timeout: 30000,
        env: { ...process.env, VELO_SAVE_DIR: cwd, VELOPLAY_HEADLESS: "1", VELOPLAY_AUDIO: "silent" }
    }).replaceAll("\r\n", "\n");
    run("check");
    if (expected !== undefined) assert.equal(run("run"), expected + "\n", prefix);
    console.log(prefix, expected === undefined ? "check" : "check + run");
}

try {
    verify("main", "", "Hello, Velo!");
    verify("vsave", `
fn main():
    try:
        let best = Progress(42)
        best.save("best", directory: "data")?
        let loaded = Progress.load("best", directory: "data")?
        print(loaded.score, loaded == best.clone())
    catch message:
        print(message)`, "42 true");
    verify("vsoa", `
var particles = [Particle(1.0, 3.0)]
particles[0].x = particles[0].x + particles[0].vx
print(particles[0].x)`, "4");
    // The interactive game has no auto-exit condition.
    verify("vgame", "");
} finally {
    fs.rmSync(cwd, { recursive: true, force: true });
}
