// Stamp only the disposable release checkout, never the source branch or v5.0.0.
import assert from 'node:assert/strict'
import { readFileSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

export function parseTag(tag) {
  const match = /^v(5\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-rc\.(0|[1-9]\d*))?)$/.exec(tag)
  assert(match && match[0] === tag && (match[2] !== '0' || match[3] !== '0'),
    'Expected a new v5.x.y or v5.x.y-rc.N tag above v5.0.0')
  assert(match.slice(2).every(n => n === undefined || +n <= 65535), 'Windows file version component overflow')
  return {version: match[1], preview: match[4] !== undefined}
}

export function stamp(root, tag) {
  const {version, preview} = parseTag(tag)
  const changed = new Map()
  const read = file => readFileSync(resolve(root, file), 'utf8')
  const readJson = file => JSON.parse(read(file))
  const old = readJson('website/package.json').version
  const setJson = (file, lock = false) => {
    const data = readJson(file)
    for (const manifest of lock ? [data, data.packages['']] : [data]) {
      assert.equal(manifest.version, old, file)
      manifest.version = version
    }
    changed.set(file, JSON.stringify(data, null, 2) + '\n')
  }
  for (const dir of ['website', 'apps/velo-studio', 'editors/vscode']) {
    setJson(dir + '/package.json')
    setJson(dir + '/package-lock.json', true)
  }
  setJson('apps/velo-studio/src-tauri/tauri.conf.json')
  for (const dir of ['', 'apps/velo-studio/src-tauri/']) {
    const toml = dir + 'Cargo.toml', lock = dir + 'Cargo.lock'
    const manifest = read(toml)
    const line = 'version = "' + old + '"'
    const next = 'version = "' + version + '"'
    assert.equal(manifest.split(line).length, 2, toml)
    changed.set(toml, manifest.replace(line, next))
    let count = 0
    const packages = read(lock).split('[[package]]').map(block => {
      if (!/^\s*name = "velo-[\w-]+"\r?\nversion = /.test(block) || /\nsource = /.test(block)) return block
      assert(block.includes(line), lock)
      count++
      return block.replace(line, next)
    })
    assert(count > 0, lock)
    changed.set(lock, packages.join('[[package]]'))
  }
  const log = read('CHANGELOG_V5.md')
  const heading = '# Velo ' + version + (preview ? ' 发布候选版' : ' LTS')
  const release = 'https://github.com/' + (process.env.GITHUB_REPOSITORY ?? 'customercarelinda-bot/velo-lang') + '/releases/tag/' + tag
  changed.set('CHANGELOG_V5.md', heading + '\n\n[本版发行文件](' + release + ') 由 GitHub Actions 从标签 ' + tag +
    ' 构建。' + (preview ? '本次为自动发行流程验证，未替换正式版本。' : '') + '\n\n' +
    log.replace(/^# /gm, '## '))
  for (const [file, text] of changed) writeFileSync(resolve(root, file), text)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  assert.equal(process.env.GITHUB_ACTIONS, 'true', 'Stamp only in a disposable Actions checkout')
  stamp(process.cwd(), 'v' + process.env.VELO_RELEASE_VERSION)
}
