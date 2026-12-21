import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { createElement, type IconNode, FilePlus2, FolderOpen, Save, Undo2, Redo2, FileCode2,
  Hammer, Play, Square, Bug, Flame, ChevronDown, ChevronRight, FileText, X, Minus,
  Files, ListTree, FlaskConical, Folder, LayoutPanelLeft, RefreshCw, Sun, Moon,
  ChevronUp, Plus, CircleCheck, CircleX, TriangleAlert, Terminal, Trash2, Braces, Box,
  FileCog, CodeXml, SquareTerminal, PanelBottom, Clock3, Settings2, Zap, BookOpen,
  TextAlignStart, Rocket, FileInput, FileUp, Activity, Pause, CirclePlay, FileSearch, FileBox,
  Gamepad2, Images, Package, Globe, Cpu } from "lucide"
import { VeloEditor, type EditorHooks } from "./editor"
import { Samples } from "./samples"
import { Debugger } from "./debug"
import type { AssetPanel } from "./assets"
import { projectWizard, bundleWizard } from "./wizards"
import { undo,redo } from "@codemirror/commands"
import { EditorView } from "@codemirror/view"
import contest from "../examples/contest.vl?raw"
import "./style.css"

const win=getCurrentWindow()
const $=<T extends HTMLElement=HTMLElement>(id:string)=>document.getElementById(id) as T
function el<K extends keyof HTMLElementTagNameMap>(tag:K,cls="",text=""){
  const n=document.createElement(tag); n.className=cls;n.textContent=text;return n
}
const label=(text:string,cls="")=>el("span",cls,text)
const ico=(shape:IconNode,size=17)=>createElement(shape,{width:String(size),height:String(size),"stroke-width":"1.75","aria-hidden":"true"})
const iconFile=(name:string)=>{
  if(name.endsWith(".toml"))return ico(FileCog,16)
  const img=el("img","fileIcon");img.src=/\.vlh$/i.test(name)?"/velo-header.svg":"/velo-icon.svg";img.alt="";return img
}
let noteTimer=0
function toast(text:string,err=false){
  const n=$("notice");n.textContent=text;n.className=err?"bad":"";n.hidden=false
  clearTimeout(noteTimer);noteTimer=window.setTimeout(()=>n.hidden=true,err?6100:2800)
}
const fail=(e:unknown)=>toast(String(e),true)
type Action=()=>unknown
function act(fn:Action){Promise.resolve().then(fn).catch(fail)}
function btn(title:string,shape:IconNode|null,fn:Action,text="",cls=""){
  const b=el("button",cls);b.title=title;b.setAttribute("aria-label",title)
  if(shape)b.append(ico(shape));if(text)b.append(label(text))
  b.onclick=()=>act(fn);return b
}
const sep=()=>el("i","sep")
const dir=(p:string)=>p.slice(0,Math.max(p.lastIndexOf("\\"),p.lastIndexOf("/")))
const join=(p:string,n:string)=>p.replace(/[\\/]+$/,"")+"\\"+n
const leaf=(p:string)=>p.split(/[\\/]/).pop()||p
const ident=(p:string)=>p.toLowerCase().replaceAll("/","\\")
const norm=(s:string)=>s.replace(/^\uFEFF/,"").replace(/\r\n?/g,"\n")
const prefs=(k:string)=>localStorage.getItem("studio."+k)
const remember=(k:string,v:string)=>localStorage.setItem("studio."+k,v)
async function ask(title:string,msg:string,options:string[],start?:string){
  const d=$<HTMLDialogElement>("dialog"), field=d.querySelector("input")!,buttons=d.querySelector("div")!
  d.querySelector("h3")!.textContent=title;d.querySelector("p")!.textContent=msg
  buttons.replaceChildren();field.hidden=start===undefined;field.value=start??""
  for(const [i,s] of options.entries()){const b=el("button",i?"":"primary",s);b.value=s;buttons.append(b)}
  d.returnValue="";d.showModal();if(!field.hidden)field.select()
  await new Promise<void>(r=>d.addEventListener("close",()=>r(),{once:true}))
  return start!==undefined?(d.returnValue===options[0]?field.value:""):d.returnValue
}

