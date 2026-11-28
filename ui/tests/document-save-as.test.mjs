import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import { runInNewContext } from 'node:vm'
import { createPinia } from 'pinia'
import { createSSRApp } from 'vue'
import { compileScript, parse } from 'vue/compiler-sfc'
import { renderToString } from 'vue/server-renderer'

// 执行 App 的真实 setup 和桥订阅；不渲染子组件，也不启动 onMounted 的定时器/插件。
const appUrl = new URL('../src/App.vue', import.meta.url)
registerHooks({
  resolve(specifier, context, next) {
    if (specifier.startsWith('.') && context.parentURL) {
      for (const suffix of ['.ts', '/index.ts']) {
        const url = new URL(specifier + suffix, context.parentURL)
        if (existsSync(url)) return next(url.href, context)
      }
    }
    return next(specifier, context)
  },
  load(url, context, next) {
    if (url === appUrl.href) {
      const { descriptor } = parse(readFileSync(appUrl, 'utf8'), { filename: 'App.vue' })
      return { format: 'module-typescript', shortCircuit: true, source: compileScript(descriptor, { id: 'save-as' }).content }
    }
    if (url.endsWith('.vue')) return { format: 'module', shortCircuit: true, source: 'export default {}' }
    if (url.endsWith('/components/native/index.ts')) {
      return { format: 'module', shortCircuit: true, source: 'export const AppButton = {}, AppConfigProvider = {}, appDarkTheme = {}' }
    }
    return next(url, context)
  },
})

const sent = []
const webview = new EventTarget()
webview.postMessage = msg => sent.push(msg)
const reply = data => webview.dispatchEvent(new MessageEvent('message', { data }))
const editor = {}
runInNewContext(readFileSync(new URL('../native/components/editor-shim.js', import.meta.url), 'utf8'), editor)
globalThis.window = { chrome: { webview }, crabpadEditor: editor.crabpadEditor, setTimeout, clearTimeout }
globalThis.document = {
  baseURI: 'https://app.local/',
  documentElement: { dataset: {}, style: { setProperty() {} } },
  getElementById: () => null,
}

const { default: App } = await import('../src/App.vue')
const { useDocuments } = await import('../src/stores/documents.ts')
const { msgState, settleMsgBox } = await import('../src/msgbox.ts')
const pinia = createPinia()
await renderToString(createSSRApp({ ...App, render: () => null }).use(pinia))
const docs = useDocuments(pinia)
const other = 'C:/other.txt'
const tabState = () => docs.tabs.map(({ path, dirty }) => [path, dirty])

async function startSaveAs(source) {
  docs.$reset()
  settleMsgBox(false)
  sent.length = 0
  await docs.appendTab(source, 'edited A', 'UTF-8', '纯文本', true)
  await docs.appendTab(other, 'edited B', 'UTF-8', '纯文本', true)
  docs.setActive(0)
  docs.saveAsActive()
  assert.deepEqual(sent, [{ t: 'fileSaveAs', text: 'edited A', encoding: 'UTF-8', bom: false }])
  docs.setActive(1)
  assert.deepEqual(tabState(), [[source, true], [other, true]], '发出请求不是写盘成功')
}

function requestOtherSave() {
  docs.saveActive()
  assert.deepEqual(sent.at(-1), { t: 'fileSave', path: other, text: 'edited B', encoding: 'UTF-8', bom: false })
}

for (const [name, source, terminal] of [
  ['取消', null, { t: 'fileOpenCancelled' }],
  ['失败', 'C:/original.txt', { t: 'fileIOError', op: 'saveAs', error: 'write denied' }],
]) {
  test(`另存为${name}后普通保存 B：A 保留原路径和脏位，只有 B 变干净`, async () => {
    await startSaveAs(source)
    reply(terminal)
    if (terminal.t === 'fileIOError') assert.match(msgState.current.message, /write denied/)
    else assert.equal(msgState.current, null, '取消不弹错')
    assert.deepEqual(tabState(), [[source, true], [other, true]])
    requestOtherSave()
    reply({ t: 'fileSaved', path: other })
    assert.deepEqual(tabState(), [[source, true], [other, false]])
  })
}

