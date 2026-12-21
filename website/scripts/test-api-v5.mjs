// Exercise the standalone API documentation with no dev server or network.
import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { chromium } from 'playwright-core'
import { join, relative } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const root = fileURLToPath(new URL('../../', import.meta.url))
const site = join(root, 'website/public/docs')
const executablePath = process.env.VELO_CHROMIUM || [
  process.env.ProgramFiles && join(process.env.ProgramFiles, 'Google/Chrome/Application/chrome.exe'),
  process.env['ProgramFiles(x86)'] && join(process.env['ProgramFiles(x86)'], 'Microsoft/Edge/Application/msedge.exe'),
  '/usr/bin/chromium', '/usr/bin/google-chrome',
].find(path => path && existsSync(path))
const records = JSON.parse(readFileSync(join(site,'search_index.json'),'utf8'))
const sources = readdirSync(join(root,'stdlib'), {recursive:true, withFileTypes:true})
  .filter(e => e.isFile() && /\.vlh?$/.test(e.name))
  .map(e => relative(join(root,'stdlib'), join(e.parentPath,e.name)).replaceAll('\\','/')).sort()
const modules = records.filter(r => r.kind === 'module')
assert.deepEqual(modules.map(r => r.file).sort(),sources)
assert.deepEqual(readdirSync(site).filter(f => f.startsWith('module-')).sort(),modules.map(m => m.url).sort())
const html = new Map(modules.map(r => [r.url,readFileSync(join(site,r.url),'utf8')]))
for(const r of records){
  const [page,id]=r.url.split('#')
  assert(html.has(page),r.url)
  if(id) assert(html.get(page).includes('id="'+decodeURIComponent(id)+'"'),r.url)
}

const browser=await chromium.launch({executablePath, headless:true})
try {
  const context=await browser.newContext({offline:true})
  const tab=await context.newPage()
  const errors=[]
  tab.on('pageerror', err => errors.push(err.message))
  tab.on('requestfailed', req => errors.push(req.url()))
  tab.on('request', req => {if(!req.url().startsWith('file:')) errors.push(req.url())})
  tab.on('console', msg => {if(msg.type()==='error') errors.push(msg.text())})
  const home=pathToFileURL(join(site,'index.html')).href
  await tab.goto(home)
  assert.deepEqual(await tab.evaluate(()=>window.VELO_DOCS),records)
  const queries = ['std.img.Image.split_grid','std.game.Window.open','std.ai.FSM.update',
    'std.num.arange','std.save.SaveFile.load','std.db.LocalDb.open','std.http.HttpServer.bind',
    'std.csv.read_as','std.excel.read_sheet','std.game.tilemap.Grid.find_path']
  for(const query of queries){
    const record=records.find(r=>r.module+'.'+r.name===query)
    assert(record,query)
    await tab.keyboard.press('Control+k')
    await tab.keyboard.insertText(query)
    const url=new URL(record.url, home).href
    assert.equal(await tab.locator('#results a').first().getAttribute('href'),record.url)
    await tab.keyboard.press('Enter')
    await tab.waitForURL(url,{timeout:5000})
    assert(await tab.evaluate(()=>!!document.getElementById(decodeURIComponent(location.hash.slice(1)))),query)
  }
  assert.deepEqual(errors,[])
  console.log({modules:modules.length,items:records.length-modules.length,offlineSearches:queries.length,errors})
} finally { await browser.close() }
