import { test, before } from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { runInNewContext } from 'node:vm'
import { fileURLToPath } from 'node:url'
import { createRequire } from 'node:module'
import { readFileSync, existsSync } from 'node:fs'
import { join } from 'node:path'
import { setImmediate as settle } from 'node:timers/promises'

const root = fileURLToPath(new URL('../../', import.meta.url))
let parseHostMessage
before(async () => {
  const { outputFiles: [bundle] } = await build({
    absWorkingDir: root,
    stdin: { resolveDir: root, contents: `export { parseHostMessage } from './ui/src/bridge/protocol';` },
    bundle: true, write: false, format: 'cjs', platform: 'node', logLevel: 'silent',
  })
  const module = { exports: {} }
  runInNewContext(bundle.text, { module, exports: module.exports })
  parseHostMessage = module.exports.parseHostMessage
})

let productBundle
const nodes = function* (node) { yield node; for (const child of node.__children || []) yield* nodes(child) }
const text = node => node ? (node.__text ?? node.textContent ?? '') + (node.__children || []).map(text).join('') : ''
async function product() {
  const pluginDir = join(root, 'ui/public/plugins/crabpad-lang-log')
  assert.ok(existsSync(join(pluginDir, 'plugin.json')), '独立日志插件必须随系统插件分发')
  if (!productBundle) {
    const { buildLogViewBundle } = createRequire(import.meta.url)('../../packages/crabpad-sdk/tests/crabpad/helpers/log-view-bundle.cjs')
    productBundle = await buildLogViewBundle(true)
  }
  const handles = new Map()
  let handle = 20, now = 0, element
  const create = (value, lang) => { handles.set(++handle, { value, lang }); return handle }
  const kb = { kernelCreate: create, kernelCreateAt: create,
    kernelGetValue: id => handles.get(id).value,
    kernelSetValue: (id, value) => { handles.get(id).value = value; return true },
    kernelGetLanguage: id => handles.get(id).lang,
    kernelLineCount: id => handles.get(id).value.split('\n').length,
    kernelLineContent: (id, line) => handles.get(id).value.split('\n')[line - 1] ?? '',
    kernelDispose: id => handles.delete(id),
  }
  const manifest = JSON.parse(readFileSync(join(pluginDir, 'plugin.json'), 'utf8'))
  const script = readFileSync(join(pluginDir, 'main.js'), 'utf8')
  const module = { exports: {} }
  const host = { module, exports: module.exports, __kb: kb, __vlineNowMs: () => now,
    __crabpadPluginAsset: () => script }
  runInNewContext(productBundle, host)
  const v = host.VLINE, api = host.crabpadEditor.editor, createEditor = api.create
  api.create = (el, options) => { element ??= el; return createEditor(el, options) }
  // 产品 shim 不从 JS pump 执行 interval；在夹具里显式驱动真实 App 注册的回调。
  const intervals = new Map(), setInterval = host.setInterval, clearInterval = host.clearInterval
  host.setInterval = (fn, delay) => { const id = setInterval(fn, delay); intervals.set(id, { fn, delay }); return id }
  host.clearInterval = id => { intervals.delete(id); clearInterval(id) }
  v.mount('', '{}'); await settle()
  v.takeOutbound()
  v.pushHost({ t: 'pluginListResult', pluginsDir: null, plugins: [{ ...manifest, manifest, error: null, system: true, enabled: true }] })
  await settle()
  let tree = element
  while (tree.__tag !== 'ROOT') {
    assert.ok(tree.__parent, 'EditorHost 必须挂在真实 AppFull 根节点上')
    tree = tree.__parent
  }
  const byClass = name => [...nodes(tree)].find(node => node.classList?.contains(name))
  const tap = async node => {
    assert.ok(node, 'missing click target')
    v.tap(node.__id, JSON.stringify({ type: 'click', x: 35, y: 20 })); await settle()
    assert.equal(JSON.parse(v.diag()).error, '')
  }
  const docs = module.exports.useDocuments(), ui = module.exports.useUi()
  v.pushHost({ t: 'fileOpened', path: 'D:/server-a/app.log', text: 'editable original', encoding: 'UTF-8', format: 'Log', bom: false })
  await settle(); v.takeOutbound()
  assert.equal(JSON.parse(v.diag()).error, '', '整壳运行不得抛错')
  assert.equal(docs.activeTab?.path, 'D:/server-a/app.log', '真实 fileOpened 应建立日志标签')
  assert.ok(byClass('preview-toggle'), JSON.stringify({ tag: tree.__tag, classes: [...nodes(tree)].map(n => n.__className).filter(Boolean), diag: v.diag() }))
  await tap(byClass('preview-toggle'))
  return { docs, ui, settings: module.exports.useSettings(), v, byClass, tap, tree,
    requests: () => JSON.parse(v.takeOutbound()),
    reply: async msg => { v.pushHost(msg); await settle() },
    advance: async ms => { now += ms; v.pumpTimers(); await settle() },
    fireInterval: async delay => { for (const timer of intervals.values()) if (timer.delay === delay) timer.fn(); await settle() },
  }
}

