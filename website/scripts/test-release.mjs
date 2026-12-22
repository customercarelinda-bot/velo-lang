// Run after the production build. Set VELO_SITE_ORIGIN to test the same release on a deployed site.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { createReadStream, existsSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { chromium } from 'playwright-core'
import { preview } from 'vite'
import { readRelease, version, title, benchmarkName, siteDir as site } from './release.mjs'

const { source, tag, assets } = readRelease()
const localLayout = process.argv.includes('--local-layout')
if (localLayout) assert(!process.env.VELO_SITE_ORIGIN, 'Deployed sites require full download verification')
const screenshots = process.env.VELO_SCREENSHOTS && process.env.VELO_SCREENSHOTS !== '0'
const executablePath = process.env.VELO_CHROMIUM || [
  process.env.ProgramFiles && join(process.env.ProgramFiles, 'Google/Chrome/Application/chrome.exe'),
  process.env['ProgramFiles(x86)'] && join(process.env['ProgramFiles(x86)'], 'Microsoft/Edge/Application/msedge.exe'),
  '/usr/bin/chromium', '/usr/bin/google-chrome', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
].find(path => path && existsSync(path))

async function sha256(path) {
  const digest = createHash('sha256')
  for await (const chunk of createReadStream(path)) digest.update(chunk)
  return digest.digest('hex')
}

async function checkDownload(page, selector, { name, url, sha256: reference }) {
  assert.equal(await page.locator(selector).getAttribute('href'), url)
  console.log('Checking download', name)
  const [download] = await Promise.all([
    page.waitForEvent('download', { timeout: 180000 }),
    page.locator(selector).click({ timeout: 180000 }),
  ])
  assert.equal(download.suggestedFilename(), name)
  assert.equal(await download.failure(), null, name)
  const actual = await sha256(await download.path())
  assert.equal(actual, reference, name + ' SHA-256')
  console.log('Download verified', name, actual)
}

