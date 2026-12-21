// Runs trusted Velo programs on the local graphics adapter. Never use this
// verifier on an unreviewed Markdown file or an untrusted checkout.
import { readFileSync, mkdirSync, writeFileSync, existsSync, readdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { resolve, join } from 'node:path'
import { spawnSync } from 'node:child_process'
import assert from 'node:assert/strict'

const root = fileURLToPath(new URL('../', import.meta.url))
const ext = process.platform === 'win32' ? '.exe' : ''
const compiler = resolve(process.env.VELO_BIN || join(root, 'target/release/velo' + ext))
const work = join(root, 'target/game-dev')
const flags = process.argv.slice(2)
const checkOnly = flags.includes('--check-only')
const source = file => readFileSync(file, 'utf8').replaceAll('\r\n', '\n')
const env = { ...process.env, VELOPLAY_LESSON: '1', VELOPLAY_SHOWCASE_TEST: '1' }

function run(dir, ...args) {
  const result = spawnSync(compiler, args, { cwd: dir, env, encoding: 'utf8', windowsHide: true, timeout: 60000 })
  if (result.error) throw result.error
  if (result.status !== 0) throw Error(args.join(' ') + '\n' + result.stdout + result.stderr)
  if (args[0] === 'run' && result.stdout.trim()) console.log(result.stdout.trim())
}
function verify(dir, file, name, publish) {
  mkdirSync(dir, { recursive: true })
  run(dir, 'check', file)
  if (checkOnly) return
  run(dir, 'build', file, '-o', name + ext)
  assert(existsSync(join(dir, name + ext)))
  run(dir, 'run', file)
  if (publish) {
    run(dir, 'bundle', file, '-o', 'dist/' + name + ext)
    run(dir, 'bundle', file, '--web', '-o', 'dist/web')
    for (const path of ['game.wasm', 'velo_play_bg.wasm']) {
      assert(WebAssembly.validate(readFileSync(join(dir, 'dist/web', path))), path)
    }
  }
}
const failures = []
function test(label, fn) {
  try { fn(); console.log('OK', label) }
  catch (e) { console.error(label, e.message); failures.push(label) }
}
if (!flags.includes('--only-showcase')) {
  const text = source(flags.find(s => !s.startsWith('--')) || join(root, 'docs/LEARN_GAME_DEV.md'))
  const blocks = [...text.matchAll(/^\x60{3}velo[ \t]*\n([\s\S]*?)^\x60{3}[ \t]*$/gm)]
  assert.equal(blocks.length, 8, 'Expected one runnable program per lesson')
  assert.equal((text.match(/^\x60{3}velo/gm) || []).length, blocks.length, 'Unclosed code fence')
  for (const [i, [, code]] of blocks.entries()) {
    const dir = join(work, 'lesson-' + (i+1))
    test('lesson ' + (i+1), () => {
      if (!i) assert.equal(code.trim().split('\n').length, 10)
      assert.match(code, /\bassert\(/)
      mkdirSync(dir, { recursive: true })
      writeFileSync(join(dir, 'main.vl'), code)
      verify(dir, 'main.vl', 'Stars', i === 7)
    })
  }
}
if (flags.includes('--showcase') || flags.includes('--only-showcase')) {
  const games = join(root, 'examples/games/showcase')
  const files = readdirSync(games).filter(f => f.endsWith('.vl'))
  assert.equal(files.length, 3)
  for (const file of files) test(file, () => {
    const name = file.slice(0, -3)
    const dir = join(work, name)
    const code = source(join(games, file))
    assert.match(code, /VELOPLAY_SHOWCASE_TEST/)
    assert.match(code, /\bassert\w*\(/)
    mkdirSync(dir, { recursive: true })
    writeFileSync(join(dir, file), code)
    verify(dir, file, name, true)
  })
}
assert.equal(failures.length, 0, 'Failed: ' + failures.join(', '))
console.log(checkOnly ? 'All checks passed' : 'All selected games checked, compiled and run')
