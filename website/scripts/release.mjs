import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

export const version = '5.0.0'
export const releaseDir = fileURLToPath(new URL('../../dist/release-v' + version + '/', import.meta.url))
const files = {
  setup: ['VeloStudio-Setup-5.0.0-x64.exe', 'Windows x64 安装版 · 自带编译器、LSP、DAP 和标准库'],
  portable: ['VeloStudio-5.0.0-win64-portable.zip', 'Windows x64 绿色版 · 解压后启动 Studio'],
  cli: ['velo-cli-5.0.0-x86_64-windows.zip', 'Windows x64 命令行工具 · 编译器、LSP、DAP 和标准库'],
  vsix: ['velo-lang-5.0.0.vsix', '编辑器扩展 · VS Code、Cursor、Trae'],
  changelog: ['CHANGELOG_V5.md'],
  checksums: ['CHECKSUMS-SHA256.txt'],
}

export function readRelease(repository = process.env.VELO_GITHUB_REPOSITORY ?? 'customercarelinda-bot/velo-lang') {
  assert(/^[A-Za-z0-9][A-Za-z0-9-]{0,38}\/[A-Za-z0-9_][A-Za-z0-9._-]{0,99}$/.test(repository),
    'VELO_GITHUB_REPOSITORY must be owner/repository')
  const source = 'https://github.com/' + repository
  const tag = source + '/releases/tag/v' + version
  const base = source + '/releases/download/v' + version + '/'
  const manifest = readFileSync(join(releaseDir, files.checksums[0]), 'utf8').trim().split(/\r?\n/)
  const assets = {}
  for (const [id, [name, label]] of Object.entries(files)) {
    const data = readFileSync(join(releaseDir, name))
    const sha256 = createHash('sha256').update(data).digest('hex')
    assert(data.length > 0, name)
    if (id === 'setup') assert.equal(data.readUInt16BE(0), 0x4d5a, name)
    if (id !== 'checksums') assert(manifest.includes(sha256 + '  ' + name), name + ' SHA-256')
    const size = (data.length / 1e6).toFixed(data.length < 1e6 ? 2 : 1) + ' MB'
    assets[id] = {name, label, url:base + name, sha256, bytes:data.length, size}
  }
  assert.equal(manifest.length, Object.keys(files).length - 1, 'Unexpected SHA-256 entries')
  return {source, tag, assets}
}

// Render ordinary HTTPS anchors so saving a file needs neither JS nor a cross-origin fetch.
export function releaseHtml(html, {source, tag, assets}) {
  const rows = Object.entries(assets).filter(([, asset]) => asset.label).map(([id, asset]) =>
    `<div><a id="${id}" href="${asset.url}"><i data-icon="download"></i>${asset.name}</a>
      <span class="size" title="${asset.bytes} bytes">${asset.size}</span><span>${asset.label}</span></div>
    <div class="checksum"><span>SHA-256</span><code id="sha-${id}">${asset.sha256}</code>
      <button data-sha="${id}" aria-label="复制 ${asset.name} 的 SHA-256"><i data-icon="copy"></i></button></div>`
  )
  return html.replaceAll(' data-download>', ` data-download href="${assets.setup.url}">`)
    .replace('{{setup-size}}', assets.setup.size)
    .replace('<!-- release-files -->', rows.join('\n'))
    .replace('{{checksums}}', assets.checksums.url)
    .replace('{{changelog}}', assets.changelog.url)
    .replace('{{source}}', source)
    .replace('{{tag}}', tag)
}