const source = { path: 'D:/server-a/app.log', encoding: 'UTF-8', totalLines: 3, startLine: 1, modifiedMs: 10 }
const row = { path: source.path, line: 2, globalLine: 2, text: '[ERROR] <script>中文</script>', truncated: false }
const log = { viewId: 1, requestId: 7, sources: [source], rows: [row], done: true }

test('log window reply preserves source coordinates and does not become an ordinary document window', () => {
  const msg = parseHostMessage({ t: 'linesRead', path: source.path, startLine: 2,
    count: 1, totalLines: 3, text: row.text, log })
  assert.ok(msg?.log, '日志回包必须保留 log 标记，不能覆盖普通编辑器 rope')
  assert.deepEqual(JSON.parse(JSON.stringify(msg.log)), log)
})

test('joint log search preserves request identity, incremental completion and provenance', () => {
  const msg = parseHostMessage({ t: 'searchInFilesResult', previewId: 7, results: [],
    truncated: false, scanned: 2, skipped: 0, log: { ...log, done: false } })
  assert.ok(msg?.log, '联合日志搜索必须保留独立视图及请求序号')
  assert.equal(msg.log.done, false)
  assert.equal(msg.log.rows[0].line, 2)
})

test('AppFull log view renders escaped provenance without replacing the document model', async () => {
  const f = await product()
  const request = f.requests().find(msg => msg.t === 'readLines' && msg.log)
  assert.ok(request, '真实日志视图必须请求 Rust 日志窗口')
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 3, text: '',
    log: { ...log, viewId: request.log.viewId, requestId: request.log.requestId } })
  assert.ok(f.byClass('log-viewer'))
  assert.match(text(f.byClass('log-rows')), /<script>中文<\/script>/)
  assert.equal([...nodes(f.byClass('log-rows'))].some(node => node.__tag === 'script'), false)
  assert.equal(f.docs.activeTab.model.getValue(), 'editable original')
  assert.equal(f.docs.activeTab.dirty, false)
  f.v.unmount()
})

test('AppFull tail pauses on manual navigation and stops scheduling after unmount', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 3, text: '',
    log: { ...log, viewId: initial.log.viewId, requestId: initial.log.requestId } })
  await f.tap(f.byClass('log-follow'))
  const tail = f.requests().find(msg => msg.log?.action === 'tail')
  assert.ok(tail)
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 3, text: '',
    log: { ...log, viewId: tail.log.viewId, requestId: tail.log.requestId } })
  await f.advance(1500)
  assert.ok(f.requests().some(msg => msg.log?.action === 'tail'))
  await f.tap(f.byClass('log-top'))
  f.requests()
  await f.advance(1500)
  assert.equal(f.requests().some(msg => msg.log?.action === 'tail'), false, '手动阅读不得被尾部回包冲走')
  f.v.unmount(); f.requests()
  await f.advance(5000)
  assert.equal(f.requests().some(msg => msg.log?.action === 'tail'), false)
})

