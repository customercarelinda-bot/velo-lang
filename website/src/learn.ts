import {$} from './shared'
const book=document.body.dataset.page==='game-guide'
  ? (await import('../.generated/game-guide.json')).default
  : (await import('../.generated/guide.json')).default
$('guide').innerHTML=book.html
const chapters=$('toc')
const toggle=document.createElement('button')
toggle.id='chapters'
toggle.setAttribute('aria-controls','toc')
const narrow=matchMedia('(max-width:850px)')
function showIndex(open:boolean){
  toggle.setAttribute('aria-expanded',String(open))
  toggle.textContent=open?'收起目录  −':'章节目录  ＋'
}
chapters.before(toggle)
showIndex(false)
narrow.addEventListener('change',()=>showIndex(false))
chapters.addEventListener('click',e=>{
  if(narrow.matches && (e.target as Element).closest('a'))showIndex(false)
})
toggle.onclick=()=>showIndex(toggle.getAttribute('aria-expanded')!=='true')
for(const {label,id} of (book.toc as {label:string,id:string}[])){
  const link=document.createElement('a')
  const num=document.createElement('span')
  num.textContent=id.slice(5).padStart(2,'0')
  link.append(num,label)
  link.href='#'+id
  $('toc').append(link)
}
const headings=Array.from(document.querySelectorAll<HTMLElement>('#guide h2[id]'))
const links=$('toc').querySelectorAll('a')
let current=-1
function follow(){
 const index=Math.max(0,headings.findLastIndex(h=>h.getBoundingClientRect().top<150))
 if(index===current)return
 current=index
 links.forEach((a,i)=>a.classList.toggle('current',index===i))
}
addEventListener('scroll',follow,{passive:true})
follow()
if(location.hash)$(location.hash.slice(1))?.scrollIntoView()
