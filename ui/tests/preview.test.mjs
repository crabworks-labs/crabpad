import { test, describe, after } from 'node:test'
import assert from 'node:assert/strict'
import { registerHooks, createRequire } from 'node:module'
import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { build } from 'esbuild'
import { runInNewContext } from 'node:vm'
import { setImmediate as settle } from 'node:timers/promises'
import { join, resolve } from 'node:path'

await describe("Anchor synchronization", async () => {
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

  const { lineRatioToScrollTop, scrollTopToLineRatio, measureAnchors } = await import('../src/preview/anchorSync.ts')

  test('lineRatio maps endpoints exactly and interpolates linearly between blocks', () => {
    const anchors = [0, 100, 300, 600] // 块高不均（100/200/300）
    const max = 400
    assert.equal(lineRatioToScrollTop(anchors, max, 0), 0, '首行 → 首块顶')
    assert.equal(lineRatioToScrollTop(anchors, max, 1), 400, '末行钳位到 maxScroll（末块 600 超出视口底）')
    // 0.5 → pos=1.5 → 100..300 插值 = 200
    assert.equal(lineRatioToScrollTop(anchors, max, 0.5), 200)
    // 0.25 → pos=0.75 → 0..100 插值 = 75
    assert.equal(lineRatioToScrollTop(anchors, max, 0.25), 75)
  })

  test('lineRatio clamps out-of-range input and degenerate anchor sets', () => {
    const anchors = [0, 100]
    assert.equal(lineRatioToScrollTop(anchors, 100, -1), 0, '负值钳 0')
    assert.equal(lineRatioToScrollTop(anchors, 100, 2), 100, '超 1 钳 maxScroll')
    assert.equal(lineRatioToScrollTop([], 100, 0.5), 0, '空锚点 = 0')
    assert.equal(lineRatioToScrollTop([50], 100, 0.5), 0, '单锚点 = 0')
  })

  test('scrollTopToLineRatio inverts lineRatioToScrollTop within block resolution', () => {
    const anchors = [0, 100, 300, 600]
    const max = 400
    // 只采样映射后未触顶的比值（>0.75 会钳位到 max，端点不可逆性质已单独断言）
    for (const ratio of [0, 0.1, 0.25, 0.5, 0.75]) {
      const top = lineRatioToScrollTop(anchors, max, ratio)
      const back = scrollTopToLineRatio(anchors, max, top)
      assert.ok(Math.abs(back - ratio) < 0.01, `round-trip ${ratio} → ${top} → ${back}`)
    }
    // 端点 1 → maxScroll 钳位后不可逆（视口底 ≠ 末块底）——反推得锚点空间真实比值
    const endTop = lineRatioToScrollTop(anchors, max, 1)
    assert.equal(endTop, 400)
    assert.ok(scrollTopToLineRatio(anchors, max, endTop) < 1, '钳位端反推 < 1（数学性质非缺陷）')
  })

  test('scrollTopToLineRatio clamps and handles degenerate sets', () => {
    assert.equal(scrollTopToLineRatio([], 100, 50), 0)
    assert.equal(scrollTopToLineRatio([0], 100, 50), 0)
    // max=100 落在 0..200 块中点 → 0.25（锚点空间映射，与末块钳位无关）
    assert.equal(scrollTopToLineRatio([0, 200], 100, 999), 0.5, '钳到 max=100 落 0..200 块中点')
    assert.equal(scrollTopToLineRatio([0, 200], 100, -5), 0, '负值钳 0')
  })

  test('measureAnchors falls back to [0] with no DOM children (node contract)', () => {
    globalThis.HTMLElement ??= class HTMLElement {}
    // node 环境无 HTMLElement：非 DOM 子元素全部过滤 → [0] 兜底（DOM 路径由冒烟覆盖）
    assert.deepEqual(measureAnchors({ children: [] }), [0])
    assert.deepEqual(measureAnchors({ children: [{ offsetTop: 42 }] }), [0])
  })
})