type Menu=[string,string,Action,IconNode?] | null
function popup(anchor:HTMLElement,items:Menu[]){
  const box=$("popup")
  box.replaceChildren()
  for(const item of items){
    if(!item){box.append(el("hr"));continue}
    const [s,key,run,icon]=item
    const b=btn(s,icon||null,()=>{box.hidden=true;return run()},s)
    if(!icon)b.prepend(el("i"))
    b.append(el("kbd","",key));box.append(b)
  }
  const rect=anchor.getBoundingClientRect();box.hidden=false
  box.style.left=Math.max(4,Math.min(rect.left,innerWidth-box.offsetWidth-6))+"px"
  box.style.top=Math.min(rect.bottom+4,innerHeight-box.offsetHeight-6)+"px"
}
document.addEventListener("pointerdown",e=>{if(!$("popup").contains(e.target as Node))$("popup").hidden=true})
document.addEventListener("contextmenu",e=>{if(!(e.target as Element).closest("input,textarea,.cm-content"))e.preventDefault()})
interface Start {root:string;active:string;examples:string;drafts:string}
interface Entry {name:string;path:string;dir:boolean;asset?:[string,string]}
interface Tab {name:string;path:string;draft:boolean;raw:string|null;value:string;points:number[];line:number;column:number}
type Problems=Parameters<EditorHooks["diagnostics"]>[0]
type Outline=Parameters<EditorHooks["outline"]>[0]
const tabs:Tab[]=[]
let start:Start,tab:Tab,root="",outline:Outline=[],problems:Problems=[],buildIssues:Problems=[],dark=prefs("theme")!=="light"
let busy="",dock="terminal",side="explorer",debugFile="",debugInput="",showOutline=true,activeLine=0
let expand=new Set<string>(),files:Entry[]=[],seq=0
const dirty=(t:Tab)=>t.value!==norm(t.raw??"")
let assetUI:AssetPanel|undefined
const assetFolder=()=>tab&&!tab.draft?dir(tab.path):root
async function showAssets(entry?:Entry){
  const {AssetPanel}=await import("./assets")
  if(side!=="assets")return
  assetUI??=new AssetPanel($("assets"),toast)
  const [folder,path]=entry?.asset??[assetFolder(),undefined]
  await assetUI.open(folder,path)
}
const editor=new VeloEditor($("code"),{
  change(value){if(!tab)return;tab.value=value;drawTabs();if(buildIssues.length){buildIssues=[];renderIssues()}},
  cursor(line,column){if(tab){tab.line=line;tab.column=column}$("cursor").textContent="行 "+line+"，列 "+column},
  diagnostics(list){problems=list;renderIssues()},
  outline(list){outline=list;drawOutline()},
  breakpoint(line){
    if(!tab)return
    tab.points=tab.points.includes(line)?tab.points.filter(n=>n!==line):[...tab.points,line].sort((a,b)=>a-b)
    editor.markers(tab.points,activeLine)
    if(!debugFile||debugFile===tab.path)debuggerUI.update(tab.points,tab.path)
  },
  status(ready,reason){
    $("lsp").replaceChildren(ico(ready?CircleCheck:Activity,14),ready?"语言服务已连接":reason?"语言服务离线":"语言服务连接中")
    $("lsp").className=ready?"online":""
    $("lsp").title=reason??""
    if(reason)log("语言服务启动失败，"+reason+"\n","bad")
  }
})
function historyStep(forward=false){
  const view=EditorView.findFromDOM($("code").querySelector(".cm-content")!)
  if(view){(forward?redo:undo)(view);view.focus()}
}
function setTheme(){
  document.documentElement.classList.toggle("light",!dark);editor.theme(dark);remember("theme",dark?"dark":"light")
  $("theme").replaceChildren(ico(dark?Sun:Moon))
}
function markState(text="就绪",error=false){
  $("state").replaceChildren(ico(error?CircleX:busy?Activity:CircleCheck,14),text)
  $("state").className=error?"bad":""
}
const sampleUI=new Samples($("tests"),{
  async prepare(){ const p=await prepare();lock("samples","正在对拍");return p },
  finish(){unlock();if(tab)sampleUI.open(tab.path)},output:(s,err)=>log(s,err?"bad":""),error:fail,
})
const debuggerUI=new Debugger($("inspect"),{
  line:(path,line)=>act(async()=>{
    if(path&&ident(path)!==ident(tab.path))await openFile(path)
    editor.go(line)
    if(debugFile){activeLine=line;editor.markers(tab.points,line);markState("调试已暂停")}
  }),
  output:(s,err)=>log(s,err?"bad":""),error:fail,
  end(){debugFile="";activeLine=0;if(tab)editor.markers(tab.points);if(busy==="debug")unlock()}
})