for (const unrelatedError of [false, true]) {
  test(`另存为${unrelatedError ? '遇不相关 save 错误后' : ''}成功：按回包顺序只写回各自的标签`, async () => {
    await startSaveAs(null)
    if (unrelatedError) {
      reply({ t: 'fileIOError', op: 'save', error: 'other write failed' })
      assert.match(msgState.current.message, /other write failed/)
    }
    requestOtherSave() // B 已发起普通保存，A 的另存为尚未回包
    assert.deepEqual(tabState(), [[null, true], [other, true]])
    const destination = 'C:/saved-as.txt'
    reply({ t: 'fileSaved', path: destination })
    assert.deepEqual(tabState(), [[destination, false], [other, true]])
    reply({ t: 'fileSaved', path: other })
    assert.deepEqual(tabState(), [[destination, false], [other, false]])
  })
}

test('reopening a clean file refreshes its existing model and file metadata', async () => {
  docs.$reset()
  const path = 'C:/reopened.txt'
  const tab = await docs.appendTab(path, 'old disk text', 'UTF-8', '纯文本', false)
  const model = tab.model

  await docs.openFromHost({
    t: 'fileOpened', path, text: 'new disk text', encoding: 'UTF-16LE', format: '纯文本', bom: true,
  })

  assert.equal(docs.tabs.length, 1, 'reopen activates the existing tab')
  assert.strictEqual(docs.activeTab.model, model, 'reopen retains the existing editor model')
  assert.equal(model.getValue(), 'new disk text')
  assert.equal(docs.activeTab.encoding, 'UTF-16LE')
  assert.equal(docs.activeTab.bom, true)
  assert.equal(docs.activeTab.dirty, false, 'loading host text is not a user edit')

  model.setValue('unsaved edit')
  assert.equal(docs.activeTab.dirty, true)
  await docs.openFromHost({
    t: 'fileOpened', path, text: 'host unsaved edit', encoding: 'UTF-16LE', format: '纯文本', bom: true,
  })
  assert.equal(model.getValue(), 'unsaved edit', 'a dirty tab must keep its in-memory draft')
  assert.equal(docs.activeTab.dirty, true)
})

const largePath = 'C:/reopened.js'
const largeReply = {
  t: 'fileLarge', path: largePath, encoding: 'GB18030', format: 'JavaScript', sizeBytes: 64 * 1024 * 1024, bom: false,
}
const linesReply = {
  t: 'linesRead', path: largePath, startLine: 1, count: 2, totalLines: 200_000, text: 'disk line 1\ndisk line 2',
}

test('reopening a file that has grown switches the existing tab to a fresh read-only window', async () => {
  docs.$reset()
  const { model } = await docs.appendTab(largePath, 'old disk text', 'UTF-8', 'JavaScript', false, false, true)
  model.setLanguageId('javascript')
  await docs.appendTab(other, 'other tab', 'UTF-8', '纯文本', false)
  sent.length = 0

  await docs.openLargeFromHost(largeReply)

  assert.equal(docs.tabs.length, 2)
  assert.strictEqual(docs.activeTab.model, model)
  assert.equal(docs.activeTab.large, true)
  assert.equal(docs.activeTab.encoding, 'GB18030')
  assert.equal(docs.activeTab.bom, false)
  assert.equal(model.getLanguageId(), 'plaintext')
  assert.deepEqual(sent.at(-1), { t: 'readLines', path: largePath, encoding: 'GB18030', startLine: 1, count: 500 })
  docs.handleLinesRead(linesReply)
  assert.equal(model.getValue(), linesReply.text)
  assert.equal(docs.activeTab.largeState.totalLines, linesReply.totalLines)
  assert.equal(docs.activeTab.dirty, false)
})

test('reopening a file that has shrunk restores an editable full model and ignores stale windows', async () => {
  docs.$reset()
  await docs.openLargeFromHost(largeReply)
  docs.handleLinesRead(linesReply)
  const { model } = docs.activeTab
  model.setLanguageId('javascript')

  await docs.openFromHost({
    t: 'fileOpened', path: largePath, text: 'let status = "short"', encoding: 'UTF-8', format: 'JavaScript', bom: true,
  })

  assert.equal(docs.tabs.length, 1)
  assert.strictEqual(docs.activeTab.model, model)
  assert.ok(!docs.activeTab.large)
  assert.equal(docs.activeTab.largeState, undefined)
  assert.equal(docs.activeTab.encoding, 'UTF-8')
  assert.equal(docs.activeTab.bom, true)
  assert.equal(model.getLanguageId(), 'plaintext')
  assert.equal(docs.activeTab.dirty, false)
  docs.handleLinesRead(linesReply)
  assert.equal(model.getValue(), 'let status = "short"')
  model.setValue('let status = "edited"')
  assert.equal(docs.activeTab.dirty, true)
})
