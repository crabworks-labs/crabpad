import { test, describe, after } from 'node:test'
import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'
import { existsSync, readFileSync } from 'node:fs'
import { runInNewContext } from 'node:vm'
import { createPinia } from 'pinia'
import { createSSRApp } from 'vue'
import { compileScript, parse } from 'vue/compiler-sfc'
import { renderToString } from 'vue/server-renderer'

await describe("Encoding and tab positioning", async () => {
  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())

  const { ENCODINGS, canConvert, canReinterpret } = await import('../src/stores/encRules.ts')
  const { centerScrollLeft } = await import('../src/stores/tabScroll.ts')
  const { parseHostMessage } = await import('../src/bridge/protocol.ts')

  test('ENCODINGS 白名单镜像宿主 src/lang.rs Encoding 枚举（4 编码）', () => {
    assert.deepEqual([...ENCODINGS], ['UTF-8', 'GBK', 'UTF-16LE', 'UTF-16BE'])
  })

  test('重读：需磁盘来源 + 非大文件/切片 + 目标 ≠ 当前编码', () => {
    const base = { encoding: 'GBK', bom: false, path: 'C:/a.txt' }
    assert.equal(canReinterpret(base, 'UTF-8'), true)
    assert.equal(canReinterpret(base, 'GBK'), false, '当前编码置灰')
    assert.equal(canReinterpret({ ...base, path: null }, 'UTF-8'), false, '未保存标签无重读对象')
    assert.equal(canReinterpret({ ...base, large: true }, 'UTF-8'), false)
    assert.equal(canReinterpret({ ...base, sliceOf: {} }, 'UTF-8'), false)
  })

  test('转码保存：非大文件/切片 + 目标 ≠ 当前编码；未保存标签可用（随另存生效）', () => {
    const base = { encoding: 'UTF-8', bom: false, path: 'C:/a.txt' }
    assert.equal(canConvert(base, 'GBK'), true)
    assert.equal(canConvert(base, 'UTF-8'), false, '当前编码置灰')
    assert.equal(canConvert({ ...base, path: null }, 'GBK'), true, '未保存可转码')
    assert.equal(canConvert({ ...base, large: true }, 'GBK'), false)
    assert.equal(canConvert({ ...base, sliceOf: {} }, 'GBK'), false)
  })

  test('centerScrollLeft：居中 delta 计算 + 钳位 ≥0', () => {
    // 溢出场景：容器宽 400（视口系 left=0），标签 left=900 宽 100，当前 scrollLeft=0
    // 目标 = 0 + (900-0) - (400-100)/2 = 900 - 150 = 750
    assert.equal(centerScrollLeft(0, 400, 0, 900, 100), 750)
    // 标签已在视口内靠左：标签 left=50（scrollLeft 后视口系），容器 left=0
    // delta = 50 - 150 = -100 → 当前 200 + (-100) = 100
    assert.equal(centerScrollLeft(200, 400, 0, 50, 100), 100)
    // 未溢出/标签靠左：delta 为负且超过当前值 → 钳位 0
    assert.equal(centerScrollLeft(0, 400, 0, 20, 100), 0)
  })

  test('fileReopened 解析：bom 容缺省（旧宿主归 false）+ 字段缺失拒', () => {
    const m = parseHostMessage({ t: 'fileReopened', path: 'C:/a', text: 'x', encoding: 'GBK', format: '纯文本', bom: true })
    assert.equal(m?.t, 'fileReopened')
    assert.equal(m?.bom, true)
    const old = parseHostMessage({ t: 'fileReopened', path: 'C:/a', text: 'x', encoding: 'GBK', format: '纯文本' })
    assert.equal(old?.bom, false, '缺省归 false')
    assert.equal(parseHostMessage({ t: 'fileReopened', path: 'C:/a', text: 'x' }), null, '缺 encoding/format 整条拒')
  })
})

await describe("Byte order mark", async () => {
  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())

  const { canAddBom, canRemoveBom } = await import('../src/stores/bomRules.ts')
  const { parseHostMessage } = await import('../src/bridge/protocol.ts')

  test('移除 BOM：仅带 BOM 的常规标签可用', () => {
    assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true }), true)
    assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: false }), false)
    assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true, large: true }), false)
    assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true, sliceOf: {} }), false)
  })

  test('添加 BOM：无 BOM 且编码有 BOM 概念（GBK 不可）、非大文件/切片', () => {
    assert.equal(canAddBom({ encoding: 'UTF-8', bom: false }), true)
    assert.equal(canAddBom({ encoding: 'UTF-8', bom: true }), false)
    assert.equal(canAddBom({ encoding: 'GBK', bom: false }), false)
    assert.equal(canAddBom({ encoding: 'UTF-16LE', bom: false }), true)
    assert.equal(canAddBom({ encoding: 'UTF-8', bom: false, large: true }), false)
    assert.equal(canAddBom({ encoding: 'UTF-8', bom: false, sliceOf: {} }), false)
  })

  test('fileOpened/fileLarge/sessionRestore 解析：bom 容缺省（旧宿主归 false）', () => {
    const opened = parseHostMessage({ t: 'fileOpened', path: 'C:/a', text: 'x', encoding: 'UTF-8', format: '纯文本', bom: true })
    assert.equal(opened?.bom, true)
    const openedOld = parseHostMessage({ t: 'fileOpened', path: 'C:/a', text: 'x', encoding: 'UTF-8', format: '纯文本' })
    assert.equal(openedOld?.bom, false)
    const large = parseHostMessage({ t: 'fileLarge', path: 'C:/a', sizeBytes: 9, encoding: 'UTF-8', format: '纯文本', bom: true })
    assert.equal(large?.bom, true)
    const sess = parseHostMessage({ t: 'sessionRestore', session: { tabs: [{ path: 'C:/b', text: 'y', encoding: 'UTF-8', format: '纯文本', dirty: false, bom: true }], active: 0 } })
    assert.equal(sess?.session?.tabs[0]?.bom, true)
    const sessOld = parseHostMessage({ t: 'sessionRestore', session: { tabs: [{ path: 'C:/b', text: 'y', encoding: 'UTF-8', format: '纯文本', dirty: false }], active: 0 } })
    assert.equal(sessOld?.session?.tabs[0]?.bom, false)
  })
})