function drawTabs(){
  const row=$("tabs"),scroll=row.scrollLeft;row.replaceChildren()
  for(const t of tabs){
    const b=el("div","tab"+(t===tab?" chosen":""));b.title=t.path;b.onclick=()=>select(t)
    b.onauxclick=e=>{if(e.button===1)act(()=>closeTab(t))}
    const x=btn("关闭",X,()=>closeTab(t),"",dirty(t)?"modified":"")
    x.addEventListener("click",e=>e.stopPropagation())
    b.append(iconFile(t.name),label(t.name),x);row.append(b)
  }
  row.scrollLeft=scroll
  $("caption").textContent=tab?tab.name+(dirty(tab)?" •":"")+"   —   "+leaf(root):""
}
function select(t:Tab){
  if(tab===t)return
  tab=t;const {line,column}=t
  buildIssues=[];activeLine=0
  editor.open(t.path,t.value);editor.markers(t.points);editor.go(line,column)
  if(side==="assets")act(()=>showAssets())
  if(busy!=="samples")sampleUI.open(t.path)
  if(!debugFile)debuggerUI.update(t.points,t.path)
  drawTabs();$("tabs").querySelector(".chosen")?.scrollIntoView({block:"nearest",inline:"nearest"})
  $("crumb").replaceChildren(ico(FolderOpen,15),label(t.draft?"草稿":leaf(dir(t.path))),ico(ChevronRight,13),iconFile(t.name),label(t.name))
  $("lang").textContent=/\.vlh$/i.test(t.name)?"Velo Header":t.name==="velo.toml"?"TOML":"Velo"
  document.querySelectorAll<HTMLElement>(".entry").forEach(n=>n.classList.toggle("selected",n.dataset.path===ident(t.path)))
}
async function openFile(path:string){
  const cached=tabs.find(t=>ident(t.path)===ident(path))
  if(cached){select(cached);return}
  const raw=await invoke<string>("read_source",{path})
  const t={name:leaf(path),path,raw,draft:false,value:norm(raw),points:[],line:1,column:1}
  tabs.push(t);select(t)
}
function createFile(template=false){
  if(!start)return
  const name=(template?"竞赛":"未命名")+"-"+(++seq)+".vl"
  const path=join(start.drafts,Date.now()+"-"+name)
  const t={name,path,draft:true,raw:null,value:template?norm(contest):"",points:[],line:1,column:1}
  tabs.push(t);select(t)
}
function choose(kind:string,name="",folder=root){return invoke<string|null>("choose",{kind,name,dir:folder})}
async function pick(kind="open"){
  const path=await choose(kind);if(!path)return
  if(kind==="folder"){await setRoot(path); return}
  await openFile(path);await setRoot(dir(path))
}
async function project(){
  checkBusy()
  const choice=await projectWizard();if(!choice)return
  const folder=await choose("project");if(!folder)return
  const path=await invoke<string>("new_project",{...choice,dir:folder})
  await setRoot(dir(dir(path)));await openFile(path)
  const game=!["script","contest"].includes(choice.template)
  if(!game)setHot(false)
  mode="jit";$<HTMLSelectElement>("mode").value=mode
  toast(game?"游戏工程已创建，按 F11 运行。将素材放入 assets 文件夹。":"工程已创建，按 F11 编译并运行。")
}
async function publish(preset:"desktop"|"itch-web"="desktop"){
  checkBusy()
  if(!tab||!/\.vl$/i.test(tab.path))throw Error("请打开一个 .vl 源文件")
  if(tab.draft&&!await save(tab))return
  const selected=await bundleWizard(tab.path,preset)
  if(selected)await run(selected==="desktop"?"bundle":"bundle-web")
}
async function save(t=tab,as=false,auto=false){
  if(!t)return false
  let path=t.path
  if(as||t.draft&&!auto){
    const dest=await choose("save",t.name,root===start.examples?"":root);if(!dest)return false
    path=/\.(vlh?|toml)$/i.test(dest)?dest:dest+".vl"
    if(tabs.some(x=>x!==t&&ident(x.path)===ident(path)))throw Error("该文件已在其他标签页打开")
  }
  const changed=ident(t.path)!==ident(path)
  if(!changed&&!dirty(t)&&t.raw!==null)return true
  let text=t.value
  if(t.raw?.includes("\r\n"))text=text.replaceAll("\n","\r\n")
  if(t.raw?.startsWith("\uFEFF"))text="\uFEFF"+text
  await invoke("save_source",{path,text,previous:changed?null:t.raw})
  t.raw=text
  if(changed){
    t.path=path;t.name=leaf(path);t.draft=false
    if(t===tab){editor.open(path,t.value);editor.markers(t.points);sampleUI.open(path);$("crumb").replaceChildren(ico(FolderOpen,15),leaf(dir(path)),ico(ChevronRight,13),iconFile(t.name),t.name)}
    if(!ident(path).startsWith(ident(root)+"\\"))await setRoot(dir(path))
    else await refresh()
  }else if(t===tab)editor.saved()
  drawTabs();if(!auto)toast("已保存 "+t.name);return true
}
async function confirmClose(t:Tab){
  if(!dirty(t))return true
  const a=await ask("保存对 "+t.name+" 的修改？","未保存的修改将丢失。",["保存","不保存","取消"])
  return a==="不保存"||a==="保存"&&await save(t)
}
async function closeTab(t:Tab){
  if(busy)throw Error("请先停止当前任务")
  if(!t||!await confirmClose(t))return
  const idx=tabs.indexOf(t);tabs.splice(idx,1)
  if(tab===t){if(tabs.length)select(tabs[Math.min(idx,tabs.length-1)]);else createFile()}
  drawTabs()
}
win.onCloseRequested(async e=>{
  e.preventDefault()
  if(busy&&await ask("退出 Velo Studio","当前任务将被终止。",["退出","取消"])!=="退出")return
  for(const t of [...tabs])if(!await confirmClose(t))return
  await win.destroy()
})
win.onDragDropEvent(e=>{if(e.payload.type==="drop"){
  const p=e.payload.paths[0];if(p)act(()=>/\.vlh?$|velo\.toml$/i.test(p)?openFile(p):setRoot(p))
}})
function showSide(id:string,asset?:Entry){
  if(id==="assets")act(()=>showAssets(asset))
  else if(side==="assets")assetUI?.close()
  side=id;document.querySelectorAll<HTMLElement>("#sidebar>div").forEach(d=>d.hidden=d.id!==side)
  document.querySelectorAll<HTMLElement>("#rail [data-side]").forEach(d=>d.classList.toggle("on",d.dataset.side===side))
  document.body.classList.toggle("compact",!side)
}
async function setRoot(path:string){
  root=path;expand=new Set([path,join(path,"src")]);showSide("explorer");await refresh();drawTabs()
}
let request=0
async function refresh(){
  const version=++request
  const items:Entry[]=[{name:leaf(root),dir:true,path:root}]
  async function read(path:string){
    const list=await invoke<Entry[]>("entries",{path})
    for(const entry of list){items.push(entry);if(entry.dir&&expand.has(entry.path))await read(entry.path)}
  }
  if(expand.has(root))await read(root)
  if(version!==request)return
  files=items;drawTree()
}
function drawTree(){
  const box=$("explorer"),top=el("div","sidehead","资源管理器"),tree=el("div","tree")
  top.append(label("","stretch"),btn("新建脚本",FilePlus2,()=>createFile()),btn("打开文件夹",FolderOpen,()=>pick("folder")),btn("刷新",RefreshCw,refresh))
  for(const f of files){
    const n=btn(f.path,null,async()=>{
      if(f.asset)return showSide("assets",f)
      if(!f.dir)return openFile(f.path)
      if(expand.has(f.path))expand.delete(f.path);else expand.add(f.path)
      await refresh()
    },"","entry")
    n.dataset.path=ident(f.path);const level=f.path.slice(root.length).split(/[\\/]/).length-1
    n.style.paddingLeft=(level*14+(f.dir?8:25))+"px"
    if(f.dir){const open=expand.has(f.path);n.append(ico(open?ChevronDown:ChevronRight,14),ico(open?FolderOpen:Folder,16));n.classList.add("directory")}
    else n.append(f.asset?ico(Images,16):iconFile(f.name))
    n.append(label(f.name));n.classList.toggle("selected",tab&&ident(f.path)===ident(tab.path));tree.append(n)
  }
  const symbols=el("div","symbols");symbols.id="symbols";box.replaceChildren(top,tree,symbols);drawOutline()
}
function drawOutline(){
  const container=$("symbols");if(!container)return
  const head=btn("代码大纲",showOutline?ChevronDown:ChevronRight,()=>{showOutline=!showOutline;drawOutline()},"代码大纲","outlineHead")
  head.append(label(String(outline.length),"badge"));container.replaceChildren(head)
  if(showOutline){
    const list=el("div","outlineList")
    for(const s of outline){
      const b=btn(s.name,[5,23].includes(s.kind)?Box:[6,12].includes(s.kind)?Braces:FileBox,()=>editor.go(s.line),s.name)
      b.append(label(String(s.line)));list.append(b)
    }
    if(!outline.length)list.append(label("暂无符号","quiet"))
    container.append(list)
  }
}
function renderIssues(){
  const all=tab?.name==="velo.toml"?[]:[...problems,...buildIssues]
  if($("nissues"))$("nissues").textContent=String(all.length)
  const list=$("issues");list.replaceChildren()
  if(!all.length)list.append(label("当前文件没有诊断信息","quiet"))
  for(const x of all){
    const row=btn("跳转至第 "+x.line+" 行",x.severity===1?CircleX:TriangleAlert,()=>editor.go(x.line,x.column),x.message,"issue "+(x.severity===1?"error":"warn"))
    row.append(label(x.line+":"+x.column));list.append(row)
  }
}
function log(s:string,cls=""){
  const out=$("log"),bottom=out.scrollHeight-out.scrollTop-out.clientHeight<60
  if(out.lastElementChild?.className===cls&&out.lastElementChild.textContent!.length<4096)
    out.lastElementChild.append(document.createTextNode(s))
  else out.append(label(s,cls))
  if(bottom||cls==="done")out.scrollTop=out.scrollHeight
}
function panel(key:string){
  if(key==="graph"&&!$<HTMLIFrameElement>("graph").srcdoc){act(()=>run("profile"));return}
  dock=key;document.body.classList.remove("fold")
  for(const id of ["terminal","graph","issues"]){
    $(id).hidden=id!==key;$("pick-"+id).classList.toggle("on",id===key)
  }
}
function fold(){
  document.body.classList.toggle("fold")
  $("fold").replaceChildren(ico(document.body.classList.contains("fold")?ChevronUp:ChevronDown))
}
function lock(id:string,text:string){
  busy=id;document.body.classList.add("busy");markState(text)
  for(const b of document.querySelectorAll<HTMLButtonElement>(".task"))b.disabled=true
  $("stop").removeAttribute("disabled")
}
function unlock(code=0){
  busy="";$("inputLine").hidden=true;document.body.classList.remove("busy")
  for(const b of document.querySelectorAll<HTMLButtonElement>(".task"))b.disabled=false
  $("stop").setAttribute("disabled","")
  markState(code?"任务失败":"就绪",!!code)
}
function checkBusy(){if(busy)throw Error("请先停止当前任务")}
async function prepare(){
  checkBusy()
  if(!tab||!/\.vl$/i.test(tab.path))throw Error("请打开一个 .vl 源文件")
  const t=tab;await save(t,false,true);checkBusy()
  if(!t.draft&&ident(t.path).startsWith(ident(root)+"\\")){
    for(const other of tabs)if(other!==t&&!other.draft&&dirty(other)&&ident(other.path).startsWith(ident(root)+"\\"))await save(other,false,true)
  }
  return t.path
}
type Outcome={code:number,stdout:string,stderr:string,elapsed:number,peak:number,compile:number,size:number,artifact:string,html:string,timed_out:boolean}
const modes:Record<string,string>={jit:"JIT 秒运行",fast:"AOT 极速 --fast",debug:"Debug 调试",wasm:"导出 Wasm"}
let mode=prefs("mode")||"jit"
let hot=false
function setHot(enabled:boolean){
  hot=enabled
  $("hotReload").setAttribute("aria-pressed",String(enabled))
  if(enabled){
    mode="jit";$<HTMLSelectElement>("mode").value=mode
    toast("热重载已开启，F11 启动游戏后按 Ctrl+S 刷新代码。")
  }
}
const ms=(n:number)=>n.toFixed(2)+" ms"
async function debug(){
  if(busy==="debug")return debuggerUI.resume()
  const path=await prepare()
  debugFile=path;lock("debug","启动调试");showSide("inspect");panel("terminal")
  $("log").replaceChildren();log("❯ 调试  "+tab.name+"\n","accent")
  try{await debuggerUI.start(path,tab.points,debugInput||undefined)}
  catch(e){debugFile="";unlock(1);throw e}
}
async function stop(){
  if(busy==="samples")return sampleUI.stop()
  if(busy==="debug")return debuggerUI.stop()
  if(busy)await invoke("stop")
}
async function run(action:string){
  const web=action==="bundle-web",bundle=action==="bundle"||web
  if(hot&&(action==="run"||action==="both"))action="hot"
  if(!bundle&&mode==="debug"&&action!=="build"&&action!=="profile")return debug()
  const path=await prepare(),t=tab
  const profile=action==="profile", compiling=bundle||action==="build"||mode==="wasm"&&!profile
  const verb=web?"打包网页 .zip":bundle?"打包桌面 .exe":profile?"性能剖析":compiling?"编译":action==="hot"?"热重载运行":action==="run"?"运行":"编译并运行"
  lock("run",verb+"中");panel("terminal");$("metrics").textContent="";$("log").replaceChildren()
  buildIssues=[];renderIssues()
  const command=bundle?"velo bundle --preset "+(web?"itch-web":"desktop"):action==="hot"?"velo run --hot-reload":profile?"instrument":modes[mode]
  log("❯ "+verb+"  "+t.name+"    ","accent");log(command+"\n","muted")
  const field=$<HTMLInputElement>("stdin");field.value=""
  $("inputLine").hidden=compiling;if(!compiling)field.focus()
  let code=-1
  try{
    const result=await invoke<Outcome>("execute",{action,mode,path,input:null,timeoutMs:null})
    code=result.code
    const items:string[]=[]
    if(result.compile)items.push("编译 "+ms(result.compile))
    if(result.size)items.push((result.size/1024).toFixed(1)+" KB")
    $("metrics").textContent=items.join("   ·   ")
    if(result.artifact&&compiling)log("产物  "+result.artifact+"\n","muted")
    if(bundle&&result.artifact&&!code){
      log(web?"将 .zip 上传到 itch.io HTML5 项目，或解压后通过本地 HTTP 服务器预览。\n":"可直接分享此 .exe 文件，游戏资产已内嵌。\n","done")
      toast(verb+"完成\n"+result.artifact)
    }
    if(result.elapsed>0)items.push((mode==="jit"?"执行（含 JIT） ":"执行 ")+ms(result.elapsed))
    if(result.peak)items.push("峰值内存 "+result.peak.toLocaleString("en-US")+" KB")
    if(code&&tab===t){
      for(const match of result.stderr.matchAll(/\.vlh?:(\d+):(\d+)/gi)){
        const line=Number(match[1]),column=Number(match[2])
        if(!problems.some(p=>p.line===line)&&!buildIssues.some(p=>p.line===line))
          buildIssues.push({line,column,message:result.stderr.trim().split("\n")[0],severity:1})
      }
      renderIssues()
    }
    log("\n"+(code===0?"✓ ":"× ")+"退出码 "+code+"    "+items.join("   ·   ")+"\n",code?"bad":"done")
    if(profile&&result.html){
      $<HTMLIFrameElement>("graph").srcdoc=result.html
      panel("graph")
    }
  }catch(e){log("\n"+String(e)+"\n","bad")}
  finally{unlock(code)}
}
async function send(eof=false){
  const field=$<HTMLInputElement>("stdin")
  const text=field.value+(eof?"":"\n")
  await invoke("stdin_write",{text,eof})
  log(text,"prompt");field.value="";if(eof)$("inputLine").hidden=true;else field.focus()
}
$("stdin").onkeydown=e=>{
  if(e.key==="Enter"||e.ctrlKey&&["z","d"].includes(e.key.toLowerCase())){
    e.preventDefault();act(()=>send(e.key!=="Enter"))
  }
}
$("send").onclick=()=>act(()=>send())
listen<{text:string,stderr:boolean}>("console-data",({payload})=>log(payload.text,payload.stderr?"stderr":""))
function exampleMenu(){
  const menu:Menu[]=examples.map(f=>[f.name,"",async()=>{await setRoot(start.examples);await openFile(f.path)},FileCode2])
  popup($("examples"),menu)
}
let examples:Entry[]=[]
function drawUI(){
  const blank=()=>createFile(),competition=()=>createFile(true),open=()=>pick(),folder=()=>pick("folder")
  const format=async()=>{if(tab.name==="velo.toml")throw Error("请选择 Velo 源文件");await editor.format();editor.focus()}
  const theme=()=>{dark=!dark;setTheme()}
  const build=()=>run("build"),go=()=>run("run"),both=()=>run("both"),profile=()=>run("profile")
  const bundle=()=>publish(),bundleWeb=()=>publish("itch-web")
  const outlineMode=()=>{showSide("explorer");showOutline=true;drawOutline();$("symbols")?.classList.toggle("expanded")}
  const templates:Menu[]=[["新建游戏工程向导","Ctrl+Shift+N",project,Gamepad2],["新建空白脚本","Ctrl+N",blank,FilePlus2],["新建算法竞赛模板","",competition,FlaskConical]]
  const files:Menu[]=[...templates,null,
    ["打开文件…","Ctrl+O",open,FolderOpen],["打开工程或文件夹…","",folder,LayoutPanelLeft],["打开官方示例","",exampleMenu,BookOpen],null,
    ["保存","Ctrl+S",()=>save(),Save],["另存为…","Ctrl+Shift+S",()=>save(tab,true)],["关闭文件","Ctrl+W",()=>closeTab(tab)]]
  const menus:Record<string,Menu[]>={
    "文件":files,"编辑":[["撤销","Ctrl+Z",()=>historyStep(),Undo2],["重做","Ctrl+Y",()=>historyStep(true),Redo2],["格式化代码","Ctrl+Shift+F",format,TextAlignStart]],
    "运行":[["编译","F9",build,Hammer],["运行","F10",go,Play],["编译并运行","F11",both,CirclePlay],["停止","Shift+F5",stop,Square],null,["开始调试 / 继续","F5",debug,Bug],
      ["选择调试输入文件…","",async()=>{const f=await choose("input");if(f){debugInput=f;toast("调试输入  "+leaf(f))}},FileInput],["清除调试输入","",()=>{debugInput="";toast("已清除调试输入")}],
      ["性能剖析","",profile,Flame],["试题样例与对拍","",()=>showSide("tests"),FlaskConical],null,
      ["打包桌面 .exe…","",bundle,Package],["打包网页 .zip…","",bundleWeb,Globe]],
    "视图":[["资源管理器","Ctrl+B",()=>showSide(side?"":"explorer"),Files],["代码大纲","",outlineMode,ListTree],["资产预览","",()=>showSide("assets"),Images],["切换底部面板","Ctrl+J",fold,PanelBottom],["深色 / 浅色主题","",theme,Sun]],
    "帮助":[["官方示例","",exampleMenu,BookOpen],["关于 Velo Studio","",()=>ask("Velo Studio "+__STUDIO_VERSION__,"Windows x64 · Tauri 2 · CodeMirror 6\n内置 Velo 编译器、语言服务、调试器及标准库。\n极速模式会省略部分边界检查，请仅对可信输入使用。",["知道了"])]]
  }
  for(const [text,items] of Object.entries(menus)){
    const b=btn(text,null,()=>popup(b,items),text);$("menu").append(b)
  }
  const themeButton=btn("切换主题",Sun,theme);themeButton.id="theme"
  $("windowActions").append(themeButton,sep(),btn("最小化",Minus,()=>win.minimize()),btn("最大化 / 还原",Square,()=>win.toggleMaximize()),btn("关闭",X,()=>win.close(),"","close"))
  const createMore=btn("新建模板",ChevronDown,()=>popup(createMore,templates))
  const command=(title:string,key:string,icon:IconNode,fn:Action,cls="")=>{
    const b=btn(title+"  "+key,icon,fn,title,"task cmd "+cls)
    b.append(el("kbd","",key));return b
  }
  const stopButton=btn("停止  Shift+F5",Square,stop,"","stop");stopButton.id="stop";stopButton.disabled=true
  const modeSelect=el("select");modeSelect.id="mode";modeSelect.title="编译模式";modeSelect.className="task"
  for(const [k,v] of Object.entries(modes))modeSelect.add(new Option(v,k))
  modeSelect.value=mode in modes?mode:"jit";mode=modeSelect.value
  modeSelect.onchange=()=>{mode=modeSelect.value;remember("mode",mode);if(mode!=="jit")setHot(false);if(mode==="fast")toast("--fast 省略部分边界检查，仅使用可信输入")}
  const modeBox=el("div","mode");modeBox.append(ico(Cpu,15),modeSelect,ico(ChevronDown,14))
  const wizard=btn("新建游戏工程向导  Ctrl+Shift+N",Gamepad2,project,"新建工程","task");wizard.id="newProject"
  const toggleHot=btn("热重载运行 · F10 / F11",Zap,()=>setHot(!hot),"热重载","task");toggleHot.id="hotReload";toggleHot.setAttribute("aria-pressed","false")
  const release=btn("一键打包游戏 · 桌面 .exe / 网页 .zip",Package,bundle,"打包游戏","task publish");release.id="publish"
  $("toolbar").append(btn("新建  Ctrl+N",FilePlus2,blank),createMore,wizard,btn("打开文件  Ctrl+O",FolderOpen,open),btn("保存  Ctrl+S",Save,()=>save()),sep(),
    btn("撤销  Ctrl+Z",Undo2,()=>historyStep(),"","undo"),btn("重做  Ctrl+Y",Redo2,()=>historyStep(true),"","undo"),btn("格式化  Ctrl+Shift+F",TextAlignStart,format,"格式化","format"),
    label("","stretch"),modeBox,toggleHot,sep(),command("编译","F9",Hammer,build),command("运行","F10",Play,go,"run"),command("编译并运行","F11",CirclePlay,both,"primary"),
    stopButton,sep(),btn("调试 / 继续  F5",Bug,debug),btn("性能剖析",Flame,profile,"","task flame"),sep(),
    release)
  function railButton(title:string,shape:IconNode,id:string,fn?:Action){
    const b=btn(title,shape,fn||(()=>showSide(side===id?"":id)));if(id)b.dataset.side=id;$("rail").append(b);return b
  }
  railButton("资源管理器",Files,"explorer");railButton("代码大纲",ListTree,"",outlineMode)
  railButton("资产预览",Images,"assets")
  railButton("试题样例与对拍",FlaskConical,"tests");railButton("调试与断点",Bug,"inspect")
  $("rail").append(label("","stretch"))
  railButton("打开官方示例",BookOpen,"",exampleMenu).id="examples"
  const settings=railButton("设置",Settings2,"",()=>popup(settings,menus["视图"]))
  $("tabtools").append(btn("新建脚本",Plus,blank),btn("底部面板",PanelBottom,fold))
  for(const [id,s,shape] of [["terminal","控制台",SquareTerminal],["issues","问题",CircleX],["graph","火焰图",Flame]] as const){
    const b=btn(s,shape,()=>panel(id),s);b.id="pick-"+id
    if(id==="issues"){const count=label("0","badge");count.id="nissues";b.append(count)}
    $("panelTabs").append(b)
  }
  const toggle=btn("折叠面板",ChevronDown,fold);toggle.id="fold"
  $("panelTools").append(btn("清空控制台",Trash2,()=>$("log").replaceChildren()),toggle)
  panel("terminal");markState();setTheme()
  document.addEventListener("keydown",e=>{
    if(document.querySelector("dialog[open]")||e.isComposing)return
    if(e.key==="Escape")$("popup").hidden=true
    const keys:Record<string,Action>={f9:build,f10:go,f11:both,f5:debug,"shift+f5":stop,
      "ctrl+s":()=>save(),"ctrl+shift+s":()=>save(tab,true),"ctrl+o":open,"ctrl+n":blank,"ctrl+w":()=>closeTab(tab),
      "ctrl+shift+n":project,"ctrl+shift+f":format,"ctrl+b":()=>showSide(side?"":"explorer"),"ctrl+j":fold}
    const k=(e.ctrlKey?"ctrl+":"")+(e.shiftKey?"shift+":"")+e.key.toLowerCase()
    if(keys[k]){e.preventDefault();e.stopPropagation();if(!e.repeat)act(keys[k])}
  },true)
  for(const bar of ["vsplit","hsplit"]){
    const handle=$(bar)
    handle.onpointerdown=e=>handle.setPointerCapture(e.pointerId)
    handle.onpointermove=e=>{
      if(!handle.hasPointerCapture(e.pointerId))return
      if(bar==="vsplit")document.body.style.setProperty("--sw",Math.min(innerWidth*.42,Math.max(210,e.clientX-48))+"px")
      else{document.body.classList.remove("fold");document.body.style.setProperty("--bh",Math.max(135,Math.min(innerHeight*.65,innerHeight-e.clientY-25))+"px")}
    }
  }
}
async function init(){
  const startup=invoke<Start>("startup")
  drawUI()
  start=await startup
  await Promise.all([setRoot(start.root),openFile(start.active)])
  const list=ident(start.examples)===ident(start.root)?files:await invoke<Entry[]>("entries",{path:start.examples})
  examples=list.filter(f=>!f.dir&&/\.vl$/i.test(f.name))
  log("Velo Studio "+__STUDIO_VERSION__,"accent");log("   ·   Windows x64\n","muted")
  log("按 F11 编译并运行当前文件，按 F5 开始调试。\n","muted")
}
init().catch(e=>{log(String(e),"bad");fail(e)})
