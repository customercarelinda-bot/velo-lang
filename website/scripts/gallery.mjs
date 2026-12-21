import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {mkdtempSync, mkdirSync, readFileSync, writeFileSync} from 'node:fs'
import {resolve} from 'node:path'
const cards=[
  {
    "key": "img",
    "title": "Pillow 风格修图",
    "caption": "裁切图像，再缩放为缩略图",
    "expected": "64 × 64"
  },
  {
    "key": "http",
    "title": "本机 HTTP",
    "caption": "注册路由，向它发一次请求",
    "expected": "[42]"
  },
  {
    "key": "excel",
    "title": "Excel 工作簿",
    "caption": "写入一张表，按列名取回成绩",
    "expected": "98"
  },
  {
    "key": "db",
    "title": "本地数据库",
    "caption": "按玩家标识写入和读取记录",
    "expected": "980"
  },
  {
    "key": "ai",
    "title": "行为状态机",
    "caption": "看见目标后追击，进入射程后攻击",
    "expected": "chase\nattack"
  },
  {
    "key": "game",
    "title": "游戏场景",
    "caption": "关闭暂停面板，返回战场",
    "expected": "battle"
  }
]

export function verifyGallery(compiler) {
  const root=mkdtempSync('../target/gallery-v5-')
  const out=cards.map(({key,title,caption,expected})=>{
    const code=readFileSync('lab/gallery/'+key+'.vl','utf8').replaceAll('\r','').trimEnd()
    const cwd=resolve(root,key)
    mkdirSync(cwd)
    writeFileSync(resolve(cwd,'main.vl'),code+'\n')
    const options={cwd, timeout:30000, encoding:'utf8', env:{...process.env,VELOPLAY_HEADLESS:'1',VELOPLAY_AUDIO:'silent',VELO_SAVE_DIR:cwd}}
    execFileSync(compiler,['check','main.vl'],options)
    const result=execFileSync(compiler,['run','main.vl'],options).replaceAll('\r','').replace(/\n$/,'')
    assert.equal(result,expected,'std.'+key)
    return {key,title,caption,code,result}
  })
  writeFileSync('.generated/gallery.json',JSON.stringify(out))
  console.log('Gallery check + run: '+out.length+'/'+cards.length)
}
