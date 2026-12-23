import assert from 'node:assert/strict'
import { test } from 'node:test'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { checkOrder } from './guard.mjs'
import { stamp } from './version.mjs'
import { deploy } from './netlify.mjs'

const rc = 'v5.0.1-rc.1'
const stable = 'v5.0.1'
const base = 'v5.0.0'
function temp(t) {
  const dir = mkdtempSync(join(tmpdir(), 'velo-ci-'))
  t.after(() => rmSync(dir, {recursive:true, force:true}))
  return dir
}

test('reject old, malformed and overflowing Windows release tags', () => {
  for (const tag of [base, base + '-rc.1','v5.0.01','v5.0.2/../a', 'v5.0.65536', 'v5.0.1-rc.01', 'v6.0.1', stable + '\n']) {
    assert.throws(() => checkOrder(tag, base))
  }
  assert.throws(() => checkOrder(rc, stable))
  assert.throws(() => checkOrder(stable, 'v5.1.0'))
  assert.throws(() => checkOrder(stable, stable))
  assert.deepEqual(checkOrder(rc, base), {version:rc.slice(1), preview:true})
  assert.deepEqual(checkOrder('v5.10.0', 'v5.9.9'), {version:'5.10.0', preview:false})
})

for (const tag of [rc,stable]) test('stamp all release manifests together ' + tag, t => {
  const dir = temp(t)
  const copy = file => {
    const path = join(dir,file)
    mkdirSync(dirname(path), {recursive:true})
    copyFileSync(file,path)
  }
  const json = ['website','apps/velo-studio','editors/vscode'].flatMap(d => [d + '/package.json', d + '/package-lock.json'])
  json.push('apps/velo-studio/src-tauri/tauri.conf.json')
  const cargo = ['','apps/velo-studio/src-tauri/'].flatMap(d => [d + 'Cargo.toml', d + 'Cargo.lock'])
  for (const file of [...json,...cargo,'CHANGELOG_V5.md']) copy(file)
  stamp(dir, tag)
  const read = file => readFileSync(join(dir, file),'utf8')
  for (const file of json) {
    const manifest = JSON.parse(read(file))
    assert.equal(manifest.version, tag.slice(1))
    if (manifest.packages) assert.equal(manifest.packages[''].version, manifest.version)
  }
  for (const file of cargo) assert(read(file).includes('version = "' + tag.slice(1) + '"'), file)
  assert(read('CHANGELOG_V5.md').includes('/releases/tag/' + tag))
})

const site = '00000000-0000-0000-0000-000000000001'
const previous = '1'.repeat(24)
const draft = '2'.repeat(24)
const live = '3'.repeat(24)
const repo = 'customercarelinda-bot/velo-lang'
const previewInfo = {context:'deploy-preview', published_at:null}
function fixture(t,tag,{created = {draft:true}, details = {draft:true}} = {}) {
  const dir = temp(t)
  const env = {GITHUB_REF_NAME:tag, VELO_RELEASE_VERSION:tag.slice(1), GITHUB_REPOSITORY:repo, NETLIFY_AUTH_TOKEN:'test'}
  writeFileSync(join(dir, 'index.html'), 'https://github.com/' + repo + '/releases/download/' + tag + '/test')
  writeFileSync(join(dir, '测试 file.txt'), 'test')
  const posted = [], transfers = []
  let current = previous
  const request = async (url,opts) => {
    if (url.startsWith('https://api.github.com/')) {
      assert(!opts.headers)
      return Response.json({tag_name:tag})
    }
    assert(url.startsWith('https://api.netlify.com/api/v1/'))
    assert.equal(opts.headers.Authorization,'Bearer test')
    if (url.endsWith('/sites/velo-lang.netlify.app'))
      return Response.json({id:site,name:'velo-lang',published_deploy:{id:current}})
    if (opts.method === 'POST') {
      const body = JSON.parse(opts.body)
      const endpoint = new URL(url)
      assert.equal(endpoint.pathname,'/api/v1/sites/' + site + '/deploys')
      if (body.draft) assert.equal(endpoint.searchParams.get('draft'),'true')
      posted.push(body.draft)
      if (!body.draft) current = live
      return Response.json({site_id:site,id:body.draft ? draft : live,...(body.draft ? created : {draft:false}),
        required:[body.files['/测试 file.txt']]})
    }
    if (opts.method === 'PUT') {
      transfers.push('PUT')
      assert(url.endsWith('/files/' + encodeURIComponent('测试 file.txt')))
      assert.equal(opts.body.toString(),'test')
      return new Response()
    }
    assert.equal(opts.method,'GET')
    const id = url.endsWith('/deploys/' + draft) ? draft : live
    assert(url.endsWith('/deploys/' + id))
    transfers.push('GET')
    return Response.json({site_id:site, id, state:'ready', ...(id === draft ? details : {draft:false})})
  }
  return {env,dir,posted,transfers,puts:()=>transfers.filter(x=>x==='PUT').length,
    run:mode=>deploy(mode,env,dir,request)}
}

