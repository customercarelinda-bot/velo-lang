import {mkdirSync, readFileSync, writeFileSync, copyFileSync, existsSync, statSync, readdirSync} from 'node:fs'
import {join, resolve, dirname} from 'node:path'
import {createHash} from 'node:crypto'
import {execFileSync} from 'node:child_process'
import {marked, Renderer} from 'marked'
import {syntax} from './syntax.mjs'
import {publishGames} from './games.mjs'
import {publishDefender} from './defender.mjs'
import {benchmarkName, readRelease, releaseDir as release, siteDir, version} from './release.mjs'
import {verifyGallery} from './gallery.mjs'
import {zipSync,unzipSync} from 'fflate'
import assert from 'node:assert/strict'

process.chdir(siteDir)
mkdirSync('.generated',{recursive:true})
const ext=process.platform==='win32'?'.exe':''
const local=resolve('../target/release/velo'+ext)
const studio=resolve('../apps/velo-studio/src-tauri/resources/tools/velo'+ext)
const velo=process.env.VELO_BIN ? resolve('..',process.env.VELO_BIN) : (existsSync(studio)?studio:local)
const read=path=>readFileSync(path,'utf8').replaceAll('\r\n','\n')
function write(path,str){mkdirSync(dirname(path),{recursive:true});writeFileSync(path,str)}
function copy(path,out){mkdirSync(dirname(out),{recursive:true});copyFileSync(path,out)}
assert.equal(JSON.parse(read('package.json')).version,version)
assert.equal(JSON.parse(read('../apps/velo-studio/src-tauri/tauri.conf.json')).version,version)
const {tag,assets}=readRelease()
assert.equal(read(join(release,assets.changelog.name)),read('../CHANGELOG_V5.md'))
for(const name of ['velo-logo-master.png','velo-icon.svg','png/velo-logo-128.png'])
  copy('../assets/icons/'+name,'public/brand/'+name)
