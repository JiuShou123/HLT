// Optional browser test. Run with playwright-core installed and CHROME set.
const { chromium } = require('playwright-core')
const assert = require('node:assert/strict')
const { pathToFileURL } = require('node:url')
const { join } = require('node:path')

async function test(browser) {
  const ctx = await browser.newContext()
  const errors = []
  const url = pathToFileURL(join(__dirname, 'HLT.html')).href
  async function tab() {
    const page = await ctx.newPage()
    page.setDefaultTimeout(6000)
    page.on('pageerror', e => errors.push(e.message))
    page.on('dialog', dialog => dialog.accept())
    await page.goto(url)
    await page.waitForSelector('.cm-content')
    return page
  }
  await ctx.addInitScript(() => {
    if (localStorage.getItem('hlt.playground.1')) return
    const data = { files: { 'main.hlt': 'start=HALT' }, entry: 'main.hlt' }
    localStorage.setItem('hlt.playground.1', JSON.stringify({
      projects: { A: data, B: data }, current: 'A',
    }))
  })
  const a = await tab(), b = await tab()
  const saved = page => page.waitForFunction(() =>
    document.querySelector('#save').title === '保存工程 (Ctrl S)')
  async function edit(page, n) {
    await page.locator('.cm-content').click()
    await page.keyboard.press('Control+a')
    await page.keyboard.insertText('N='+n+'\nstart=HALT')
    await saved(page)
  }
  async function rows(page) {
    return page.evaluate(async () => {
      const req = indexedDB.open('hlt.playground.projects')
      await new Promise(ok => req.onsuccess = ok)
      const table = req.result.transaction('projects').objectStore('projects')
      const keys = table.getAllKeys(), vals = table.getAll()
      await new Promise(ok => vals.onsuccess = ok)
      req.result.close()
      return Object.fromEntries(keys.result.map((k,i) => [k, vals.result[i].data.files['main.hlt']]))
    })
  }
  const choose = (p,name) => p.locator('#projects [title="'+name+'"]').click()
  await edit(a, 1)
  await a.locator('#newProject').click()
  await a.locator('dialog input').fill('C')
  await a.locator('dialog input').press('Enter')
  await edit(a, 3)
  await choose(b,'B')
  await edit(b, 2)
  assert.deepEqual(await rows(a), {A:'N=1\nstart=HALT', B:'N=2\nstart=HALT', C:'N=3\nstart=HALT'})
  await choose(b,'A')
  await edit(b, 4)
  await edit(b, 5)
  const result = await rows(a)
  assert.equal(result.A,'N=1\nstart=HALT')
  assert.equal(Object.keys(result).length, 4)
  assert.equal(result[Object.keys(result).find(k => k.startsWith('A (冲突'))],'N=5\nstart=HALT')
  await choose(a, '删除工程 B')
  await saved(a)
  assert.equal((await rows(a)).B, result.B) // stale delete rejected
  const c = await tab()
  await choose(c, '删除工程 C')
  await saved(c)
  await edit(a, 6)
  const final = await rows(a)
  assert.equal(final.C, undefined)
  assert.ok(Object.values(final).includes('N=6\nstart=HALT'))
  await choose(c, '递归点灯')
  await c.waitForFunction(() => document.querySelector('#mode').textContent === 'HLT-Dynamic')
  assert(await c.locator('#flat').isDisabled())
  const tick = n => c.waitForFunction(n => document.querySelector('#stats').textContent.startsWith(n+' 拍'), n)
  const count = () => c.locator('#nodes tbody tr').count()
  for (const n of [1,2]) {
    await c.locator('#step').click()
    await tick(n)
  }
  assert.equal(await count(), 3)
  assert.match(await c.locator('#nodes').innerText(), /\[0\]\.灯/)
  await c.locator('#root').check()
  assert.equal(await count(), 2)
  await c.locator('#root').uncheck()
  await c.locator('#back').click()
  await tick(1)
  assert.equal(await count(), 2)
  await c.locator('#run').click()
  await tick(17)
  assert.equal(await count(), 6)
  await c.locator('#reset').click()
  await tick(0)
  await c.waitForFunction(() => document.querySelector('#count').textContent === '2')
  assert.deepEqual(errors, [])
  await ctx.close()
  console.log('Migration, concurrent edits, conflict copies and deletion passed')
}
chromium.launch({executablePath:process.env.CHROME}).then(async browser => {
  try { await test(browser) } finally { await browser.close() }
})