await describe("Model synchronization and product preview", async () => {
  const root = fileURLToPath(new URL('../../', import.meta.url))
  const sdkRoot = process.env.CRABPAD_SDK_DIR ? resolve(process.env.CRABPAD_SDK_DIR) : resolve(root, '..', 'crabpad-sdk')
  const plugins = createRequire(import.meta.url)(join(sdkRoot, 'tests/helpers/native-ui-compiler.cjs'))
  // Use AppFull, its actual TabBar/EditorHost/PreviewPane, Pinia and vendored plugin.
  // Only the synchronous Rust kernel, native input and the plugin directory IO are at the boundary.
  const { outputFiles: [bundle] } = await build({
    absWorkingDir: root, stdin: { resolveDir: root, contents:
      `import './ui/src/main.ts'; export { useDocuments } from './ui/src/stores/documents';` },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020', minify: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    nodePaths: [join(root, 'ui/node_modules')],
    alias: {
      vue: plugins.NATIVE_VUE,
      '@css-render/vue3-ssr': plugins.CSSR_NATIVE,
      'crabpad-ui': join(sdkRoot, 'vue-native/components/native/index.ts'),
      'crabpad-sdk/runtime': join(sdkRoot, 'vue-native/runtime/starter-runtime.js'),
      'crabpad-sdk/window': join(sdkRoot, 'vue-native/runtime/window-api.js'),
      'crabpad-sdk/shell': join(sdkRoot, 'vue-native/components/index.js'),
      'crabpad-sdk/host': join(sdkRoot, 'vue-native/runtime/host-api.js'),
    },
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    plugins: [plugins.naiveEsmPlugin, plugins.nativeVuePlugin, plugins.templateTsPlugin, plugins.vueSfcPlugin],
  })

  const nodes = function* (n) { yield n; for (const child of n.__children || []) yield* nodes(child) }
  const text = n => n.nodeType === 8 ? '' : (n.__text ?? n.textContent ?? '') + (n.__children || []).map(text).join('')
  const norm = uri => uri.replace(/^file:\/\/\//, '').replace(/\\/g, '/').toLowerCase()

  async function product() {
    const handles = new Map(), paths = new Map()
    let seq = 37, now = 0, reads = 0, editorElement
    const create = (value, lang, uri = '') => {
      const doc = paths.get(norm(uri)) || { value, revision: 0 }
      handles.set(++seq, { doc, lang })
      return seq
    }
    const kb = {
      kernelCreate: create, kernelCreateAt: create,
      kernelGetValue: id => { reads++; return handles.get(id).doc.value },
      kernelSetValue: (id, value) => { handles.get(id).doc.value = value; return true },
      kernelGetLanguage: id => handles.get(id).lang,
      kernelLineCount: id => handles.get(id).doc.value.split('\n').length,
      kernelLineContent: (id, line) => handles.get(id).doc.value.split('\n')[line - 1] || '',
      kernelDispose: id => handles.delete(id),
    }
    const assets = new Map(), summaries = []
    for (const id of ['crabpad-lang-markdown', 'crabpad-lang-json']) {
      const dir = join(root, 'ui/public/plugins', id)
      const manifest = JSON.parse(readFileSync(join(dir, 'plugin.json'), 'utf8'))
      summaries.push({ ...manifest, error: null, system: true, enabled: true, manifest })
      const files = ['main.js']
      if (id.endsWith('markdown')) files.push('vendor/marked/marked.umd.js', 'vendor/dompurify/purify.min.js')
      for (const file of files) assets.set(`https://app.local/plugins/${id}/${file}`, readFileSync(join(dir, file), 'utf8'))
    }
    const module = { exports: {} }
    const host = { module, exports: module.exports, __kb: kb, __vlineNowMs: () => now,
      __crabpadPluginAsset: url => assets.get(url) ?? '' }
    runInNewContext(bundle.text, host)
    const v = host.VLINE
    const api = host.crabpadEditor.editor, createEditor = api.create
    api.create = (el, options) => { editorElement ??= el; return createEditor(el, options) }
    v.mount('', '{}')
    await settle()
    assert.ok(JSON.parse(v.takeOutbound()).some(m => m.t === 'pluginList'))
    v.pushHost({ t: 'pluginListResult', pluginsDir: null, plugins: summaries })
    await settle()
    let tree = editorElement
    assert.ok(tree, 'real EditorHost mounted')
    while (tree.__tag !== 'ROOT') tree = tree.__parent
    const find = pred => [...nodes(tree)].find(pred)
    const byClass = name => find(n => n.classList?.contains(name))
    const docs = module.exports.useDocuments()
    return { docs, api, v, kb, find, byClass, handles, reads: () => reads,
      open: async (path, value) => {
        const doc = { value, revision: 0 }
        paths.set(norm(path), doc)
        v.pushHost({ t: 'fileOpened', path, text: value, bom: false, encoding: 'UTF-8', format: path.endsWith('.md') ? 'Markdown' : 'JSON' })
        await settle()
        assert.equal(docs.activeTab?.path, path, 'real fileOpened')
        return doc
      },
      tap: async (n, type = 'click') => {
        assert.ok(n, `missing ${type} target`)
        v.tap(n.__id, JSON.stringify({ type, x: 35, y: 20 }))
        await settle()
        assert.equal(JSON.parse(v.diag()).error, '')
      },
      advance: async ms => { now += ms; v.pumpTimers(); await settle() },
    }
  }

  test('AppFull: clicking the first of two same-named documents selects its native model handle', async () => {
    const f = await product()
    await f.open('D:\\first\\note.md', '# one')
    await f.open('D:\\second\\note.md', '# two')
    const [a, b] = f.docs.tabs
    f.v.drainActs()
    await f.tap(f.find(n => n.classList?.contains('tab') && n.getAttribute('title') === a.path))
    assert.equal(f.docs.activeTab.model, a.model)
    const acts = JSON.parse(f.v.drainActs()).filter(a => a.name === 'tab.switch')
    assert.deepEqual(acts.map(a => JSON.parse(a.arg).handle), [a.model.__kbHandle],
      'must select by the actual kernel handle, not tab index, label, or frontend id')
    assert.notEqual(a.id, a.model.__kbHandle)
    assert.equal(f.docs.editor.getModel(), a.model)
    const secondary = f.api.create({}, { model: b.model })
    assert.equal(secondary.getModel(), b.model)
    secondary.setModel(null)
    assert.equal(secondary.getModel(), null)
    assert.equal(f.docs.editor.getModel(), a.model, 'model selection belongs to each editor instance')
  })

  test('AppFull: normal FindPanel and context format read and write the active JSON model', async () => {
    const f = await product(), src = '{\n"needle":3\n}'
    const doc = await f.open('D:\\docs\\data.json', src)
    assert.equal(f.v.probeUi('openFindPanel'), 'ok')
    await settle()
    const field = [...nodes(f.byClass('find-field'))].find(n => n.__tag === 'input')
    assert.ok(field)
    assert.equal(f.v.inputSet(JSON.stringify({ id: field.__id, text: 'needle' })), 'ok')
    await settle(); await f.advance(300)
    assert.match(text(f.byClass('find-count')), /1/, 'FindPanel must count the matching line')
    await f.tap(f.byClass('editor-host-split'), 'contextmenu')
    const label = [...nodes(f.byClass('ctx-menu'))].find(n => n.classList?.contains('mi-label') && /^(格式化|Format)$/.test(text(n)))
    await f.tap(label)
    const requests = JSON.parse(f.v.takeOutbound()).filter(m => m.t === 'formatTextReq')
    assert.equal(requests.length, 1)
    assert.equal(requests[0].text, src)
    f.v.pushHost({ t: 'formatTextResp', reqId: requests[0].reqId, text: '{\n  "needle": 3\n}' })
    await settle()
    assert.equal(doc.value, '{\n  "needle": 3\n}')
  })

  test('AppFull: native content revisions refresh the open Markdown preview only after its normal debounce', async () => {
    const f = await product()
    await f.open('D:\\docs\\other.md', '# other')
    const native = await f.open('D:\\docs\\draft.md', '# original')
    const [other, active] = f.docs.tabs, handle = active.model.__kbHandle
    await f.tap(f.byClass('preview-toggle'))
    const heading = () => text(f.find(n => n.__tag === 'h1'))
    assert.equal(heading(), 'original')
    const publish = () => f.v.setProps(JSON.stringify({ nativeEdit: { handle, revision: native.revision } }))
    publish() // initial binding, not an edit
    let count = 0, otherCount = 0
    active.model.onDidChangeContent(() => count++)
    other.model.onDidChangeContent(() => otherCount++)
    const initial = f.docs.contentVersion
    for (const [i, word] of ['keyboard', '中文', 'keyboard'].entries()) {
      const previous = heading()
      native.value = `# ${word}` // Rust input boundary, never use model.setValue as native input
      native.revision++
      const before = f.reads()
      publish(); publish() // a status/caret push of the same version is not another edit
      assert.equal(f.reads(), before, 'notification must not copy or compare full text')
      await settle()
      assert.equal(f.docs.contentVersion, initial + i + 1)
      assert.equal(count, i + 1)
      assert.equal(otherCount, 0)
      await f.advance(299)
      assert.equal(heading(), previous)
      await f.advance(1)
      assert.equal(heading(), word)
    }
    active.model.setValue('# from JS')
    publish()
    assert.equal(count, 4, 'JS writes already notified their listeners')
    assert.equal(other.dirty, false)
    f.v.setProps(JSON.stringify({ nativeEdit: { handle: 99999, revision: 1 } }))
    assert.equal(f.docs.contentVersion, initial + 4, 'unknown handles must not fall back to active model')
  })

  test('real Markdown task items retain distinct read-only marks without opening the input grammar', async () => {
    const f = await product()
    await f.open('D:\\docs\\tasks.md', '- [ ] one\n- [x] two\n\n<input type="text" value="not preview text">')
    await f.tap(f.byClass('preview-toggle'))
    const body = f.byClass('preview-body')
    assert.ok(body)
    const items = [...nodes(body)].filter(n => n.__tag === 'li')
    assert.deepEqual(items.map(n => text(n).trim()), ['[ ] one', '[x] two'])
    assert.equal([...nodes(body)].some(n => n.__tag === 'input'), false)
    await f.tap(items[0])
    assert.equal(text(items[0]).trim(), '[ ] one')
  })

  test('real preview delegate folds nested items and shows offline image feedback without a request', async () => {
    const f = await product()
    await f.open('D:\\docs\\list.md', '- outer\n  - inner\n\n![pic](https://example.test/offline.png)')
    await f.tap(f.byClass('preview-toggle'))
    const body = f.byClass('preview-body'), li = [...nodes(body)].find(n => n.tagName === 'LI')
    const remote = f.byClass('remote-img'), seen = []
    body.addEventListener('click', e => seen.push([e.target, e.currentTarget]))
    f.v.takeOutbound()
    await f.tap(li)
    assert.equal(li.classList.contains('collapsed'), true)
    await f.tap(remote)
    await f.advance(300)
    assert.ok(f.byClass('img-error'))
    assert.equal(f.byClass('remote-img'), undefined)
    assert.deepEqual(seen, [[li, body], [remote, body]])
    assert.equal(JSON.parse(f.v.takeOutbound()).some(m => m.t === 'readImage'), false)
  })
})
