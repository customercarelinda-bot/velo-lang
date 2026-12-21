import { $ } from './shared'
import examples from '../.generated/games.json'
import defender from '../.generated/defender.json'
import './play.css'

const games = [defender,...examples]
const info = [
  {type:'战役塔防', en:'Velo Defender V', code:'A* 寻路与布防', mission:'从风铃草原到极光冰原，守住三座灯塔，抵挡 18 波进攻。三种塔各有两条升级路线，点击已建的塔做出选择。',
   controls:[['1 / 2 / 3','选塔后点击 + 建造'],['空格','迎战 / 暂停'],['Q + 点击','向目标释放天火'],['F','切换一倍 / 两倍速'],['主菜单 L','切换中文 / 英文']]},
  {type:'策略塔防', en:'Mosskeep', code:'自动索敌与追踪弹', mission:'在林间铺设水晶塔，拦下五波入侵者。把金币花在新塔还是升级上？',
   controls:[['点击基座','建塔或升级'],['空格','出击 / 暂停'],['R','重新开局']]},
  {type:'物理弹射', en:'Yuzu Sling', code:'飞行轨迹与碰撞破坏', mission:'三次机会，击破十个木箱。试着打掉下层的支点，让重力帮你完成连击。',
   controls:[['拖动松开','瞄准发射'],['方向键','微调角度'],['空格 / R','发射 / 重来']]},
  {type:'3D 探索', en:'Amber Court', code:'移动、碰撞与收集', mission:'在浮空庭院中寻找五枚日晶。沿着雷达上的金色标记前进，绕过树干与门柱。',
   controls:[['WASD','移动'],['← / →','转向'],['按住画面','朝触点前进'],['空格 / R','冲刺 / 重玩']]}
]
$('desktop-size').textContent=(defender.bytes/1e6).toFixed(1)+' MB'
$('defender-download').querySelector('.game-digest')!.setAttribute('title',defender.sha256)
let current = -1
const buttons = games.map(({name,title}, i) => {
  const link=document.createElement('a')
  link.href='#'+name
  link.innerHTML='<img alt="" width="160" height="90" src="/games/'+name+'/poster.png"><span><b>'+title+'</b><small>'+info[i].en+'</small></span>'
  $('selection').append(link)
  return link
})
function listing(full:boolean) {
  const item=games[current]
  $('portion').setAttribute('aria-pressed',String(!full))
  $('entire').setAttribute('aria-pressed',String(full))
  $('portion').textContent='节选 '+item.first+'–'+item.last+' 行'
  $('entire').textContent='全文 '+item.lines+' 行'
  $('listing').innerHTML=full?item.source:item.snippet
  $('listing').parentElement!.scrollTo(0,0)
}
function choose(){
  const i=Math.max(0,games.findIndex(g=>location.hash==='#'+g.name))
  if(current===i)return
  current=i
  const game=games[i], about=info[i]
  const featured=game.name===defender.name
  for(const [n,el] of buttons.entries())el.setAttribute('aria-current',n===i?'true':'false')
  const frame=$<HTMLIFrameElement>('player')
  frame.title='在线试玩 · '+game.title
  frame.src='/games/'+game.name+'/'+(location.search==='?gl=1'?'?gl=1':'')
  $('game-type').textContent=(featured?about.en:'0'+(i+1))+' / '+about.type
  $('game-name').textContent=game.title
  $('objective').textContent=about.mission
  $('bindings').innerHTML=about.controls.map(([input,verb])=>'<div><dt>'+input+'</dt><dd>'+verb+'</dd></div>').join('')
  $('section-title').textContent=about.code
  $('defender-download').hidden=$('source-note').hidden=!featured
  $('source-name').textContent=featured?'下载工程 ZIP':'下载完整 .vl'
  $<HTMLAnchorElement>('save-source').href='/games/'+game.name+'/'+(featured?'VeloDefender-source.zip':game.name+'.vl')
  listing(false)
}
$('portion').onclick=()=>listing(false)
$('entire').onclick=()=>listing(true)
addEventListener('hashchange',choose)
choose()
