// Only scan trusted local build outputs and reviewed Git objects.
import { execFileSync } from 'node:child_process'
import { homedir } from 'node:os'
import { readFileSync, readdirSync } from 'node:fs'
import { join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { releaseDir } from './release.mjs'
import { unzipSync } from 'fflate'

const root = fileURLToPath(new URL('../../', import.meta.url))
const mode = process.argv[2]
if (!['--index', '--release', '--site'].includes(mode)) throw Error('Choose --index, --release or --site')
const locations = new Set()
for (const path of [resolve(root), homedir(), process.env.CARGO_HOME, process.env.RUSTUP_HOME, process.env.GITHUB_WORKSPACE, process.env.RUNNER_TEMP]) {
  if (!path) continue
  const base = resolve(root, path)
  if (base.length < 5) continue
  for (const p of [base, base.replaceAll('\\', '/'), base.replaceAll('\\', '\\\\')]) {
    locations.add(p)
    locations.add(p.toLowerCase())
  }
}
const needles = [...locations].flatMap(p => [Buffer.from(p), Buffer.from(p, 'utf16le')])
const credentials = /-----BEGIN (?:[A-Z0-9 ]* )?PRIVATE KEY-----|\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{60,}|AKIA[0-9A-Z]{16}|npm_[a-zA-Z0-9]{36,})\b|https?:\/\/[^\s/:@]+:[^\s/@]+@|_authToken\s*=\s*[\w-]{10,}/
const privateName = /(?:^|[/\\])(?:\.env(?:\.(?!example$|sample$).*)?|credentials(?:\.toml)?|id_(?:rsa|ed25519)|[^/\\]+\.(?:pfx|p12|key|pem|keystore))$/i
const issues = []
let count = 0
function check(name, data, depth = 0) {
  count++
  if (privateName.test(name)) issues.push([name, 'private filename'])
  if (needles.some(b => data.includes(b))) issues.push([name, 'local build path'])
  if (!data.subarray(0, 8192).includes(0) && credentials.test(data.toString('utf8'))) {
    issues.push([name, 'possible credential'])
  }
  if (/\.(?:zip|vsix)$/i.test(name)) {
    if (depth >= 3) throw Error('Unexpected nested archive')
    for (const [entry, bytes] of Object.entries(unzipSync(data))) {
      check(name + '/' + entry, Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength), depth + 1)
    }
  }
}
function checkTree(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const file = join(dir, entry.name)
    if (entry.isDirectory()) checkTree(file)
    else if (entry.isFile()) check(relative(root, file), readFileSync(file))
    else throw Error('Unexpected link in output')
  }
}
if (mode === '--index') {
  const git = (args, input) => execFileSync('git', args, { input, cwd: root, maxBuffer: 128 * 1024 * 1024 })
  const files = git(['ls-files', '--stage', '-z']).toString().split('\0').filter(Boolean).map(line => {
    const match = /^100(?:644|755) ([a-f0-9]+) 0\t(.+)$/u.exec(line)
    if (!match) throw Error('Unexpected Git index entry')
    return { hash: match[1], name: match[2] }
  })
  if (!files.length) throw Error('Empty Git index')
  const blobs = git(['cat-file', '--batch'], files.map(f => f.hash + '\n').join(''))
  let offset = 0
  for (const { hash, name } of files) {
    const end = blobs.indexOf(10, offset)
    const [id, type, size] = blobs.toString('ascii', offset, end).split(' ')
    if (id !== hash || type !== 'blob' || !/^\d+$/.test(size)) throw Error('Unexpected Git object')
    check(name, blobs.subarray(end + 1, end + 1 + Number(size)))
    offset = end + Number(size) + 2
  }
  if (offset !== blobs.length) throw Error('Incomplete Git object scan')
} else {
  checkTree(mode === '--release' ? releaseDir : join(root, 'website/dist'))
}
for (const [name, reason] of issues) console.error(reason, name)
console.log(mode, count, 'files and archive entries,', issues.length, 'findings')
if (issues.length) process.exitCode = 1
