import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { describe, test } from 'node:test'
import { createPinia } from 'pinia'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { createRenderer } from 'vue'
import { compileScript, parse } from 'vue/compiler-sfc'
// SDK 是同级独立仓库；与 CLI 一样遵循 CRABPAD_SDK_DIR 覆盖。
const sdkRoot = process.env.CRABPAD_SDK_DIR ? resolve(process.env.CRABPAD_SDK_DIR) : resolve(import.meta.dirname, '../../..', 'crabpad-sdk')
const { createShell } = await import(pathToFileURL(join(sdkRoot, 'vue-native/runtime/ops-core.js')).href)

// 跑真实 SFC setup、Vue watcher、确认框、桥收发和协议解析；不启动窗口。
const panelUrl = new URL('../src/components/SearchInFilesPanel.vue', import.meta.url)
registerHooks({
  resolve(specifier, context, next) {
    if (specifier.startsWith('.') && context.parentURL) {
      for (const suffix of ['.ts', '/index.ts']) {
        const url = new URL(specifier + suffix, context.parentURL)
        if (existsSync(url)) return next(url.href, context)
      }
    }
    if (specifier === 'crabpad-ui') return { url: 'virtual:crabpad-ui', shortCircuit: true }
    return next(specifier, context)
  },
  load(url, context, next) {
    if (url === panelUrl.href) {
      const { descriptor } = parse(readFileSync(panelUrl, 'utf8'), { filename: panelUrl.pathname })
      return { format: 'module-typescript', shortCircuit: true, source: compileScript(descriptor, { id: 'sif' }).content }
    }
    if (url === 'virtual:crabpad-ui') {
      return { format: 'module', shortCircuit: true, source: 'export const AppButton = {}' }
    }
    return next(url, context)
  },
})
const sent = []
const webview = new EventTarget()
webview.postMessage = msg => sent.push(msg)
globalThis.window = Object.assign(new EventTarget(), { chrome: { webview } })
const { default: Panel } = await import('../src/components/SearchInFilesPanel.vue')
const { msgState, settleMsgBox } = await import('../src/msgbox.ts')
const { useUi } = await import('../src/stores/ui.ts')
function mount(t) {
  const shell = createShell()
  const app = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
    .createApp({ ...Panel, render: () => null })
  const pinia = createPinia()
  useUi(pinia).searchFilesVisible = true
  const p = app.use(pinia).mount(shell.makeRoot('ROOT')).$.setupState
  Object.assign(p, { root: 'A', pattern: 'red', replacement: 'green', filters: '*.txt' })
  sent.length = 0
  t.after(() => { settleMsgBox(false); app.unmount() })
  return p
}
function found(search, extras) {
  const data = { t: 'searchInFilesResult', previewId: search.previewId, truncated: false, scanned: 1, skipped: 0,
    results: [{ path: 'A/one.txt', hits: [{ line: 1, text: 'red red' }], occurrences: 2 }], ...extras }
  webview.dispatchEvent(new MessageEvent('message', { data }))
}
function preview(p, extras) {
  p.runSearch()
  const req = sent.at(-1)
  assert.equal(req.t, 'searchInFiles')
  found(req, extras)
  return req
}
async function tryReplace(p) {
  const done = p.runReplace()
  settleMsgBox(true)
  await done
  return sent.filter(m => m.t === 'replaceInFiles')
}

await describe('Search in files', () => {
  for (const [field, value] of Object.entries({ root: 'B', pattern: 'blue', filters: '*.md', caseSensitive: true, wholeWord: true })) {
    test(`改 ${field} 后不沿用旧范围，即使改回也须重新查找`, async t => {
      const p = mount(t)
      preview(p)
      const old = p[field]
      p[field] = value
      p[field] = old
      assert.deepEqual(await tryReplace(p), [])
      assert.equal(p.counterText, '', '旧命中数也不能留下来')
    })
  }
  for (const state of ['未查', '搜索中', '截断', '空集', '失败']) {
    test(`${state}不能确认替换`, async t => {
      const p = mount(t)
      if (state === '搜索中') p.runSearch()
      if (state === '截断') preview(p, { truncated: true })
      if (state === '空集') preview(p, { results: [] })
      if (state === '失败') preview(p, { results: [], error: 'read failed' })
      assert.deepEqual(await tryReplace(p), [])
    })
  }
  test('在途请求改条件、重查后收到旧回包都不能产生旧预览', async t => {
    const p = mount(t)
    p.runSearch()
    const first = sent.at(-1)
    p.root = 'B'
    found(first)
    assert.deepEqual(await tryReplace(p), [])
    p.root = 'A'
    p.runSearch()
    const second = sent.at(-1)
    found(first)
    assert.deepEqual(await tryReplace(p), [])
    found(second)
    assert.equal((await tryReplace(p)).length, 1)
  })
  test('更改查找条件时按 previewId 取消当前后台扫描', t => {
    const p = mount(t)
    p.runSearch()
    const request = sent.at(-1)
    p.pattern = 'blue'
    assert.deepEqual(sent.filter(m => m.t === 'searchCancel'), [
      { t: 'searchCancel', scope: 'inFiles', previewId: request.previewId },
    ])
  })
  test('关闭面板时立即取消当前跨文件扫描', t => {
    const p = mount(t)
    p.runSearch()
    const request = sent.at(-1)
    p.close()
    assert.deepEqual(sent.filter(m => m.t === 'searchCancel'), [
      { t: 'searchCancel', scope: 'inFiles', previewId: request.previewId },
    ])
  })
  for (const [field, value] of [['root', 'B'], ['replacement', 'other']]) {
    test(`确认框等待期间 ${field} 改回原值也不能提交`, async t => {
      const p = mount(t)
      preview(p)
      const done = p.runReplace()
      assert.equal(msgState.current?.isConfirm, true)
      const old = p[field]
      p[field] = value
      p[field] = old
      settleMsgBox(true)
      await done
      assert.equal(sent.some(m => m.t === 'replaceInFiles'), false)
    })
  }
  test('正控：同一行两处按两处确认；取消不发，确认只发一次原请求', async t => {
    const p = mount(t)
    const req = preview(p)
    const cancelled = p.runReplace()
    assert.match(msgState.current?.message ?? '', /1 个文件中的 2 处「red」→「green」/)
    settleMsgBox(false)
    await cancelled
    assert.equal(sent.length, 1)
    assert.ok(Number.isSafeInteger(req.previewId) && req.previewId > 0)
    assert.deepEqual(await tryReplace(p), [{ ...req, t: 'replaceInFiles', replacement: 'green' }])
    assert.equal((await tryReplace(p)).length, 1)
  })
})