async function checkLayout(browser, origin, mobile) {
  const viewport = mobile ? { width: 390, height: 844 } : { width: 1440, height: 900 }
  const page = await browser.newPage({
    viewport, isMobile: mobile, hasTouch: mobile, deviceScaleFactor: mobile ? 2 : 1,
    acceptDownloads: true, reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(process.env.CI ? 60000 : 20000)
  const errors = []
  // Redirects to GitHub's asset storage can carry signed query strings.
  const diagnosticUrl = url => url.split(/[?#]/, 1)[0]
  page.on('pageerror', error => errors.push(error.message))
  page.on('console', message => {
    if (message.type() === 'error') errors.push([message.text(), diagnosticUrl(message.location().url)])
  })
  page.on('response', response => {
    if (response.status() >= 400) errors.push([response.status(), diagnosticUrl(response.url())])
  })
  page.on('requestfailed', request => {
    const reason = request.failure()?.errorText
    // Chromium cancels navigations when a response becomes a browser download.
    if (reason !== 'net::ERR_ABORTED') errors.push([reason, diagnosticUrl(request.url())])
  })
  const visit = async path => {
    const response = await page.goto(new URL(path, origin).href, { timeout: 60000 })
    assert(response?.ok(), path + ' HTTP ' + response?.status())
  }
  const capture = async name => {
    if (screenshots) await page.screenshot({
      path: join(site, '.generated', 'release-' + name + '-' + viewport.width + '.png'),
      animations: 'disabled',
    })
  }
  const fits = async name => {
    const [width, content] = await page.evaluate(async () => {
      await document.fonts.ready
      return [innerWidth, document.documentElement.scrollWidth]
    })
    assert.equal(width, viewport.width, name + ' viewport')
    assert(content <= width, name + ' content ' + content + 'px exceeds viewport ' + width + 'px')
    assert.deepEqual(errors, [], name + ' errors')
    await capture(name)
  }

  try {
    await visit('/')
    await page.locator('.hero [data-download]').waitFor()
    assert((await page.title()).startsWith(title))
    assert.equal(await page.locator('.source-pack').getAttribute('href'), '/benchmarks/' + benchmarkName)
    await page.locator('#library .lib-card').first().waitFor()
    assert.equal(await page.locator('#library .lib-card').count(), 6)
    await fits('home')
    const cards=page.locator('#library .lib-card')
    for (const card of await cards.all()) {
      const sample=card.locator('details pre code')
      await card.locator('summary').click()
      assert(await sample.isVisible())
      assert((await sample.textContent()).includes('fn main():'))
      assert((await card.locator('samp').textContent()).length>0)
      await card.locator('summary').click()
    }
    await page.locator('#library').evaluate(el => el.scrollIntoView({behavior:'instant'}))
    await fits('library')
    await page.locator('#release').evaluate(el => el.scrollIntoView({behavior:'instant'}))
    await fits('release')
    assert.equal(await page.locator('#github-repo').getAttribute('href'), source)
    assert.equal(await page.locator('#tag').getAttribute('href'), tag)
    for (const [id, asset] of Object.entries(assets)) {
      assert.equal(await page.locator('#' + id).getAttribute('href'), asset.url)
      if (asset.label) {
        assert.equal(await page.locator('#sha-' + id).textContent(), asset.sha256)
        assert.equal(await page.locator('#' + id + ' + .size').textContent(), asset.size)
      }
      if (!mobile && !localLayout) await checkDownload(page, id === 'setup' ? '.hero [data-download]' : '#' + id, asset)
    }
    assert.deepEqual(errors, [], 'Release downloads')

    // Navigate to the fragment on the existing page. No new HTTP response is expected.
    await page.goto(new URL('/#benchmarks', origin).href)
    const results=await page.request.get(new URL('/benchmarks/v5_results.json',origin).href)
    assert(results.ok())
    const measurements=await results.json()
    assert.equal(measurements.release,version)
    assert.equal(measurements.cases.length,6)
    const bars = page.locator('#chart .bars')
    const buttons = page.locator('#units button')
    await bars.first().waitFor()
    assert.equal(await bars.count(), 6)
    assert.equal(await buttons.count(), 3)
    const variants = new Set()
    for (const i of [1, 2, 0]) {
      const button = buttons.nth(i)
      await button.click()
      assert.equal(await button.getAttribute('aria-pressed'), 'true')
      assert.equal(await page.locator('#units button[aria-pressed=true]').count(), 1)
      assert.equal(await bars.count(), 6)
      variants.add(await page.locator('#chart').innerText())
    }
    assert.equal(variants.size, 3, 'Switching the chart measure must change the data')
    await page.locator('#benchmarks').evaluate(el => el.scrollIntoView({ behavior: 'instant' }))
    await fits('benchmarks')

    for (const guide of ['learn', 'gamedev']) {
      await visit('/' + guide + '/')
      const sections = page.locator('#guide h2[id]')
      const toc = page.locator('#toc a')
      await sections.first().waitFor()
      const ids = await sections.evaluateAll(nodes => nodes.map(node => node.id))
      assert.equal(ids.length, 10, guide)
      assert.equal(new Set(ids).size, 10, guide + ' unique chapter IDs')
      assert.deepEqual(await toc.evaluateAll(links => links.map(a => a.hash)), ids.map(id => '#' + id))
      await page.locator('#guide .codeblock').first().waitFor()
      await fits(guide)
      if (mobile) await page.locator('#chapters').tap()
      await toc.nth(2).click()
      await page.waitForFunction(id => {
        const heading = document.getElementById(id)?.getBoundingClientRect()
        return location.hash === '#' + id && heading && heading.top >= 0 && heading.bottom <= innerHeight
      }, ids[2])
      await fits(guide + '-chapter')
    }

    await visit('/docs/')
    await page.locator('#search').waitFor()
    await fits('docs')
    const query = 'std.img.Image.split_grid'
    await page.keyboard.press('Control+k')
    assert.equal(await page.evaluate(() => document.activeElement.id), 'search')
    await page.keyboard.insertText(query)
    const result = page.locator('#results a').first()
    await result.waitFor()
    assert((await result.innerText()).includes(query))
    await fits('docs-search')
    await page.keyboard.press('Enter')
    await page.waitForURL(url => url.hash === '#method-Image.split_grid')
    await page.locator('[id="method-Image.split_grid"]').waitFor()
    await fits('docs-method')
    console.log(localLayout ? 'Local layout passed (no downloads)' : 'Release checks passed', { origin, viewport, mobile, errors })
  } catch (error) {
    console.error({ url: diagnosticUrl(page.url()), viewport, errors })
    await capture('failure').catch(() => {})
    throw error
  } finally {
    await page.close()
  }
}

// vite.config.ts resolves public files relative to the website working directory.
process.chdir(site)
if (screenshots) mkdirSync(join(site, '.generated'), { recursive: true })
let server, browser
try {
  let origin = process.env.VELO_SITE_ORIGIN
  if (origin) {
    const url = new URL(origin)
    assert(['http:', 'https:'].includes(url.protocol) && !url.username && !url.password &&
      url.pathname === '/' && !url.search && !url.hash, 'Set VELO_SITE_ORIGIN to the site origin only')
    origin = url.origin
  } else {
    server = await preview({ preview: { host: '127.0.0.1', port: 0, open: false } })
    origin = 'http://127.0.0.1:' + server.httpServer.address().port
  }
  browser = await chromium.launch({ executablePath, headless: true })
  for (const mobile of [false, true]) await checkLayout(browser, origin, mobile)
} finally {
  await browser?.close()
  await server?.close()
}
