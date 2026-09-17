/** 冒烟：双击启动文件的标签定位（会话恢复抢焦回归，documents.ts pendingFocusPath 仲裁）
 * 背景：file 关联双击启动 = 新进程 + 会话恢复（restoreFromSession 逐标签 await）+
 * 启动文件 fileOpened 并发；旧实现恢复收尾无条件回填快照 active 索引，把
 * openFromHost 刚激活的启动文件标签抢回旧焦点——表现为「双击打开了文件但
 * 标签没有定位过去」（多标签会话恢复慢时必现）。修复后恢复收尾经
 * sessionFocus.resolveRestoredActiveIndex 仲裁：启动窗口内显式打开路径优先。
 * 前置：便携沙箱 Data\session.json 预置 5 标签（active=4），以文件参数启动 exe。
 * 断言：
 *  1. 桥活性（recentFiles 往返）；
 *  2. 标签列渲染完成（≥5）后，活动标签 = 启动文件名（旧实现 = s5.txt， FAIL 即复现）；
 *  3. 启动文件名在标签列恰出现一次（无重复开标签）。
 * 用法：node smoke-startup-focus.mjs <wsUrl> <expectedName>
 * （expectedName = 启动文件 basename，如 s2.txt［在会话中］/ d-click.txt［不在会话中］） */
import WebSocket from 'ws'

const wsUrl = process.argv[2]
const expected = process.argv[3]
if (!wsUrl || !expected) { console.error('usage: node smoke-startup-focus.mjs <wsUrl> <expectedName>'); process.exit(2) }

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

// 桥消息捕获（启动回包先于挂载到达捕不到——桥活性用 recentFiles 往返自证）
await evaljs(`(() => {
  window.__focusSmoke = { log: [] }
  window.chrome.webview.addEventListener('message', (e) => {
    const t = e.data && e.data.t
    if (t) window.__focusSmoke.log.push({ t })
  })
  return true
})()`)
const sendBridge = (obj) => evaljs(`window.chrome.webview.postMessage(${JSON.stringify(obj)}), true`)

// 等标签列渲染完成（会话恢复 + 启动文件全部入列；轮询至计数稳定）
let tabNames = []
const t0 = Date.now()
while (Date.now() - t0 < 30000) {
  tabNames = await evaljs(`[...document.querySelectorAll('.tab .tab-name')].map(e => e.textContent)`)
  if (tabNames.length >= 5) {
    await sleep(800)
    const again = await evaljs(`[...document.querySelectorAll('.tab .tab-name')].map(e => e.textContent)`)
    if (again.length === tabNames.length) { tabNames = again; break }
    tabNames = again
  }
  await sleep(300)
}
const activeName = await evaljs(`(document.querySelector('.tab.active .tab-name') ?? {}).textContent ?? null`)
console.log(`tabs=${JSON.stringify(tabNames)} active=${JSON.stringify(activeName)} expected=${JSON.stringify(expected)}`)

// --- 1. 桥活性 ---
await sendBridge({ t: 'recentFiles' })
await sleep(500)
ok('桥活性（recentFiles 往返）', await evaljs(`window.__focusSmoke.log.some(m => m.t === 'recentFiles')`))

// --- 2. 活动标签 = 启动文件 ---
ok('活动标签定位到启动文件', activeName === expected, `active=${activeName}`)

// --- 3. 启动文件无重复标签 ---
const dupCount = tabNames.filter((n) => n === expected).length
ok('启动文件标签恰一个（无重复打开）', dupCount === 1, `count=${dupCount}`)

console.log(`RESULT pass=${pass} fail=${fail}`)
ws.close()
process.exit(fail > 0 ? 1 : 0)
