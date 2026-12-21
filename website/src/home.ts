import {$,icon,copyString} from './shared'
import './light'
import './chart'
import {comparisons,playground} from '../lab'
import {syntax} from '../scripts/syntax.mjs'
import cards from '../.generated/gallery.json'
import './release.css'

// Short views are slices of the exact programs exercised at build time.
const focus:Record<string,[number,number]> = {
  img:[3,5],http:[4,6],excel:[3,5],db:[4,6],ai:[3,5],game:[4,6],
}
for (const {key,title,caption,code,result} of cards) {
  const card=document.createElement('article')
  card.className='lib-card'
  const [a,b]=focus[key]
  const excerpt=code.split('\n').slice(a,b).map(line=>line.trim()).join('\n')
  const link='/docs/module-std.'+key+'.html'
  card.innerHTML='<header><a href="'+link+'">std.'+key+' ↗</a><b>'+title+'</b></header>'+
    '<p>'+caption+'</p><pre><code>'+syntax(excerpt,'velo')+'</code></pre>'+
    '<div class="result">输出 <samp></samp></div>'+
    '<details><summary>完整程序</summary><div class="codeblock"><div class="codebar"><span>'+key+
    '.vl</span><button type="button" data-copy-code>复制</button></div><pre><code>'+syntax(code,'velo')+'</code></pre></div></details>'
  card.querySelector('samp')!.textContent=result.replaceAll('\n',' → ')
  $('lib-list').append(card)
}

const languages=['velo','python','cpp'] as const
const names={velo:'Velo',python:'Python',cpp:'C++'}
function makeCode(code:string,language:keyof typeof names,filename?:string){
  const pane=document.createElement('section')
  pane.className='code-pane '+language
  const lines=code.replaceAll('\r','').split('\n')
  const loc=lines.filter(s=>s.trim()&&!s.trim().startsWith(language==='cpp'?'//':'#')).length
  const head=document.createElement('div');head.className='pane-head'
  const img=document.createElement('img')
  img.src=language==='velo'?'/brand/velo-icon.svg':'/'+language+'.svg';img.alt=''
  const title=document.createElement('b');title.textContent=filename||names[language]
  const badge=document.createElement('span');badge.textContent=loc+' 行'
  const copy=document.createElement('button');copy.title='复制 '+names[language]+' 代码';copy.setAttribute('aria-label',copy.title);copy.append(icon('copy'));copy.onclick=()=>copyString(code)
  head.append(img,title,badge,copy)
  const screen=document.createElement('div');screen.className='screen'
  const count=document.createElement('pre');count.textContent=lines.map((_,i)=>i+1).join('\n');count.setAttribute('aria-hidden','true')
  const pre=document.createElement('pre')
  const el=document.createElement('code')
  el.innerHTML=syntax(code,language)
  pre.append(el);screen.append(count,pre)
  pane.append(head,screen);return pane
}
let compare=0,trial=0
function switches(id:string,items:readonly {title:string}[],select:(index:number)=>void){
  const buttons=items.map((item,index)=>{
    const button=document.createElement('button')
    button.textContent=item.title
    $(id).append(button)
    button.onclick=()=>show(index)
    return button
  })
  function show(index:number){
    buttons.forEach((b,i)=>b.setAttribute('aria-pressed',String(index===i)))
    select(index)
  }
  show(0);return show
}
switches('compare-menu',comparisons,index=>{
  compare=index
  $('programs').replaceChildren(...languages.map(lang=>makeCode(comparisons[index][lang],lang)))
})
const input=$<HTMLTextAreaElement>('stdin'), output=$('stdout'), execute=$<HTMLButtonElement>('execute')
function reset(){
  input.value=playground[trial].input
  output.textContent='点击运行，查看输出';output.className='waiting'
}
const show=switches('play-menu',playground,index=>{
  trial=index
  const item=playground[index]
  $('source').replaceChildren(makeCode(item.velo,'velo',item.id+'.vl'))
  $('hint').textContent=item.hint;reset()
})
$('run-this').onclick=()=>show(compare)
$('reset').onclick=reset
execute.onclick=async()=>{
  const id=trial
  execute.disabled=true;output.className='waiting';output.textContent='运行中…'
  try{
    const result=await playground[id].run(input.value)
    if(id===trial){output.className='';output.textContent=result.trimEnd()}
  }catch(error){
    if(id===trial){output.className='failure';output.textContent=error instanceof Error?error.message:String(error)}
  }finally{execute.disabled=false}
}
input.addEventListener('keydown',e=>{if(e.key==='Enter'&&(e.ctrlKey||e.metaKey))execute.click()})
