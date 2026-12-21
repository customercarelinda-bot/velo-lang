import {$,icon} from './shared'
import list from '../.generated/modules.json'
const search=$<HTMLInputElement>('filter')
function render(){
  const items=list.filter(m=>m.name.toLowerCase().includes(search.value.trim().toLowerCase()))
  $('modules').replaceChildren()
  for(const m of items){
    const link=document.createElement('a');link.href=m.path;link.append(m.name,icon('arrow-right'))
    $('modules').append(link)
  }
  if(!items.length)$('modules').textContent='没有匹配的模块，请换一个关键词。'
}
search.oninput=render
render()
