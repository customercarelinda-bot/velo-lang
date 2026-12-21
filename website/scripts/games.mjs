import assert from 'node:assert/strict'
import { readFileSync, writeFileSync, copyFileSync, mkdirSync } from 'node:fs'
import { syntax } from './syntax.mjs'

const games = [
  ['tower_defense', '青苔哨塔', '# 每座塔同时', 'if active and (lives == 0'],
  ['angry_slingshot', '柚子弹弓', 'fn velocity(', 'fn targets('],
  ['voxel_arena_3d', '琥珀空庭', 'fn main():', null],
]

export function listing(name, title, code, start, end) {
  const lines=code.trimEnd().split('\n')
  const a=lines.findIndex(line=>line.trimStart().startsWith(start))
  const b=end?lines.findIndex(line=>line.trimStart().startsWith(end)):lines.length
  assert(a>=0 && b>a, 'Check source anchors: '+name)
  const snippet=lines.slice(a,b)
  const indent=Math.min(...snippet.filter(l=>l.trim()).map(l=>l.length-l.trimStart().length))
  return {name,title,lines:lines.length,first:a+1,last:b,source:syntax(code,'velo'),
    snippet:syntax(snippet.map(line=>line.slice(indent)).join('\n').trimEnd(),'velo')}
}

// Retain the actual bundle bootstrap and imports. Externalize the script for
// the site's CSP and keep one copy of the engine for all three games.
export function publishGames() {
  const list = []
  const shared = new Map()
  for (const [name,title,start,end] of games) {
    const checked = '../target/game-dev/'+name+'/'
    const bundle = checked+'dist/web/'
    const dir = 'public/games/'+name+'/'
    mkdirSync(dir,{recursive:true})
    for (const file of ['game.wasm','assets.vpak']) copyFileSync(bundle+file,dir+file)
    const code = readFileSync(checked+name+'.vl','utf8')
    assert.equal(code,readFileSync('../examples/games/showcase/'+name+'.vl','utf8').replaceAll('\r\n','\n'))
    writeFileSync(dir+name+'.vl',code)
    copyFileSync('media/'+name+'.png',dir+'poster.png')
    list.push(listing(name,title,code,start,end))
    const {page, script}=player(readFileSync(bundle+'index.html','utf8'), title, '../player.js')
    writeFileSync(dir+'index.html',page)
    for(const [path,bytes] of [
      ['velo_play.js',readFileSync(bundle+'velo_play.js')],
      ['velo_play_bg.wasm',readFileSync(bundle+'velo_play_bg.wasm')],
      ['player.js',Buffer.from(script.replace("load('velo_play_bg.wasm'","load('../velo_play_bg.wasm'"))]
    ]){
      if(shared.has(path)) assert(bytes.equals(shared.get(path)), 'Inconsistent runtime '+path)
      else {shared.set(path,bytes);writeFileSync('public/games/'+path,bytes)}
    }
  }
  writeFileSync('.generated/games.json',JSON.stringify(list))
}

export function player(html, title, path) {
    const script = html.match(/<script type="module">([\s\S]+?)<\/script>/)
    assert(script, 'Expected a VeloPlay module in '+title)
    const style = `
      body{background:#0a1323;min-height:0;display:block}
      header,#cover .logo,#cover:before{display:none}
      main{width:100%;max-width:none;min-width:0}
      #stage{border-radius:0;outline:0;box-shadow:none}
      footer{padding:0 12px 0 18px;font-size:13px;height:48px}
      #cover{background:linear-gradient(0deg,#0208184a,#04132a12),url(./poster.png) center/cover}
      #status{border-radius:20px;background:#061428ed;padding:7px 18px}
      #start{display:flex;align-items:center;gap:10px;padding:14px 25px;color:white;background:#081831ed;box-shadow:0 4px 30px #0004;border:1px solid #ffffffa0;backdrop-filter:blur(12px)}
      #start:hover{background:#123764}
      #start svg{color:#5ef4e7}
      #title{font-size:13px;letter-spacing:.04em;color:#b1c4da}
      @media(max-width:500px){#start{padding:10px 16px;font-size:14px}}
    `
    const page=html.replace(script[0],'<script type="module" src="'+path+'"></script>')
      .replace('</style>',style+'</style>').replace('<title>VeloPlay</title>','<title>'+title+' · VeloPlay</title>')
      .replace('id="title">VeloPlay','id="title">'+title+'　/　VeloPlay')
    return { page, script:script[1] }
}
