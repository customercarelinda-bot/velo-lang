// Run from any directory with Node 20+ and a built Velo release.
// --write refreshes the browser modules only after all cases pass.
// --compare additionally runs the Python and C++ examples. They are not build dependencies.
import { strict as assert } from "node:assert"
import { spawnSync } from "node:child_process"
import { readFileSync, writeFileSync, mkdirSync } from "node:fs"
import { join, resolve } from "node:path"
import { fileURLToPath } from "node:url"
import { standardInput, runModule } from "./runtime.mjs"

const lab = fileURLToPath(new URL(".", import.meta.url))
const repo = resolve(lab, "../..")
const scratch = join(repo, "target", "wasmlab31", String(process.pid))
const samples = join(repo, "benchmarks", "suite", "web")
const suffix = process.platform === "win32" ? ".exe" : ""
const velo = process.env.VELO || join(repo, "target", "release", "velo" + suffix)
const python = process.env.PYTHON || (suffix ? "python" : "python3")
const cxx = process.env.CXX || "g++"
const inputs = JSON.parse(readFileSync(join(lab, "inputs.json"), "utf8"))
const compare = process.argv.includes("--compare")
const write = process.argv.includes("--write")
mkdirSync(scratch, { recursive: true })

function run(command, args, input = "") {
  const child = spawnSync(command, args, { input, cwd: repo, encoding: "utf8", windowsHide: true, timeout: 30000 })
  if (child.error) throw child.error
  assert.equal(child.status, 0, [command, ...args, child.stderr].join(" "))
  return child.stdout.replaceAll("\r\n", "\n")
}

// Use a separate arithmetic oracle, including exact integer math at the input bound.
function expected(id, stdin) {
  const nums = stdin.trim().split(/\s+/).map(BigInt)
  switch (id) {
    case "add": return String(nums[0] + nums[1]) + "\n"
    case "sort": {
      const unique = [...new Set(nums)].sort((a, b) => Number(a - b))
      return "[" + unique.join(", ") + "]\n" + (nums.length - unique.length) + "\n"
    }
    case "matrix": {
      let text = ""
      for (let i = 0; i < 2; i++) {
        const row = []
        for (let j = 0; j < 2; j++) {
          let sum = 0n
          for (let k = 0; k < 2; k++) sum += nums[i*2+k] * nums[4+k*2+j]
          row.push(sum)
        }
        text += row.join(" ") + "\n"
      }
      return text
    }
    default: throw new Error("Unknown sample: " + id)
  }
}

const max = "1000000000"
const cases = {
  add: [inputs.add, "0 0", "-19 +5", max + " " + max],
  sort: [inputs.sort, "7 7 7", "-1", "3 -5 3 4 3 0", Array.from({length:128}, (_, i) => 64-i).join(" ")],
  matrix: [inputs.matrix, "1 0 0 1\n0 -2 -8 1", "0 -2 3 1\n-4 0 5 -3", [0,1].map(() => Array(4).fill(max).join(" ")).join("\n")]
}
for (const [id, invalid] of [
  ["add", ""], ["add", "0"], ["add", "2 3 4"], ["add", "1 1e5"], ["add", "0 1000000001"],
  ["sort", "1 ".repeat(129)], ["sort", "0".repeat(2049)], ["matrix", "1 2 3 4"]
]) assert.throws(() => standardInput(id, invalid))

const verified = new Map()
for (const [id, examples] of Object.entries(cases)) {
  const source = join(lab, id + ".vl")
  const output = join(scratch, id + ".wasm")
  const cpp = join(scratch, id + suffix)
  const rows = examples.map(input => standardInput(id, input))
  for (const row of rows) assert.equal(run(velo, ["run", source], row), expected(id, row), id + " JIT")
  run(velo, ["build", "--target", "wasm32-browser", "-O3", "--lto", "-o", output, source])
  const bytes = readFileSync(output)
  const module = await WebAssembly.compile(bytes)
  assert.deepEqual(WebAssembly.Module.imports(module), [], id + " must be standalone")
  if (compare) run(cxx, ["-std=c++17", "-O3", join(samples, id + ".cpp"), "-o", cpp])
  for (const row of rows) {
    const want = expected(id, row)
    assert.equal(await runModule(bytes, row), want, id + " WebAssembly")
    if (compare) {
      assert.equal(run(cpp, [], row), want, id + " C++")
      assert.equal(run(python, [join(samples, id + ".py")], row), want, id + " Python")
    }
  }
  const asset = join(lab, id + ".wasm")
  if (!write) assert.ok(bytes.equals(readFileSync(asset)), id + " needs rebuilding with --write")
  verified.set(asset, bytes)
  console.log(id + ": " + rows.length + " inputs agree · " + bytes.length + " bytes · no imports")
}
if (write) for (const [asset, bytes] of verified) writeFileSync(asset, bytes)
console.log("OK: Velo JIT, browser WebAssembly" + (compare ? ", C++17 and Python 3" : ""))
