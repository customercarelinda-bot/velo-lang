import {readdirSync,readFileSync,existsSync,statSync} from 'node:fs'
import {join,resolve,dirname} from 'node:path'
import {benchmarkName,readRelease,siteDir,title,version} from './release.mjs'
import assert from 'node:assert/strict'
import {verifyDefender} from './defender.mjs'
process.chdir(siteDir)
const root=resolve('dist')
const {source,tag,assets}=readRelease()
const home=readFileSync(join(root,'index.html'),'utf8')
assert(home.includes('<title>'+title) && home.includes('GitHub Releases · v'+version))
assert(home.includes('href="/benchmarks/'+benchmarkName+'"'))
assert(!existsSync(join(root,'downloads')), 'Do not deploy duplicate Release assets')
for (const [id,url] of Object.entries({'github-repo':source,tag})) assert(home.includes('id="'+id+'" href="'+url+'"'),id)
for (const [id,asset] of Object.entries(assets)) {
  assert(home.includes('id="'+id+'" href="'+asset.url+'"'),asset.name)
  if(asset.label) {
    assert(home.includes('title="'+asset.bytes+' bytes">'+asset.size+'</span>'),asset.name)
    assert(home.includes('id="sha-'+id+'">'+asset.sha256+'</code>'),asset.name)
    assert(home.includes('data-sha="'+id+'"'),id)
  }
}
const files=readdirSync(root,{recursive:true}).map(String)
let checked=0
for(const page of files.filter(p=>p.endsWith('.html'))){
  const html=readFileSync(join(root,page),'utf8')
  if(['index.html','play/index.html','learn/index.html','gamedev/index.html'].includes(page.replaceAll('\\','/'))){
    const links=html.match(/<a [^>]*data-download[^>]*>/g)??[]
    assert(links.length && links.every(a=>a.includes('href="'+assets.setup.url+'"')),page+' installer')
  }
  for(const [,v] of html.matchAll(/(?:src|href)="([^"]+)"/g)){
    if(v.startsWith('#')||/^\w+:/.test(v))continue
    const local=decodeURI(v.split(/[?#]/)[0])
    let path=local.startsWith('/')?join(root,local):join(root,dirname(page),local)
    if(existsSync(path)&&statSync(path).isDirectory())path=join(path,'index.html')
    assert.ok(existsSync(path),page+' --> '+v)
    checked++
  }
}
for(const p of ['learn/index.html','docs/index.html','reference/index.html','reference/search_index.json','benchmarks/v5_results.json','studio.jpg','gamedev/index.html','docs/search_index.json','_headers','_redirects'])assert.ok(files.some(f=>f.replaceAll('\\','/')===p),p)
verifyDefender()
assert.equal(files.filter(f=>f.endsWith('.wasm')).length,9)
for(const file of ['play/index.html','learn/game/index.html','games/player.js','games/velo_play.js','games/velo_play_bg.wasm'])
  assert(existsSync(join(root,file)),file)
for(const name of ['tower_defense','angry_slingshot','voxel_arena_3d']){
  const base=join(root,'games',name)
  assert(WebAssembly.validate(readFileSync(join(base,'game.wasm'))))
  assert.equal(readFileSync(join(base,'assets.vpak')).subarray(0,4).toString(),'VPAK')
  assert.equal(readFileSync(join(base,name+'.vl'),'utf8'),readFileSync('../examples/games/showcase/'+name+'.vl','utf8').replaceAll('\r\n','\n'))
}
for(const name of ['LEARN_VELO_V5.md','GAME_DEV_MASTERCLASS_V5.md','SPEC_V5_LTS.md']){
  assert.equal(readFileSync('dist/lessons/'+name,'utf8').replaceAll('\r\n','\n'),readFileSync('../docs/'+name,'utf8').replaceAll('\r\n','\n'))
}
for(const guide of ['game-guide','guide']){
  const {html,toc}=JSON.parse(readFileSync('.generated/'+guide+'.json'))
  assert.equal(toc.length,10)
  for(const [,url] of html.matchAll(/(?:src|href)="([^"]+)"/g)){
    if(url.startsWith('#'))assert(toc.some(h=>h.id===url.slice(1)),url)
    else assert(existsSync(join(root,url.split('#')[0])),url)
    checked++
  }
}
for(const {key} of JSON.parse(readFileSync('.generated/gallery.json')))assert(existsSync(join(root,'docs','module-std.'+key+'.html')))
for(const name of ['v5_results.json',benchmarkName]){
  const original=name.endsWith('.zip')?'../target/bench47/':'../benchmarks/'
  assert(readFileSync('dist/benchmarks/'+name).equals(readFileSync(original+name)))
}
assert(readFileSync('dist/docs/index.html').equals(readFileSync('public/docs/index.html')))
assert(readFileSync('dist/docs/search_index.json').equals(readFileSync('public/docs/search_index.json')))
assert.equal(JSON.parse(readFileSync('dist/benchmarks/v5_results.json')).release,version)
for(const file of files) {
  const stat=statSync(join(root,file))
  if(stat.isFile()) assert(stat.size < 25_000_000 && stat.size>0,file)
  assert(!/VeloStudio-Setup-4|v4_results|learn-velo-v4/.test(file),file)
}
console.log(checked+' links and resources checked, 9 Wasm modules, 4 games, 2 guides, API index, benchmark, 6 GitHub Release links and local checksums verified.')