test('AppFull explicit bottom scrolls an unchanged tail when resuming follow', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  const reply = (request, rows = [row]) => f.reply({ t: 'linesRead', path: source.path,
    startLine: 1, count: rows.length, totalLines: 3, text: '',
    log: { ...log, viewId: request.log.viewId, requestId: request.log.requestId, rows } })
  await reply(initial)
  await f.tap(f.byClass('log-follow'))
  await reply(f.requests().find(msg => msg.log?.action === 'tail'))

  const id = f.byClass('log-rows').__id
  f.v.setRects(JSON.stringify({ w: 1080, h: 720, rects: { [id]: [0, 100, 1000, 100] },
    sizes: { [id]: [1000, 100, 1000, 100, 0, 0, 1000, 100] }, scrolls: { [id]: [0, 900, 1000, 1000] } }))
  await f.tap(f.byClass('log-page-up'))
  f.v.take()
  await f.tap(f.byClass('log-bottom'))
  const bottom = f.requests().find(msg => msg.log?.action === 'tail')
  assert.ok(bottom && !bottom.log.after, '到底必须请求完整尾窗')
  await reply(bottom)
  const scrolls = f.v.take().split('\x1e').filter(op => op.includes('__scrollRequest')).map(op => JSON.parse(op.split('\x1f')[3]))
  assert.ok(scrolls.some(request => request.top === Number.MAX_SAFE_INTEGER), '主动到底不应因尾部行未变化跳过滚动')

  await f.advance(1500)
  const poll = f.requests().find(msg => msg.log?.after)
  assert.ok(poll, '到底必须恢复增量跟踪')
  f.v.take()
  await reply(poll, [])
  assert.equal(f.v.take().includes('__scrollRequest'), false, '无新增的后台轮询不应重复滚动')
  f.v.unmount()
})

test('AppFull horizontal scrollbar follows measured overflow and sends a native scroll request', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  f.settings.applyEditor({ wordWrap: false })
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 3, text: '',
    log: { ...log, viewId: initial.log.viewId, requestId: initial.log.requestId } })
  const id = f.byClass('log-rows').__id
  const sizes = { [id]: [1000, 400, 1000, 400, 0, 0, 1000, 400] }
  f.v.setRects(JSON.stringify({ w: 1080, h: 720, rects: { [id]: [0, 100, 1000, 400] },
    sizes, scrolls: { [id]: [0, 0, 2000, 400] } }))
  await f.advance(16)
  const scrollbar = f.byClass('log-horizontal')
  assert.ok(scrollbar, '正文横向溢出时须提供可拖动的滚动条')
  f.v.take()
  assert.equal(f.v.inputSet(JSON.stringify({ id: scrollbar.__id, value: '1000' })), 'ok')
  await settle()
  const ops = f.v.take().split('\x1e').filter(op => op.includes('__scrollRequest'))
  assert.ok(ops.some(op => JSON.parse(op.split('\x1f')[3]).left === 1000), '拖到最右侧须请求原生滚动')
  f.settings.toggleWordWrap()
  await settle()
  assert.equal(f.byClass('log-horizontal'), undefined, '开启换行应移除横向滚动条')
  f.v.unmount()
})

