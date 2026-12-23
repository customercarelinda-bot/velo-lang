// No npm dependencies or package scripts in the step that receives the Netlify token.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { appendFileSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { pathToFileURL } from 'node:url'
import { parseTag } from './version.mjs'

const domain = 'velo-lang.netlify.app'
const repository = 'customercarelinda-bot/velo-lang'
const production = 'https://' + domain
const api = 'https://api.netlify.com/api/v1'
const idPattern = /^[a-f0-9]{24}$/

// Netlify can omit the draft flag. Require affirmative evidence before sending files.
function checkPreview(info) {
  assert(info.draft === undefined || info.draft === true, 'Netlify rejected draft mode')
  if (info.context !== undefined) assert.equal(info.context, 'deploy-preview')
  assert(!info.published_at, 'Netlify deploy already published')
  return info.draft === true || info.context === 'deploy-preview'
}

function siteFiles(dir, tag) {
  const files = {}, paths = new Map()
  function walk(path) {
    for (const entry of readdirSync(join(dir, path), {withFileTypes:true})) {
      const key = path + '/' + entry.name
      if (entry.isDirectory()) walk(key)
      else {
        assert(entry.isFile(), 'Unexpected symlink or special file')
        // The Netlify file digest API expects SHA-1. Release checksums use SHA-256.
        const hash = createHash('sha1').update(readFileSync(join(dir, key))).digest('hex')
        files[key] = hash
        paths.set(hash, key)
      }
    }
  }
  walk('')
  assert(readFileSync(join(dir, 'index.html'), 'utf8').includes('https://github.com/' + repository +
    '/releases/download/' + tag + '/'), 'Website does not match tag')
  const digest = createHash('sha256').update(JSON.stringify(files)).digest('hex')
  return {files, paths, digest}
}

export async function deploy(mode, env, dir, request = fetch) {
  const retry = env.GITHUB_EVENT_NAME === 'workflow_dispatch'
  const tag = retry ? 'v' + env.VELO_RELEASE_VERSION : env.GITHUB_REF_NAME
  const {version, preview} = parseTag(tag)
  assert.equal(env.GITHUB_REPOSITORY, repository)
  assert.equal(version, env.VELO_RELEASE_VERSION)
  const draft = mode === 'draft'
  if (retry) assert(env.GITHUB_REF === 'refs/heads/main' && preview && draft, 'Only RC previews may be retried')
  assert(draft || (mode === 'promote' && !preview), 'Only stable versions may change production')
  assert(env.NETLIFY_AUTH_TOKEN, 'Set NETLIFY_AUTH_TOKEN in GitHub Actions secrets, then re-run the failed deploy job')
  const {files, paths, digest} = siteFiles(dir, tag)
  async function call(path, method = 'GET', body) {
    const headers = {Authorization:'Bearer ' + env.NETLIFY_AUTH_TOKEN}
    if (body) headers['Content-Type'] = method === 'PUT' ? 'application/octet-stream' : 'application/json'
    const res = await request(api + path, {method, body, headers, redirect:'error', signal:AbortSignal.timeout(90000)})
    if (!res.ok) throw Error('Netlify ' + method + ' failed, HTTP ' + res.status)
    if (method !== 'PUT') return res.json()
  }
  const getSite = () => call('/sites/' + domain)
  const site = await getSite()
  assert.equal(site.name, 'velo-lang')
  assert.match(site.id, /^[a-f0-9-]{36}$/)
  const previous = site.published_deploy.id
  assert.match(previous, idPattern)
  if (!draft) {
    assert.equal(env.PREVIOUS_ID, previous, 'Production changed since preview')
    assert.equal(env.DRAFT_DIGEST, digest, 'Site files changed since preview')
    assert.match(env.DRAFT_ID, idPattern)
    const tested = await call('/deploys/' + env.DRAFT_ID)
    assert(tested.site_id === site.id && tested.state === 'ready' && checkPreview(tested))
    const latest = await request('https://api.github.com/repos/' + repository + '/releases/latest',
      {signal:AbortSignal.timeout(15000)})
    assert(latest.ok && (await latest.json()).tag_name === tag, 'Refusing to promote a superseded release')
  }
  const result = await call('/sites/' + site.id + '/deploys' + (draft ? '?draft=true' : ''), 'POST',
    JSON.stringify({draft, files, title:'Velo ' + tag + (draft ? ' preview' : '')}))
  assert.match(result.id, idPattern)
  assert.equal(result.site_id, site.id)
  const path = '/deploys/' + result.id
  if (draft) {
    assert.notEqual(result.id, previous, 'Deploy ID must differ from production')
    if (!checkPreview(result)) {
      const details = await call(path)
      assert.equal(details.site_id, site.id)
      assert(checkPreview(details), 'Cannot confirm Netlify preview context')
    }
  } else {
    assert(result.draft === false || (result.draft === undefined && result.context === 'production'))
  }
  for (const hash of new Set(result.required ?? [])) {
    const key = paths.get(hash)
    assert(key, 'Unexpected digest in Netlify response')
    await call(path + '/files' + key.split('/').map(encodeURIComponent).join('/'), 'PUT', readFileSync(join(dir, key)))
  }
  for (let i = 0; i < 100; i++) {
    const state = await call(path)
    assert(!['error','failed','canceled'].includes(state.state), 'Netlify deploy failed')
    if (draft) checkPreview(state)
    if (state.state === 'ready') {
      const now = (await getSite()).published_deploy.id
      if (draft) assert.equal(now, previous, 'Production changed during preview')
      if (draft || now === result.id) {
        const origin = draft ? 'https://' + result.id + '--' + domain : production
        return {origin, previous, deploy:result.id, digest}
      }
    }
    await sleep(3000)
  }
  throw Error('Timed out waiting for Netlify')
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const output = await deploy(process.argv[2], process.env, 'website/dist')
  console.log('Netlify', process.argv[2], output.origin, 'previous production', output.previous)
  for (const [k,v] of Object.entries(output)) appendFileSync(process.env.GITHUB_OUTPUT, k + '=' + v + '\n')
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, 'Netlify ' + process.argv[2] + ' ' + output.origin + '\n')
}