test('no token or RC promotion fails before any writes', async t => {
  const f = fixture(t,rc)
  await assert.rejects(f.run('promote'), /Only stable/)
  await assert.rejects(deploy('draft',{...f.env,NETLIFY_AUTH_TOKEN:''},f.dir), /NETLIFY_AUTH_TOKEN/)
  assert.equal((await f.run('draft')).origin,'https://' + draft + '--velo-lang.netlify.app')
  assert.deepEqual(f.posted,[true])
  assert.equal(f.puts(),1)
})

test('manual recovery only deploys candidates from main, without promoting', async t => {
  const dispatch = {GITHUB_EVENT_NAME:'workflow_dispatch', GITHUB_REF:'refs/heads/main', GITHUB_REF_NAME:'main'}
  const f = fixture(t,rc,{created:previewInfo})
  Object.assign(f.env,dispatch)
  await assert.rejects(f.run('promote'), /Only RC previews/)
  f.env.GITHUB_REF = 'refs/heads/other'
  await assert.rejects(f.run('draft'), /Only RC previews/)
  Object.assign(f.env,dispatch)
  await f.run('draft')
  assert.deepEqual(f.posted,[true])
  const prod = fixture(t,stable)
  Object.assign(prod.env,dispatch)
  await assert.rejects(prod.run('draft'), /Only RC previews/)
  assert.deepEqual(prod.posted,[])
})

test('missing draft flag can be confirmed by an unpublished deploy-preview on creation or lookup', async t => {
  for (const created of [previewInfo, {}]) {
    const f = fixture(t,rc,{created,details:previewInfo})
    const result = await f.run('draft')
    assert.equal(result.deploy,draft)
    assert.equal(result.previous,previous)
    assert.deepEqual(f.posted,[true])
    assert.equal(f.puts(),1)
    if (!created.context) assert.deepEqual(f.transfers.slice(0,2),['GET','PUT'])
  }
})

const unsafePreviews = [
  {...previewInfo,draft:false},
  {context:'production',published_at:null},
  {context:'production',draft:true},
  {...previewInfo,published_at:'2026-12-23T00:00:00Z'},
]
test('reject contradictory, published or unconfirmed deployments before uploading files', async t => {
  // A later positive lookup must never override explicit negative evidence.
  for (const created of unsafePreviews) {
    const f = fixture(t,rc,{created,details:previewInfo})
    await assert.rejects(f.run('draft'))
    assert.deepEqual(f.posted,[true])
    assert.equal(f.puts(),0)
  }
  for (const details of [...unsafePreviews,{}]) {
    const f = fixture(t,rc,{created:{},details})
    await assert.rejects(f.run('draft'))
    assert.deepEqual(f.posted,[true])
    assert.deepEqual(f.transfers,['GET'])
  }
})

test('stable promotion rechecks unpublished preview context when the draft flag is omitted', async t => {
  const details = {...previewInfo}
  const f = fixture(t,stable,{created:previewInfo,details})
  const output = await f.run('draft')
  Object.assign(f.env,{DRAFT_ID:output.deploy,DRAFT_DIGEST:output.digest,PREVIOUS_ID:output.previous})
  delete details.context
  await assert.rejects(f.run('promote'))
  assert.deepEqual(f.posted,[true])
  details.context = 'deploy-preview'
  details.published_at = '2026-12-23T00:00:00Z'
  await assert.rejects(f.run('promote'))
  assert.deepEqual(f.posted,[true])
  details.published_at = null
  assert.equal((await f.run('promote')).origin,'https://velo-lang.netlify.app')
  assert.deepEqual(f.posted,[true,false])
})

test('stable promotion requires the same tested files and current production', async t => {
  const f = fixture(t,stable)
  const output = await f.run('draft')
  Object.assign(f.env,{DRAFT_ID:output.deploy,DRAFT_DIGEST:output.digest,PREVIOUS_ID:live})
  await assert.rejects(f.run('promote'), /Production changed/)
  f.env.PREVIOUS_ID = output.previous
  writeFileSync(join(f.dir,'测试 file.txt'),'changed')
  await assert.rejects(f.run('promote'), /Site files changed/)
  writeFileSync(join(f.dir,'测试 file.txt'),'test')
  assert.equal((await f.run('promote')).origin,'https://velo-lang.netlify.app')
  assert.deepEqual(f.posted,[true,false])
})