test('AppFull refreshes horizontal extent when source names widen the gutter', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  f.settings.applyEditor({ wordWrap: false })
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 3, text: '',
    log: { ...log, viewId: initial.log.viewId, requestId: initial.log.requestId } })
  const id = f.byClass('log-rows').__id
  const sendLayout = width => f.v.setRects(JSON.stringify({ w: 1080, h: 720, rects: { [id]: [0, 100, 1000, 400] },
    sizes: { [id]: [1000, 400, 1000, 400, 0, 0, 1000, 400] }, scrolls: { [id]: [0, 0, width, 400] } }))
  sendLayout(1000)
  await f.advance(16)
  assert.equal(f.byClass('log-horizontal'), undefined)
  await f.tap(f.byClass('log-file-names'))
  sendLayout(1100)
  await f.advance(16)
  assert.equal(f.byClass('log-horizontal')?.getAttribute('max'), '100', '可见尺寸和滚动偏移不变，新增溢出也必须能滚动')
  await f.tap(f.byClass('log-file-names'))
  sendLayout(1000)
  await f.advance(16)
  assert.equal(f.byClass('log-horizontal'), undefined)
  f.v.unmount()
})

test('AppFull navigation discards stale windows and sends whole-file head/tail requests', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  await f.tap(f.byClass('log-bottom'))
  const bottom = f.requests().find(msg => msg.log?.action === 'tail')
  assert.ok(bottom)
  const response = (request, value) => ({ t: 'linesRead', path: source.path, startLine: 501, count: 1, totalLines: 1000, text: '',
    log: { ...log, sources: [{ ...source, totalLines: 1000 }], rows: [{ ...row, line: 900, globalLine: 900, text: value }],
      viewId: request.log.viewId, requestId: request.log.requestId } })
  await f.reply(response(initial, 'stale window'))
  assert.doesNotMatch(text(f.byClass('log-rows')), /stale window/)
  await f.reply(response(bottom, 'current tail'))
  assert.match(text(f.byClass('log-rows')), /current tail/)
  await f.tap(f.byClass('log-top'))
  const head = f.requests().find(msg => msg.log?.action === 'window')
  assert.equal(head.startLine, 1)
  await f.reply(response(bottom, 'late tail'))
  assert.doesNotMatch(text(f.byClass('log-rows')), /late tail/)
  f.v.unmount()
})

test('AppFull shows compact row numbers and marks the first visible logical line', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  const rows = Array.from({ length: 3 }, (_, index) => ({ ...row, line: index + 1, globalLine: index + 1, text: `entry-${index + 1}` }))
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: rows.length, totalLines: 3, text: '',
    log: { ...log, viewId: initial.log.viewId, requestId: initial.log.requestId, rows } })
  assert.equal(text(f.byClass('log-origin')).trim(), '1', '默认行号列不能占用文件名宽度')
  const toggle = f.byClass('log-file-names')
  await f.tap(toggle)
  assert.match(text(f.byClass('log-origin')), /#1 app\.log:1/)
  await f.tap(toggle)
  assert.equal(text(f.byClass('log-origin')).trim(), '1')
  const body = f.byClass('log-rows')
  const elements = [...nodes(body)].filter(node => node.classList?.contains('log-row'))
  const rects = { [body.__id]: [0, 100, 1000, 66] }
  elements.forEach((element, index) => { rects[element.__id] = [0, 35 + index * 60, 1000, 60] })
  f.v.setRects(JSON.stringify({ w: 1080, h: 720, rects,
    sizes: { [body.__id]: [1000, 66, 1000, 66, 0, 0, 1000, 66] },
    scrolls: { [body.__id]: [0, 65, 1000, 180] } }))
  await f.advance(16)
  assert.match(text(f.byClass('log-current-line')), /(?:当前行|Current line)\s*[:：]?\s*2\b/)
  assert.equal(f.byClass('log-current-row'), elements[1], '折行后的视觉片段仍对应原始逻辑行号')
  f.v.unmount()
})

