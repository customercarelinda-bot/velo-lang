import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { parseTag } from './version.mjs'

export function checkOrder(tag, latest) {
  const next = parseTag(tag)
  assert.match(latest, /^v5\.\d+\.\d+$/)
  const [, minor, patch] = next.version.split('-')[0].split('.').map(Number)
  const [, lastMinor, lastPatch] = latest.split('.').map(Number)
  assert(minor > lastMinor || (minor === lastMinor && patch > lastPatch), 'Refusing to replace or downgrade Latest')
  return next
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const {GITHUB_REF_NAME: tag, GITHUB_REPOSITORY: repo, GITHUB_OUTPUT: output} = process.env
  parseTag(tag)
  assert.equal(repo, 'customercarelinda-bot/velo-lang')
  const git = (...args) => execFileSync('git', args, {encoding:'utf8'}).trim()
  assert.equal(git('rev-parse', 'refs/tags/' + tag + '^{commit}'), git('rev-parse', 'HEAD'))
  git('merge-base', '--is-ancestor', 'HEAD', 'origin/main')
  const api = 'https://api.github.com/repos/' + repo + '/releases/'
  const headers = {Authorization: 'Bearer ' + process.env.GH_TOKEN}
  const res = await fetch(api + 'latest', {headers})
  assert.equal(res.status, 200, 'Cannot verify latest release')
  const {version, preview} = checkOrder(tag, (await res.json()).tag_name)
  const existing = await fetch(api + 'tags/' + tag, {headers})
  assert.equal(existing.status, 404, 'Tag must have no existing release')
  appendFileSync(output, 'version=' + version + '\npreview=' + preview + '\n')
}
