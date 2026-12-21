// Reuse both release artifacts verbatim. The bundled runtime carries the
// game's own ABI, which can be newer than the three original demos.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { unzipSync, zipSync } from 'fflate'
import { listing, player } from './games.mjs'

const project = '../examples/games/velo_defender_5'
const release = '../dist/defender'
const game = 'games/defender'
const desktop = 'VeloDefender.exe'
const expected = ['assets.vpak', 'game.wasm', 'index.html', 'velo_play.js', 'velo_play_bg.wasm']

function screenshot(name) {
  const path = 'defender-'+name+'.png'
  return readFileSync(existsSync('../target/'+path) ? '../target/'+path : 'media/'+path)
}

function sourceArchive() {
  const files = {}
  function add(name) {
    files[name] = readFileSync(join(project, name))
  }
  function visit(dir) {
    for (const entry of readdirSync(join(project, dir), {withFileTypes:true})) {
      const name = dir + '/' + entry.name
      if (entry.isDirectory()) visit(name)
      else {
        assert(entry.isFile(), 'Unsupported game project entry ' + name)
        add(name)
      }
    }
  }
  for (const name of ['velo.toml','app.ico']) add(name)
  visit('src')
  visit('assets')
  // Only runtime inputs invalidate the two bundles. Include the Velo atlas
  // builder and its source images so the downloaded project can regenerate art.
  const inputs = Object.keys(files)
  add('README.md')
  visit('tools')
  return { inputs, files, archive:zipSync(files, {level:0, mtime:new Date(2000,0,1)}) }
}

function artifacts() {
  const webPath = join(release, 'VeloDefender.zip')
  const exePath = join(release, 'desktop', desktop)
  const { inputs, files, archive } = sourceArchive()
  for (const path of [webPath,exePath]) {
    const built = statSync(path).mtimeMs
    for (const name of inputs) {
      assert(statSync(join(project,name)).mtimeMs <= built, path + ' 比 ' + name + ' 旧，请先重新打包游戏。')
    }
  }
  const bundle = unzipSync(readFileSync(webPath), {
    filter(file) {
      assert(expected.includes(file.name) && file.originalSize <= 25_000_000, 'Unexpected web file ' + file.name)
      return true
    }
  })
  assert.deepEqual(Object.keys(bundle).sort(), expected)
  for (const name of ['game.wasm','velo_play_bg.wasm']) assert(WebAssembly.validate(bundle[name]),name)
  const exe = readFileSync(exePath)
  const pack = bundle['assets.vpak']
  assert.equal(exe.readUInt16BE(), 0x4d5a)
  assert.equal(exe.subarray(-8).toString(), 'VPAKEND1')
  assert.equal(exe.readBigUInt64LE(exe.length-16), BigInt(pack.length))
  assert(exe.subarray(-16-pack.length,-16).equals(pack), '桌面与网页的游戏资产不一致，请重新打包。')
  const sha256 = createHash('sha256').update(exe).digest('hex')
  const title = '长夜守望'
  const {page,script} = player(Buffer.from(bundle['index.html']).toString(),title,'./player.js')
  const code = files['src/main.vl'].toString().replaceAll('\r\n','\n')
  const info = listing('defender',title,code,'fn start_level(', 'fn tr(')
  const output = {
    ...bundle,
    'index.html':Buffer.from(page),
    'player.js':Buffer.from(script),
    'poster.png':screenshot('battle'),
    'title.png':screenshot('title'),
    [desktop]:exe,
    [desktop+'.sha256']:Buffer.from(sha256+'  '+desktop+'\n'),
    'VeloDefender-source.zip':archive,
  }
  for (const [name,bytes] of Object.entries(output)) {
    assert(bytes.length > 0 && bytes.length < 25_000_000, 'Invalid site artifact '+name)
  }
  return { output, metadata:JSON.stringify({...info, bytes:exe.length, sha256}) }
}

export function publishDefender() {
  const {output,metadata} = artifacts()
  mkdirSync(join('public',game),{recursive:true})
  for (const [name,bytes] of Object.entries(output)) writeFileSync(join('public',game,name),bytes)
  mkdirSync('.generated',{recursive:true})
  writeFileSync('.generated/defender.json',metadata)
  console.log('Velo Defender V · ' + output[desktop+'.sha256'].toString().trim())
}

export function verifyDefender() {
  const {output,metadata} = artifacts()
  assert(readFileSync('.generated/defender.json','utf8')===metadata,'Stale Defender source listing')
  assert.deepEqual(readdirSync(join('dist',game)).sort(), Object.keys(output).sort())
  for (const [name,bytes] of Object.entries(output)) {
    assert(readFileSync(join('dist',game,name)).equals(bytes),'Stale Defender artifact '+name)
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) publishDefender()