test('AppFull source picker searches across directories and navigates by original source coordinates', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  const second = { ...source, path: 'D:/server-b/app.log.1', totalLines: 2, startLine: 4 }
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 3, text: '',
    log: { ...log, viewId: initial.log.viewId, requestId: initial.log.requestId } })
  await f.tap(f.byClass('log-sources-toggle'))
  await f.tap(f.byClass('log-add-files'))
  const pick = f.requests().find(msg => msg.t === 'fileOpen' && msg.log)
  assert.ok(pick)
  await f.reply({ t: 'linesRead', path: '', startLine: 1, count: 0, totalLines: 0, text: '',
    log: { viewId: pick.log.viewId, requestId: pick.log.requestId, sources: [second], rows: [], done: true } })
  const load = f.requests().find(msg => msg.t === 'readLines' && msg.log)
  assert.deepEqual(load.log.paths, [source.path, second.path])
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 5, text: '',
    log: { ...log, viewId: load.log.viewId, requestId: load.log.requestId, sources: [source, second] } })
  const field = f.byClass('log-search-input')
  assert.equal(f.v.inputSet(JSON.stringify({ id: field.__id, text: 'ERROR' })), 'ok')
  await settle()
  await f.tap(f.byClass('log-search-go'))
  const search = f.requests().find(msg => msg.t === 'searchInFiles' && msg.log)
  assert.deepEqual(search.log.paths, [source.path, second.path])
  await f.reply({ t: 'searchInFilesResult', results: [], scanned: 5, skipped: 0, truncated: false,
    log: { viewId: search.log.viewId, requestId: search.log.requestId, sources: [source, second],
      rows: [{ ...row, path: second.path, line: 1, globalLine: 4, text: 'remote ERROR' }], done: true } })
  assert.match(text(f.byClass('log-rows')), /remote ERROR/)
  const origin = [...nodes(f.byClass('log-rows'))].find(n => n.classList?.contains('log-origin'))
  await f.tap(origin)
  const jump = f.requests().find(msg => msg.log?.anchor)
  assert.deepEqual(jump.log.anchor, { path: second.path, line: 1 })
  const jumped = { ...row, path: second.path, line: 1, globalLine: 4, text: 'remote ERROR' }
  const windowReply = request => ({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 5, text: '',
    log: { viewId: request.log.viewId, requestId: request.log.requestId, sources: [source, second], rows: [jumped], done: true } })
  await f.reply(windowReply(jump))
  assert.ok(f.byClass('log-row-focused'))
  await f.tap(f.byClass('log-top'))
  await f.reply(windowReply(f.requests().find(msg => msg.log?.action === 'window')))
  assert.equal(Boolean(f.byClass('log-row-focused')), false, '到头不能继续使用上一次查找命中的居中锚点')
  assert.equal(f.docs.activeTab.model.getValue(), 'editable original')
  f.v.unmount()
})

test('AppFull rotation discovery stays anchored to the open log after source reordering', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  const other = { ...source, path: 'D:/server-b/other.log', startLine: 4 }
  await f.reply({ t: 'linesRead', path: source.path, startLine: 1, count: 1, totalLines: 6, text: '',
    log: { ...log, viewId: initial.log.viewId, requestId: initial.log.requestId, sources: [source, other] } })
  f.ui.logPaths = [other.path, source.path]
  await f.tap(f.byClass('log-sources-toggle'))
  await f.tap(f.byClass('log-discover'))
  const discovery = f.requests().find(msg => msg.log?.action === 'discover')
  assert.deepEqual(discovery.log.paths, [source.path], '重排后的第一来源不能替代当前日志作为轮转发现种子')
  f.v.unmount()
})

