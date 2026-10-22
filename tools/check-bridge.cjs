// 桥通道预检（R1）：在 Node V8 里跑 app-bundle + 真实 ui/src/bridge/client.ts，
// 验证 chrome.webview shim 的收/发语义与真实桥客户端零改动兼容。
//
// 与 check-ui.cjs 的分工：check-ui 验组件渲染；check-bridge 验消息通道。
// 两者都在 Node（有真 document 模拟需求时用轻度桩），但桥语义只依赖
// window.chrome.webview 与微任务，无 DOM 依赖。
//
// 运行：node tools/check-bridge.cjs

const path = require('path')

const failures = []
const ok = (name, cond, detail) => {
  if (cond) console.log(`  PASS  ${name}`)
  else {
    console.log(`  FAIL  ${name}${detail ? ' — ' + detail : ''}`)
    failures.push(name)
  }
}

// —— 1) 装载 app bundle（自带 host-shims：会装 chrome.webview）——
const bundlePath = path.join(__dirname, '..', 'app-bundle.cjs')
const src = require('fs').readFileSync(bundlePath, 'utf8')

// Node 环境没有 window/document；host-shims 会建 window=globalThis。
// 先造最小 document 桩（Vue runtime-dom 在部分路径上探测 document）。
globalThis.document = globalThis.document || {
  createElement: () => ({ style: {}, setAttribute() {}, appendChild() {} }),
  createTextNode: () => ({}),
  addEventListener() {},
  removeEventListener() {},
}

// CJS 装载（bundle 是 CJS 产物）
const mod = { exports: {} }
try {
  new Function('module', 'exports', 'require', src)(mod, mod.exports, require)
} catch (e) {
  console.log('  FAIL  app-bundle 装载抛错: ' + (e && e.stack ? e.stack : e))
  process.exit(1)
}

console.log('== 桥通道预检 ==')

// —— 2) shim 存在性 ——
ok('window.chrome.webview 存在', !!(globalThis.window && globalThis.window.chrome && globalThis.window.chrome.webview))
ok('postMessage 是函数', typeof globalThis.chrome?.webview?.postMessage === 'function')
ok('addEventListener 是函数', typeof globalThis.chrome?.webview?.addEventListener === 'function')
ok('出站队列已建', Array.isArray(globalThis.__vlineOut))
ok('入站监听器表已建', Array.isArray(globalThis.__vlineInHandlers))

// —— 3) postMessage 只收对象（血训：字符串载荷会被再编码）——
globalThis.__vlineOut.length = 0
globalThis.chrome.webview.postMessage({ t: 'ready' })
globalThis.chrome.webview.postMessage({ t: 'fileOpen', path: 'C:\\a.txt' })
globalThis.chrome.webview.postMessage('not-an-object') // 应被丢弃
globalThis.chrome.webview.postMessage(null) // 应被丢弃
ok('postMessage 入队 2 条（对象）', globalThis.__vlineOut.length === 2, 'len=' + globalThis.__vlineOut.length)
ok('入队保序', globalThis.__vlineOut[0]?.t === 'ready' && globalThis.__vlineOut[1]?.t === 'fileOpen')
ok('字符串载荷被丢弃', !globalThis.__vlineOut.some((m) => typeof m !== 'object'))

// —— 4) 入站派发 ——
const seen = []
globalThis.chrome.webview.addEventListener('message', (ev) => seen.push(ev.data))
// 重复注册应各自收到（Set 语义由 client.ts 侧负责去重，shim 保真转发）
globalThis.__vlineOut.length = 0

// 模拟宿主派发：直接调 shim 登记的回调
const dispatch = (obj) => {
  for (const fn of globalThis.__vlineInHandlers) fn({ data: obj })
}
dispatch({ t: 'init', ok: true })
dispatch({ t: 'fileOpened', path: 'C:\\a.txt', text: 'hi' })
ok('入站派发 2 条', seen.length === 2, 'len=' + seen.length)
ok('ev.data 是已解析对象', seen[0] && typeof seen[0] === 'object' && seen[0].t === 'init')
ok('载荷字段完整', seen[1]?.path === 'C:\\a.txt' && seen[1]?.text === 'hi')

// —— 5) removeEventListener ——
const solo = []
const fn = (ev) => solo.push(ev.data)
globalThis.chrome.webview.addEventListener('message', fn)
dispatch({ t: 'ping' })
globalThis.chrome.webview.removeEventListener('message', fn)
dispatch({ t: 'pong' })
ok('退订生效（只收 1 条）', solo.length === 1, 'len=' + solo.length)

// —— 6) VLINE 桥面导出 ——
const V = globalThis.VLINE
ok('VLINE 全局存在', !!V)
ok('VLINE.pushHost 存在', typeof V?.pushHost === 'function')
ok('VLINE.takeOutbound 存在', typeof V?.takeOutbound === 'function')

console.log(failures.length === 0 ? '\n桥通道预检 PASS' : `\n桥通道预检 FAIL (${failures.length})`)
process.exit(failures.length === 0 ? 0 : 1)
