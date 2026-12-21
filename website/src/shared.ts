import {createElement, Download, CirclePlay, Copy, Menu, X, ArrowRight, CodeXml, ChartNoAxesColumn, SquareTerminal, Monitor, type IconNode} from 'lucide'
export const $=<T extends HTMLElement=HTMLElement>(id:string)=>document.getElementById(id) as T
const icons:Record<string,IconNode>={download:Download,play:CirclePlay,copy:Copy,menu:Menu,'arrow-right':ArrowRight,code:CodeXml,chart:ChartNoAxesColumn,terminal:SquareTerminal,monitor:Monitor}
export function icon(key:string){
  const el=createElement(icons[key],{'stroke-width':'1.8','aria-hidden':'true',width:'18',height:'18'})
  return el
}
const burger=document.querySelector<HTMLButtonElement>('.hamburger')!
function nav(show:boolean){
  $('nav').classList.toggle('open',show)
  burger.setAttribute('aria-expanded',String(show))
  burger.replaceChildren(createElement(show?X:Menu))
}
burger.onclick=()=>nav(!$('nav').classList.contains('open'))
document.addEventListener('keydown',e=>{if(e.key==='Escape')nav(false)})
document.addEventListener('click',e=>{
  // nav() replaces the clicked SVG before this event bubbles to document.
  if(!e.composedPath().includes(burger)&&$('nav').classList.contains('open'))nav(false)
  const copy=(e.target as Element).closest<HTMLElement>('[data-copy-code]')
  if(copy)copyString(copy.closest('.codeblock')!.querySelector('code')!.textContent!)
})
let timer:number
export async function copyString(text:string){
  const toast=$('toast')
  try{await navigator.clipboard.writeText(text);toast.innerText='已复制到剪贴板'}
  catch{toast.innerText='请手动复制显示的内容';if(/^[a-f0-9]{64}$/.test(text))location.hash='release'}
  toast.hidden=false;clearTimeout(timer);timer=window.setTimeout(()=>toast.hidden=true,1900)
}
document.querySelectorAll<HTMLElement>('[data-icon]').forEach(n=>{
  const name=n.dataset.icon!
  if(name==='windows')n.className='win-mark'
  else n.replaceWith(icon(name))
})
document.querySelectorAll<HTMLButtonElement>('[data-sha]').forEach(button=>{
  button.onclick=()=>copyString($('sha-'+button.dataset.sha).textContent!)
})