test('AppFull page navigation anchors the visible source instead of a stale group offset', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  const first = { ...source, totalLines: 500 }
  const second = { ...source, path: 'D:/server-b/app.log', totalLines: 1000, startLine: 501 }
  const rows = Array.from({ length: 500 }, (_, index) => ({ ...row, path: second.path,
    line: 80 + index, globalLine: 580 + index, text: `b-${80 + index}` }))
  await f.reply({ t: 'linesRead', path: source.path, startLine: 580, count: rows.length, totalLines: 1500, text: '',
    log: { viewId: initial.log.viewId, requestId: initial.log.requestId, sources: [first, second], rows, done: true } })
  const body = f.byClass('log-rows')
  const elements = [...nodes(body)].filter(node => node.classList?.contains('log-row'))
  const rects = { [body.__id]: [0, 100, 1000, 400] }
  elements.forEach((element, index) => { rects[element.__id] = [0, 100 + index * 22, 1000, 22] })
  f.v.setRects(JSON.stringify({ w: 1080, h: 720, rects,
    sizes: { [body.__id]: [1000, 400, 1000, 400, 0, 0, 1000, 400] },
    scrolls: { [body.__id]: [0, 0, 1000, 11000] } }))
  await f.tap(f.byClass('log-page-up'))
  const previous = f.requests().find(msg => msg.log?.action === 'window')
  assert.equal(previous?.log.anchor?.path, second.path, '前一来源追加后，翻页仍须锚定当前来源')
  assert.equal(previous.log.anchor.line, 80)
  assert.equal(previous.log.anchor.offset, -14, '跨窗口一步必须与屏内 80% 翻页同口径')
  const grown = { ...first, totalLines: 505 }
  const nextSource = { ...second, startLine: 506 }
  const nextRows = Array.from({ length: 500 }, (_, index) => {
    const globalLine = 321 + index
    return { ...row, path: globalLine <= 505 ? first.path : second.path,
      line: globalLine <= 505 ? globalLine : globalLine - 505, globalLine, text: `line-${globalLine}` }
  })
  await f.reply({ t: 'linesRead', path: source.path, startLine: 321, count: nextRows.length, totalLines: 1505, text: '',
    log: { viewId: previous.log.viewId, requestId: previous.log.requestId, sources: [grown, nextSource],
      rows: nextRows, anchorLine: 571, done: true } })
  const nextElements = [...nodes(body)].filter(node => node.classList?.contains('log-row'))
  const nextRects = { [body.__id]: [0, 100, 1000, 400] }
  nextElements.forEach((element, index) => { nextRects[element.__id] = [0, 100 + index * 22, 1000, 22] })
  f.v.setRects(JSON.stringify({ w: 1080, h: 720, rects: nextRects,
    sizes: { [body.__id]: [1000, 400, 1000, 400, 0, 0, 1000, 400] },
    scrolls: { [body.__id]: [0, 0, 1000, 11000] } }))
  f.v.take()
  await f.advance(16)
  const scrolls = f.v.take().split('\x1e').filter(op => op.includes('__scrollRequest')).map(op => JSON.parse(op.split('\x1f')[3]))
  assert.ok(scrolls.some(request => request.top === 5500), '来源增长后的 anchorLine 必须用新帧几何定位，而非旧全局行号')
  assert.equal(f.docs.activeTab.model.getValue(), 'editable original')
  f.v.unmount(); f.v.take()
  await f.advance(100)
  assert.equal(f.v.take().includes('__scrollRequest'), false, '卸载必须取消尚未执行的视口校正')
})