await describe("Session restoration", async () => {
  // Match Vite's extensionless TypeScript imports without adding a test dependency.
  const moduleHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier.startsWith('.') && context.parentURL) {
        const url = new URL(`${specifier}.ts`, context.parentURL)
        if (existsSync(url)) return nextResolve(url.href, context)
      }
      return nextResolve(specifier, context)
    },
  })
  after(() => moduleHooks.deregister())

  const { resolveRestoredActiveIndex } = await import('../src/stores/sessionFocus.ts')

  const tabs = (...paths) => paths.map((path) => ({ path }))

  test('恢复窗口内的显式打开路径优先于快照 active（双击启动文件定位）', () => {
    // 快照 active=2，启动文件在标签 0 → 激活 0（修复前被抢回 2）
    assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\b.txt', 'C:\\c.txt'), 'C:\\a.txt', 2), 0)
  })

  test('显式打开路径在标签列末尾（启动文件不在会话中、新建标签）', () => {
    assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\d.txt'), 'C:\\d.txt', 0), 1)
  })

  test('无显式打开请求 → 回落快照 active', () => {
    assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\b.txt'), null, 1), 1)
  })

  test('显式路径未命中（极端时序下标签尚未入列）→ 回落快照 active', () => {
    assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt', 'C:\\b.txt'), 'C:\\missing.txt', 1), 1)
  })

  test('快照 active 越界钳位；空标签列 → -1', () => {
    assert.equal(resolveRestoredActiveIndex(tabs('C:\\a.txt'), null, 7), 0)
    assert.equal(resolveRestoredActiveIndex(tabs(), null, 3), -1)
    assert.equal(resolveRestoredActiveIndex(tabs(), 'C:\\a.txt', 0), -1)
  })

  test('未保存标签（path=null）不被 focusPath 误命中', () => {
    assert.equal(resolveRestoredActiveIndex(tabs(null, 'C:\\a.txt'), 'C:\\a.txt', 0), 1)
  })
})

await describe("Save as", async () => {
  const globals = ["window","document"]
  const originals = globals.map(name => Object.getOwnPropertyDescriptor(globalThis, name))
  after(() => globals.forEach((name, index) => {
    const original = originals[index]
    if (original) Object.defineProperty(globalThis, name, original)
    else delete globalThis[name]
  }))

  // 执行 App 的真实 setup 和桥订阅；不渲染子组件，也不启动 onMounted 的定时器/插件。
  const appUrl = new URL('../src/App.vue', import.meta.url)
  const moduleHooks = registerHooks({
    resolve(specifier, context, next) {
      if (specifier === 'crabpad-sdk/shell' || specifier === 'crabpad-sdk/window' || specifier === 'crabpad-ui') {
        return { url: `virtual:${specifier}`, shortCircuit: true }
      }
      if (specifier.startsWith('.') && context.parentURL) {
        for (const suffix of ['.ts', '/index.ts']) {
          const url = new URL(specifier + suffix, context.parentURL)
          if (existsSync(url)) return next(url.href, context)
        }
      }
      return next(specifier, context)
    },
    load(url, context, next) {
      if (url === 'virtual:crabpad-ui') {
        return { format: 'module', shortCircuit: true, source: "export const AppAlert = {}, AppButton = {}, AppCard = {}, AppCheckbox = {}, AppConfigProvider = {}, AppTable = {}, AppDropdown = {}, AppForm = {}, AppInput = {}, AppModal = {}, AppRadio = {}, AppRadioGroup = {}, AppSlider = {}, AppMessageProvider = {}, AppNotificationProvider = {}, AppPopover = {}, AppSelect = {}, AppSwitch = {}, AppTag = {}, appDarkTheme = {}\nexport const useAppMessage = () => ({})\nexport const useAppNotification = () => ({})" }
      }
      if (url === 'virtual:crabpad-sdk/shell') {
        return { format: 'module', shortCircuit: true, source: 'export const AppTitleBar = {}, AppMenuBar = {}' }
      }
      if (url === 'virtual:crabpad-sdk/window') {
        return { format: 'module', shortCircuit: true, source: 'export function useWindow() { return globalThis.window?.crabpad?.window }' }
      }
      if (url === appUrl.href) {
        const { descriptor } = parse(readFileSync(appUrl, 'utf8'), { filename: 'App.vue' })
        return { format: 'module-typescript', shortCircuit: true, source: compileScript(descriptor, { id: 'save-as' }).content }
      }
      if (url.endsWith('.vue')) return { format: 'module', shortCircuit: true, source: 'export default {}' }
      return next(url, context)
    },
  })
  after(() => moduleHooks.deregister())

  const sent = []
  const webview = new EventTarget()
  webview.postMessage = msg => sent.push(msg)
  const reply = data => webview.dispatchEvent(new MessageEvent('message', { data }))
  const editor = {}
  runInNewContext(readFileSync(new URL('../src/native/editor-shim.js', import.meta.url), 'utf8'), editor)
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
})
