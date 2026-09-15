/** 冒烟：文件拖放接管（filedrop.ts）
 * 背景：窗口此前不拦截拖放，WebView2 默认把拖入文件当导航——不可渲染的文档类型
 * （docx 等）会新打开浏览器窗口。修复后：OS 文件拖放被捕获期拦截，文件经既有
 * fileOpen 桥命令打开，未知扩展名 plaintext 兜底（txt 模式）。
 * 断言：
 *  1. 桥活性（recentFiles 往返）；
 *  2. 合成 dragover（types 含 Files）被 preventDefault（拦截已生效）；
 *  3. 合成 drop（Files，含 .docx File）被 preventDefault 且 location 未导航
 *     （File.path 为 WebView2 真实 OS 拖放才注入的扩展，合成事件无 path →
 *      不产生 fileOpen，只验证默认行为被抑制）；
 *  4. 应用内 DnD（types=text/plain，无 Files）不被拦截（Monaco 选区拖放不受影响）；
 *  5. 真实链路：桥 fileOpen 一个二进制 .docx → fileOpened 回包到达且标签出现
 *     （不支持的文档类型按 txt 模式打开，不外抛系统/浏览器）。
 * 用法：node smoke-filedrop.mjs <wsUrl> <sandboxDir>
 * （sandboxDir = 便携沙箱根，脚本自造 ws\sample.docx 伪二进制文档） */
import WebSocket from 'ws'
import fs from 'node:fs'
import path from 'node:path'

const wsUrl = process.argv[2]
const sandbox = process.argv[3]
if (!wsUrl || !sandbox) { console.error('usage: node smoke-filedrop.mjs <wsUrl> <sandboxDir>'); process.exit(2) }

// 伪 docx：ZIP 头 + 含 NUL 的二进制体（天然不支持的文档类型样本）
const wsDir = path.join(sandbox, 'ws')
fs.mkdirSync(wsDir, { recursive: true })
const docxPath = path.join(wsDir, 'sample.docx')
fs.writeFileSync(docxPath, Buffer.concat([Buffer.from('PK\x03\x04'), Buffer.alloc(256, 7), Buffer.from([0, 1, 0, 2])]))
const docxPosix = docxPath.replaceAll('\\', '/')

const ws = new WebSocket(wsUrl, { maxPayload: 64 * 1024 * 1024 })
await new Promise((res, rej) => { ws.on('open', res); ws.on('error', rej) })

let seqId = 0
const pending = new Map()
ws.on('message', (raw) => {
  const msg = JSON.parse(raw)
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id) }
})
function send(method, params = {}) {
  const id = ++seqId
  return new Promise((res) => { pending.set(id, res); ws.send(JSON.stringify({ id, method, params })) })
}
async function evaljs(expr) {
  const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true })
  if (r.result?.exceptionDetails) throw new Error('eval fail: ' + JSON.stringify(r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails))
  return r.result?.result?.value
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

let pass = 0, fail = 0
function ok(name, cond, extra = '') {
  if (cond) { pass++; console.log(`PASS ${name}`) }
  else { fail++; console.log(`FAIL ${name} ${extra}`) }
}

// 桥消息捕获
await evaljs(`(() => {
  window.__dropSmoke = { log: [] }
  window.chrome.webview.addEventListener('message', (e) => {
    const t = e.data && e.data.t
    if (t) window.__dropSmoke.log.push({ t, data: e.data })
  })
  return true
})()`)
const sendBridge = (obj) => evaljs(`window.chrome.webview.postMessage(${JSON.stringify(obj)}), true`)
const waitMsg = async (t, timeout = 15000) => {
  const t0 = Date.now()
  while (Date.now() - t0 < timeout) {
    const hit = await evaljs(`(window.__dropSmoke.log.find(m => m.t === ${JSON.stringify(t)}) ?? null)`)
    if (hit) return hit
    await sleep(100)
  }
  return null
}

