import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { chromium } from 'playwright-core'
import { join } from 'node:path'
import { preview } from 'vite'
import { verifyDefender } from './defender.mjs'
import { siteDir } from './release.mjs'

process.chdir(siteDir)


const executablePath = process.env.VELO_CHROMIUM || [
  process.env.ProgramFiles && join(process.env.ProgramFiles,'Google/Chrome/Application/chrome.exe'),
  process.env['ProgramFiles(x86)'] && join(process.env['ProgramFiles(x86)'],'Microsoft/Edge/Application/msedge.exe')
].find(path=>path && existsSync(path))

async function play(browser,origin,mobile) {
  const viewport = mobile ? {width:390,height:844} : {width:1360,height:900}
  const page = await browser.newPage({viewport, isMobile:mobile, hasTouch:mobile, deviceScaleFactor:mobile?2:1})
  // Read the game's existing post-volume analyser without changing its audio graph.
  await page.addInitScript(()=>{
    const create = BaseAudioContext.prototype.createAnalyser
    window.observedPeak=0
    BaseAudioContext.prototype.createAnalyser=function(...args){
      const node=create.apply(this,args)
      const buffer=new Float32Array(node.fftSize)
      const sample=()=>{
        if(this.state==='closed')return
        if(this.state==='running'){
          node.getFloatTimeDomainData(buffer)
          for(const n of buffer) window.observedPeak=Math.max(window.observedPeak,Math.abs(n))
        }
        requestAnimationFrame(sample)
      }
      requestAnimationFrame(sample)
      return node
    }
  })
  const errors = []
  page.setDefaultTimeout(process.env.CI ? 60000 : 20000)
  page.on('pageerror',e=>errors.push(e.message))
  page.on('console',m=>{ if (m.type()==='error') errors.push(m.text()) })
  page.on('response',r=>{ if (r.status()>=400) errors.push([r.status(),r.url()]) })
  await page.route('**/*',r=>{
    const url = new URL(r.request().url())
    if(url.origin===origin || url.protocol==='data:') return r.continue()
    errors.push('External request '+url)
    return r.abort()
  })
  const fits = async ()=>assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth))
  try {
    await page.goto(origin)
    await fits()
    if (process.env.VELO_SCREENSHOTS) await page.screenshot({path:'.generated/home-'+viewport.width+'.png'})
    await page.locator('.featured-game img').scrollIntoViewIfNeeded()
    await page.locator('.featured-game img').evaluate(img=>img.decode())
    if (process.env.VELO_SCREENSHOTS) await page.locator('.featured-game').screenshot({path:'.generated/banner-'+viewport.width+'.png'})
    if (mobile) await page.goto(origin+'/play/?gl=1')
    else await page.locator('.hero-game').click()
    await page.waitForSelector('#selection [aria-current=true]')
    assert.equal(await page.locator('#selection a').count(),4)
    assert.equal(await page.locator('#selection a').first().getAttribute('aria-current'),'true')
    await fits()
    const player = page.frameLocator('#player')
    const start = player.locator('#start')
    await start.waitFor({state:'visible'})
    if (process.env.VELO_SCREENSHOTS) await page.screenshot({path:'.generated/play-'+viewport.width+'.png'})
    if(mobile) await start.tap()
    else await start.click()
    const game = player.locator('canvas#game')
    await player.locator('#cover').waitFor({state:'hidden'})
    const frame = page.frames().find(f=>f.url().includes('/games/defender/'))
    await frame.waitForFunction(()=>Number(document.querySelector('#stage').dataset.frames)>=8)
    assert.equal(await player.locator('#stage').getAttribute('data-logical-size'),'1280x720')
    const tap = async (x,y)=>{
      const box=await game.boundingBox()
      const position={x:x*box.width/1280,y:y*box.height/720}
      if(mobile) await game.tap({position})
      else await game.click({position})
      const n = Number(await player.locator('#stage').getAttribute('data-frames'))
      await frame.waitForFunction(n=>Number(document.querySelector('#stage').dataset.frames)>n+1,n)
    }
    await tap(1150,62)
    await frame.waitForFunction(()=>document.title.includes('KEEPERS'))
    await tap(1150,62)
    await frame.waitForFunction(()=>document.title.includes('守'))
    await tap(200,420)
    await tap(240,230)
    await frame.waitForFunction(()=>document.title.includes('风铃草原'))
    await tap(292,335)
    await tap(1120,640)
    await frame.waitForFunction(()=>Number(document.querySelector('#stage').dataset.sounds)>=4)
    await frame.waitForFunction(()=>window.observedPeak>0.0001)
    const stats=await player.locator('#stage').evaluate(el=>({...el.dataset}))
    stats.audioPeak=await frame.evaluate(()=>window.observedPeak)
    stats.backend=await player.locator('#api').textContent()
    if (mobile) assert.match(stats.backend,/WebGL2/)
    if(!mobile) {
      for (const selector of ['#defender-download [download]','#save-source']) {
        const [download] = await Promise.all([page.waitForEvent('download'),page.locator(selector).first().click()])
        const name=download.suggestedFilename()
        const expected = selector==='#save-source'?'VeloDefender-source.zip':'VeloDefender.exe'
        assert.equal(name,expected)
        assert(readFileSync(await download.path()).equals(readFileSync('dist/games/defender/'+expected)))
      }
      await page.click('#entire')
      assert.equal((await page.textContent('#listing')).trimEnd(),readFileSync('../examples/games/velo_defender_5/src/main.vl','utf8').replaceAll('\r\n','\n').trimEnd())
      await page.locator('#selection a').nth(1).click()
      await player.locator('#start').waitFor({state:'visible'})
      assert(await page.locator('#defender-download').isHidden())
      assert.equal(await page.locator('#save-source').getAttribute('href'),'/games/tower_defense/tower_defense.vl')
    }
    assert.deepEqual(errors,[])
    console.log({viewport,...stats})
  } catch (error) {
    console.error(errors)
    await page.screenshot({path:'.generated/defender-failure.png',timeout:2500}).catch(()=>{})
    throw error
  } finally { await page.close() }
}

verifyDefender()
const remote=process.env.VELO_SITE_ORIGIN
const server=remote?null:await preview({preview:{host:'127.0.0.1',port:0,open:false}})
let browser
try {
  // Hosted Windows workers may have no physical GPU. Keep both real WebGL2
  // and WebGPU paths available through Chromium's software rasterizer.
  const args=process.env.CI ? ['--enable-unsafe-swiftshader','--use-angle=swiftshader'] : []
  browser=await chromium.launch({executablePath,headless:true,args})
  const origin=remote?new URL(remote).origin:'http://127.0.0.1:'+server.httpServer.address().port
  for (const mobile of [false,true]) await play(browser,origin,mobile)
} finally {
  await browser?.close()
  await server?.close()
}
