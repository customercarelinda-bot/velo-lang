import {$} from './shared'
const languages=['velo','cpp','tuned','python'] as const
type Lane=typeof languages[number]
type Measure='median_ms'|'peak_mb'|'main_loc'
interface Stats { available:boolean; median_ms:number; main_loc:number; peak_mb:number }
interface Case { id:string; variants:Record<Lane,Stats>; description:string }
interface Report {cases:Case[]; hardware:{cpu:string,logical_cpus:number,os:string}; warmups:number;runs:number;flags:Record<Lane,string>;compilers:Record<string,string>}
const names={velo:'Velo',cpp:'C++ -O3',tuned:'C++ 手调',python:'Python 3'}
const titles:Record<string,string>={sort:'百万整数排序',hash:'哈希表读写',graph:'建图与 BFS',matrix:'矩阵乘法',sieve:'素数筛',text:'文本聚合'}
const measures={median_ms:['中位耗时','ms'],peak_mb:['峰值内存','MB'],main_loc:['代码行数','行']}
let measure:Measure='median_ms'
const visible=new Set<Lane>(languages)
function render(data:Report){
  const root=$('chart');root.replaceChildren()
  for(const item of data.cases){
    const row=document.createElement('div');row.className='bars'
    const heading=document.createElement('b');heading.textContent=titles[item.id];heading.title=item.description
    row.append(heading)
    const list=languages.filter(l=>visible.has(l))
    const bound=Math.max(1,...list.map(l=>item.variants[l][measure]||0))
    for(const k of list){
      const stats=item.variants[k],n=stats[measure]
      const line=document.createElement('div');line.className='bar '+k
      const tag=document.createElement('span');tag.textContent=names[k]
      const track=document.createElement('div'), fill=document.createElement('i')
      if(n!=null)fill.style.width=n/bound*100+'%'
      const value=document.createElement('span')
      value.textContent=n==null?'未运行':n.toFixed(measure==='main_loc'?0:2)+' '+measures[measure][1]
      track.append(fill);line.append(tag,track,value)
      if(measure==='median_ms'&&n)line.title=names[k]+' 耗时是 Velo 的 '+(n/item.variants.velo.median_ms).toFixed(2)+' 倍'
      row.append(line)
    }
    root.append(row)
  }
}
async function init(){
  const res=await fetch('/benchmarks/v5_results.json')
  if(!res.ok)throw Error('HTTP '+res.status)
  const data:Report=await res.json()
  const win=(k:Lane)=>data.cases.filter(c=>c.variants[k].available&&c.variants.velo.median_ms<c.variants[k].median_ms).length

  $('bench-intro').textContent='本轮 '+data.cases.length+' 项端到端测试中，Velo 有 '+win('cpp')+' 项快于常规 C++，'+win('tuned')+' 项快于手调 C++，'+win('python')+' 项快于 Python。每组单独定标，条形越短，数值越小。'
  $('machine').textContent=data.hardware.cpu.replaceAll('(R)','').replaceAll('(TM)','')+'  ·  预热 '+data.warmups+' 次，实测 '+data.runs+' 次'
  $('methods').textContent=data.hardware.os+'，'+data.compilers.cpp+'，'+data.compilers.python+'。计时包含进程启动和 I/O。每次都核对标准输出字节与 MD5。峰值内存取十次中最高值，代码行数只统计主文件的有效行。Velo 使用 --fast，常规与手调 C++ 分别使用 '+data.flags.cpp+' 和 '+data.flags.tuned+'。'
  for(const key of Object.keys(measures) as Measure[]){
    const b=document.createElement('button');b.textContent=measures[key][0]
    b.setAttribute('aria-pressed',String(measure===key))
    b.onclick=()=>{
      measure=key
      $('units').querySelectorAll('button').forEach(btn=>btn.setAttribute('aria-pressed',String(b===btn)))
      render(data)
    }
    $('units').append(b)
  }
  for(const k of languages){
    const b=document.createElement('button');b.className=k;b.setAttribute('aria-pressed','true')
    b.append(document.createElement('i'),names[k]);b.title='显示或隐藏 '+names[k]
    b.onclick=()=>{
      if(visible.has(k)){if(visible.size===1)return;visible.delete(k)}else visible.add(k)
      b.setAttribute('aria-pressed',String(visible.has(k)));render(data)
    }
    $('legend').append(b)
  }
  render(data)
}
init().catch(()=>{$('chart').textContent='实测数据读取失败，请刷新或下载原始 JSON。'})