// --- 1. 桥活性 ---
await sendBridge({ t: 'recentFiles' })
ok('桥活性（recentFiles 往返）', (await waitMsg('recentFiles')) !== null)

// --- 2. dragover（Files）被拦截 ---
const dragOverPrevented = await evaljs(`(() => {
  const dt = new DataTransfer()
  dt.items.add(new File(['x'], 'a.txt'))
  const e = new DragEvent('dragover', { dataTransfer: dt, cancelable: true, bubbles: true })
  window.dispatchEvent(e)
  return { types: Array.from(dt.types), prevented: e.defaultPrevented }
})()`)
ok('dragover 载荷识别为 Files', dragOverPrevented.types.includes('Files'), JSON.stringify(dragOverPrevented))
ok('dragover（Files）被 preventDefault', dragOverPrevented.prevented === true)

// --- 3. drop（Files + .docx）被拦截且不导航；合成 File 无 path → 不发 fileOpen ---
await evaljs(`window.__dropSmoke.log.length = 0, true`)
const dropRes = await evaljs(`(() => {
  const dt = new DataTransfer()
  dt.items.add(new File([new Uint8Array([0x50, 0x4b, 3, 4])], 'sample.docx'))
  const e = new DragEvent('drop', { dataTransfer: dt, cancelable: true, bubbles: true })
  window.dispatchEvent(e)
  return { prevented: e.defaultPrevented, href: location.href }
})()`)
ok('drop（Files）被 preventDefault', dropRes.prevented === true)
ok('drop 后未发生导航', dropRes.href.startsWith('https://app.local/'), dropRes.href)
await sleep(300)
const spuriousOpen = await evaljs(`window.__dropSmoke.log.filter(m => m.t === 'fileOpened').length`)
ok('无 path 的合成 File 不触发 fileOpen（静默跳过而非外抛）', spuriousOpen === 0)

// --- 4. 应用内 DnD（text/plain，非文件）不被拦截 ---
const textDrag = await evaljs(`(() => {
  const dt = new DataTransfer()
  dt.setData('text/plain', 'hello')
  const over = new DragEvent('dragover', { dataTransfer: dt, cancelable: true, bubbles: true })
  window.dispatchEvent(over)
  const drop = new DragEvent('drop', { dataTransfer: dt, cancelable: true, bubbles: true })
  window.dispatchEvent(drop)
  return { types: Array.from(dt.types), overPrevented: over.defaultPrevented, dropPrevented: drop.defaultPrevented }
})()`)
ok('text/plain 拖拽不含 Files 类型', !textDrag.types.includes('Files'), JSON.stringify(textDrag.types))
ok('应用内 DnD（text/plain）不被拦截', textDrag.overPrevented === false && textDrag.dropPrevented === false)

// --- 5. 真实链路：fileOpen 二进制 .docx → fileOpened 回包 + 标签出现（txt 模式） ---
await evaljs(`window.__dropSmoke.log.length = 0, true`)
await sendBridge({ t: 'fileOpen', path: docxPosix })
const opened = await waitMsg('fileOpened')
ok('fileOpen(.docx) 回 fileOpened（按文本打开未报错）', opened !== null, JSON.stringify((await evaljs(`window.__dropSmoke.log.map(m => m.t)`))))
ok('fileOpened 路径对账', opened?.data?.path?.replaceAll('\\\\', '/') === docxPosix, JSON.stringify(opened?.data?.path))
await sleep(500)
const tabVisible = await evaljs(`document.body.textContent.includes('sample.docx')`)
ok('标签栏出现 sample.docx', tabVisible === true)
const ioErr = await evaljs(`window.__dropSmoke.log.filter(m => m.t === 'fileIoError').length`)
ok('无 fileIoError', ioErr === 0)

console.log(`\n== filedrop smoke: ${pass} pass, ${fail} fail ==`)
ws.close()
process.exit(fail > 0 ? 1 : 0)