test('AppFull incremental tail updates provenance and removes a rotated source even when empty', async () => {
  const f = await product(), initial = f.requests().find(msg => msg.log)
  const second = { ...source, path: 'D:/server-b/app.log', totalLines: 1, startLine: 4, version: 1 }
  const first = { ...source, version: 1 }
  const oldRows = [{ ...row, line: 3, globalLine: 3, text: 'a old' },
    { ...row, path: second.path, line: 1, globalLine: 4, text: 'b unchanged' }]
  const reply = async (request, sources, rows, resetPaths = []) => f.reply({
    t: 'linesRead', path: source.path, startLine: 1, count: rows.length,
    totalLines: sources.reduce((sum, item) => sum + item.totalLines, 0), text: '',
    log: { viewId: request.log.viewId, requestId: request.log.requestId, sources, rows, resetPaths, done: true },
  })
  await reply(initial, [first, second], oldRows)
  await f.tap(f.byClass('log-follow'))
  await reply(f.requests().find(msg => msg.log?.action === 'tail'), [first, second], oldRows)
  await f.advance(1500)
  const poll = f.requests().find(msg => msg.log?.after)
  assert.ok(poll, '跟踪必须携带逐来源快照')
  await reply(poll, [{ ...first, totalLines: 4, version: 2 }, { ...second, startLine: 5 }],
    [{ ...row, line: 4, globalLine: 4, text: 'a new' }])
  await f.tap(f.byClass('log-file-names'))
  const unchanged = [...nodes(f.byClass('log-rows'))].find(node => node.classList?.contains('log-row') && text(node).includes('b unchanged'))
  assert.match(text(unchanged), /#2 app\.log:1/, '同名来源必须有可见的唯一编号')
  await f.advance(1500)
  await reply(f.requests().find(msg => msg.log?.after), [{ ...first, totalLines: 0, version: 3 }, { ...second, startLine: 1 }], [], [first.path])
  assert.doesNotMatch(text(f.byClass('log-rows')), /a old|a new/, '空轮转日志不能留下旧内容')
  assert.match(text(f.byClass('log-rows')), /b unchanged/)
  f.v.unmount()
})

test('AppFull read-only log mode blocks stale saves and routes Find to joint log search', async () => {
  const f = await product()
  f.requests()
  assert.equal(f.ui.logViewActive, true)
  await f.docs.reinterpretAs('GBK')
  f.docs.setBom(true)
  f.docs.convertEncoding('GBK')
  assert.equal(f.docs.activeTab.encoding, 'UTF-8')
  assert.equal(f.docs.activeTab.bom, false)
  assert.equal(f.docs.activeTab.dirty, false, '日志查看不得修改隐藏文档的编码或 BOM')
  assert.equal(f.requests().some(msg => msg.t === 'fileReinterpret'), false)
  f.docs.saveActive()
  f.docs.saveAsActive()
  assert.equal(f.requests().some(msg => msg.t === 'fileSave' || msg.t === 'fileSaveAs'), false)
  const before = f.ui.logSearchFocusTick
  f.ui.openFindPanel()
  f.ui.focusFindPanel()
  assert.equal(f.ui.logSearchFocusTick, before + 2)
  assert.equal(f.ui.findPanelVisible, false)
  await f.tap(f.byClass('log-exit'))
  assert.equal(f.ui.logViewActive, false)
  f.requests(); f.docs.saveActive()
  assert.ok(f.requests().some(msg => msg.t === 'fileSave'), '返回编辑器后仍保留正常保存能力')
  f.v.unmount()
})

test('AppFull autosave keeps a log-view draft off the source file', async () => {
  const f = await product()
  f.docs.activeTab.dirty = true
  f.settings.editor.autosave = { enabled: true, intervalSec: 1 }
  await settle(); f.requests()
  await f.fireInterval(1000)
  const sent = f.requests()
  assert.ok(sent.some(msg => msg.t === 'sessionSave'), '只读浏览不影响会话备份')
  assert.equal(sent.some(msg => msg.t === 'fileSave' && msg.path === source.path), false,
    '自动保存也不能用旧快照覆盖外部日志')
  f.v.unmount()
})

test('malformed log replies fail closed instead of silently becoming regular file messages', () => {
  for (const invalid of [
    { ...log, requestId: -1 },
    { ...log, rows: [{ ...row, line: 0 }] },
    { ...log, sources: [{ ...source, totalLines: -1 }] },
    { ...log, resetPaths: [null] },
    { ...log, anchorLine: 0 },
    { ...log, anchorLine: 1.5 },
    { ...log, anchorLine: '2' },
  ]) {
    assert.equal(parseHostMessage({ t: 'linesRead', path: source.path, startLine: 2,
      count: 1, totalLines: 3, text: row.text, log: invalid }), null)
  }
})