if(ext) execFileSync('pwsh.exe',['-NoProfile','-File','../benchmarks/v4_arena/package.ps1'],{stdio:'inherit'})
const sourceZip='../target/bench47/'+benchmarkName
const sources=unzipSync(readFileSync(sourceZip))
assert.deepEqual(Buffer.from(sources['benchmarks/v5_results.json']),readFileSync('../benchmarks/v5_results.json'))
copy(sourceZip,'public/benchmarks/'+benchmarkName)
copy('../benchmarks/v5_results.json','public/benchmarks/v5_results.json')
const data=JSON.parse(read('../benchmarks/v5_results.json'))
assert.equal(data.release,version)
assert.equal(data.compilers.velo,'velo '+version)
assert.equal(data.runs,10)
assert.equal(data.warmups,3)
// Verify the timed compiler and support files inside the actual CLI distribution.
const cliZip=readFileSync(join(release,assets.cli.name))
for(const name of ['velo.exe','velo_rt.lib','velo-host.pe','stdlib.vlib']){
  const bytes=unzipSync(cliZip,{filter:f=>f.name===name})[name]
  assert(bytes?.length,name)
  assert.equal(createHash('sha256').update(bytes).digest('hex'),data.toolchain_sha256[name],name)
}
if(data.cases.length!==6) throw Error('缺少真实的六项基准')
for (const item of data.cases) {
  assert.equal(item.jit_output_md5,item.output_md5,item.id+' JIT result')
  assert.deepEqual(Object.keys(item.variants).sort(),['cpp','python','tuned','velo'])
}
for(const item of data.cases) for(const v of Object.values(item.variants)){
  assert(v.available && v.verified_runs===14 && v.samples_ms.every(n=>Number.isFinite(n)&&n>0))
  for(const [path,digest] of Object.entries(v.source_md5))assert.equal(createHash('md5').update(sources[path]).digest('hex'),digest,path)
  const s=v.samples_ms.toSorted((a,b)=>a-b)
  if(v.output_md5!==item.output_md5||s.length!==10||Math.abs(v.median_ms-(s[4]+s[5])/2)>1e-6)throw Error(item.id+' 样本或 MD5 异常')
}
const run=(exe,args,opts={})=>execFileSync(exe,args,{stdio:'inherit',...opts})
// Publish only what the native compiler and the browser preset validator ran.
// Run this build only on a reviewed checkout. The verifier executes local code.
mkdirSync('../target',{recursive:true})
const rust=resolve('../.tools/cargo/bin/rustc'+ext)
const env=existsSync(rust)?{...process.env,CARGO_HOME:resolve('../.tools/cargo'),RUSTUP_HOME:resolve('../.tools/rustup')}:process.env
assert.equal(execFileSync(velo,['--version'],{encoding:'utf8'}).trim(),'velo '+version)
if(existsSync(rust)) env.PATH=dirname(rust)+(ext?';':':')+process.env.PATH
run('cargo',['run','--locked','-p','velo-doc','--example','verify_all_docs'],{cwd:'..',env:{...env,VELO_BIN:velo}})
verifyGallery(velo)
run(process.execPath,['tools/verify_game_dev.mjs','--only-showcase'],{cwd:'..',env:{...env,VELO_BIN:velo,VELOPLAY_HEADLESS:'1',VELOPLAY_AUDIO:'silent'}})
publishGames()
publishDefender()
run(process.execPath,['lab/verify.mjs','--write'],{env:{...env,VELO:velo}})
run(velo,['test','--doc','stdlib'],{cwd:'..'})
// Self-contained file:// edition. The online catalog also keeps its original URLs.
run(velo,['doc','stdlib','-o','website/public/docs'],{cwd:'..'})
run(velo,['doc','stdlib','-o','website/public/reference'],{cwd:'..'})
const index=JSON.parse(read('public/docs/search_index.json'))
const modules=index.filter(entry=>entry.kind==='module')
const sourcesInTree=readdirSync('../stdlib',{recursive:true}).filter(path=>/\.vlh?$/.test(path)).map(path=>path.replaceAll('\\','/')).sort()
assert.deepEqual(modules.map(m=>m.file).sort(),sourcesInTree)
assert(index.length>modules.length)
write('.generated/modules.json',JSON.stringify(modules.map(m=>({name:m.name,path:'/reference/'+m.url}))))
const sky='../examples/games/masterclass_v5/'
const materials={}
for(const path of readdirSync(sky,{recursive:true})) {
  const file=path.replaceAll('\\','/')
  if(/^(assets|src|tools)\//.test(file)||['app.ico','velo.toml'].includes(file)){
    if(statSync(sky+file).isFile())materials[file]=readFileSync(sky+file)
  }
}
write('public/lessons/SkyRelay.zip',zipSync(materials,{mtime:new Date(2000,0,1)}))
copy(sky+'preview.png','public/lessons/sky.png')
copy('../docs/SPEC_V5_LTS.md','public/lessons/SPEC_V5_LTS.md')
const aliases={
  'SPEC_V5_LTS.md':'/lessons/SPEC_V5_LTS.md',
  'GAME_DEV_MASTERCLASS_V5.md':'/gamedev/',
  'LEARN_VELO_V5.md':'/learn/',
  '../examples/games/masterclass_v5/':'/lessons/SkyRelay.zip',
  '../examples/games/velo_defender_5/src/main.vl':'/play/#defender',
  '../examples/games/velo_defender_5/README.md':'/games/defender/VeloDefender-source.zip',
}
for(const [file,output] of [['LEARN_VELO_V5.md','guide'],['GAME_DEV_MASTERCLASS_V5.md','game-guide']]){
  const text=read('../docs/'+file)
  const anchors=new Map([...text.matchAll(/<a id="([a-z0-9-]+)"><\/a>\s*\n## /gi)].map(([_,id],i)=>['#'+id,'#step-'+(i+1)]))
  const toc=[]
  const renderer=new Renderer()
  renderer.html=()=>''
  renderer.image=({href,text})=>{
    assert.equal(href,'../examples/games/masterclass_v5/preview.png')
    return '<img loading="lazy" alt="'+text+'" src="/lessons/sky.png">'
  }
  renderer.code=({text,lang})=>{
    const label=(lang||'text').split(/\s+/)[0].replace(/[^a-z0-9_+-]/gi,'')
    return '<div class="codeblock"><div class="codebar"><span>'+label+'</span><button type="button" data-copy-code>复制</button></div><pre><code>'+syntax(text,label)+'</code></pre></div>'
  }
  renderer.heading=function({depth,tokens}){
    const label=this.parser.parseInline(tokens)
    if(depth===2){
      const id='step-'+(toc.length+1)
      toc.push({id,label:label.replace(/<[^>]+>/g,'').replace(/^([一二三四五六七八九十]+、|\d+\.\s*)/,'')})
      return '<h2 id="'+id+'">'+label+'</h2>'
    }
    return '<h'+depth+'>'+label+'</h'+depth+'>'
  }
  renderer.link=function({href,tokens}){
    const body=this.parser.parseInline(tokens)
    let url=anchors.get(href) || aliases[href]
    if(!url){
      const name=href.split('#')[0]
      assert(/^(\.\.\/(apps\/velo-studio|examples|stdlib|benchmarks)\/|GAME_BUNDLE\.md)/.test(name),href)
      const path=resolve('../docs',name)
      assert(path.startsWith(resolve('..')+(ext?'\\':'/')) && /\.(md|vl|toml|csv)$/.test(name),href)
      url='/lessons/'+name.replace(/^\.\.\//,'')
      copy(path,'public'+url)
    }
    return '<a href="'+url+'">'+body+'</a>'
  }
  const html=marked.parse(text,{renderer,async:false})
  assert.equal(toc.length,10,file)
  write('public/lessons/'+file,text)
  write('.generated/'+output+'.json',JSON.stringify({html,toc}))
}
console.log('Velo Studio',assets.setup.bytes,'bytes · sha256',assets.setup.sha256,tag)
