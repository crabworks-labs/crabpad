/** 冒烟：编辑器域命令后台化（前后端职责边界体检整改）
 * 断言：
 *  1. searchInFiles 重扫描期间 UI 线程不被占住——扫描进行中发 recentFiles，
 *     其回包必须先于 searchInFilesResult 到达（旧同步实现下顺序相反）；
 *  2. searchInFilesResult 正常到达且 hits/scanned > 0（后台线程结果正确）；
 *  3. replaceInFiles 后台执行：回包 files/replacements 正确 + 磁盘内容已改 + .bak 留底；
 *  4. fileOpen（桥直达）→ fileOpened 回包；pluginList/workspaceList 回包正常。
 * 用法：node smoke-bg-commands.mjs <wsUrl> <sandboxDir>
 * （sandboxDir = 便携沙箱根，内含 ws\ 工作区：a.txt + sub\b.txt 各含 hello） */
import WebSocket from 'ws'
import fs from 'node:fs'
import path from 'node:path'

const wsUrl = process.argv[2]
const sandbox = process.argv[3]
if (!wsUrl || !sandbox) { console.error('usage: node smoke-bg-commands.mjs <wsUrl> <sandboxDir>'); process.exit(2) }
const wsRoot = path.join(sandbox, 'ws').replaceAll('\\', '/')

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

// 桥消息捕获：挂 webview message 监听，按 t 记录到达顺序
await evaljs(`(() => {
  window.__bgSmoke = { log: [] }
  window.chrome.webview.addEventListener('message', (e) => {
    const t = e.data && e.data.t
    if (t) window.__bgSmoke.log.push({ t, at: performance.now(), data: e.data })
  })
  return true
})()`)
const sendBridge = (obj) => evaljs(`window.chrome.webview.postMessage(${JSON.stringify(obj)}), true`)
const waitMsg = async (t, timeout = 30000) => {
  const t0 = Date.now()
  while (Date.now() - t0 < timeout) {
    const hit = await evaljs(`(window.__bgSmoke.log.find(m => m.t === ${JSON.stringify(t)}) ?? null)`)
    if (hit) return hit
    await sleep(100)
  }
  return null
}
const orderOf = async (t) => evaljs(`window.__bgSmoke.log.findIndex(m => m.t === ${JSON.stringify(t)})`)

// 等前端就绪：桥活性用 recentFiles 往返自证（init 回包先于监听挂载，捕不到）
await sendBridge({ t: 'recentFiles' })
ok('桥活性（recentFiles 往返）', (await waitMsg('recentFiles', 15000)) !== null)

// --- 1+2. searchInFiles 大扫描期间 UI 线程保持响应 ---
// 扫描根 = 仓库自身（数万文件），罕见词零命中（不触命中截断、扫满全程）；
// 词形拼接构造防本脚本自身被扫中；开扫描后立刻发 recentFiles 探测：
// 旧同步实现下它排在扫描完成后才回
const repoRoot = 'D:/cache/code_agent/workspace/te'
const needle = 'zzq' + 'nomatch' + 'zzq'
await sendBridge({ t: 'searchInFiles', root: repoRoot, pattern: needle, caseSensitive: false, wholeWord: false, filters: [] })
await sleep(30) // 确保 searchInFiles 已先行入站（在 UI 线程/锁上排队）
await sendBridge({ t: 'recentFiles' })
const recentIdxP = waitMsg('recentFiles', 30000)
const sifHit = await waitMsg('searchInFilesResult', 120000)
ok('searchInFilesResult 到达', sifHit !== null)
ok('searchInFiles 零命中（罕见词）', !!sifHit && (sifHit.data.results?.length ?? -1) === 0,
  `results=${sifHit?.data?.results?.length}`)
ok('searchInFiles 全程扫描计数', !!sifHit && (sifHit.data.scanned ?? 0) > 1000,
  `scanned=${sifHit?.data?.scanned}`)
const recentHit = await recentIdxP
ok('recentFiles 回包到达', recentHit !== null)
const [ri, si] = [await orderOf('recentFiles'), await orderOf('searchInFilesResult')]
ok('扫描期间 recentFiles 先回（UI 线程未阻塞）', ri >= 0 && si >= 0 && ri < si, `recent=${ri} search=${si}`)

// --- 3. replaceInFiles 后台执行 + 落盘 + .bak 留底 ---
await sendBridge({ t: 'replaceInFiles', root: wsRoot, pattern: 'hello', replacement: 'HELLO', caseSensitive: false, wholeWord: false, filters: [] })
const rifHit = await waitMsg('replaceInFilesResult', 60000)
ok('replaceInFilesResult 到达', rifHit !== null)
ok('replaceInFiles 计数正确', !!rifHit && rifHit.data.files === 2 && rifHit.data.replacements === 2,
  JSON.stringify(rifHit?.data ?? null))
const aTxt = fs.readFileSync(path.join(wsRoot, 'a.txt'), 'utf8')
const bTxt = fs.readFileSync(path.join(wsRoot, 'sub', 'b.txt'), 'utf8')
ok('磁盘内容已替换', aTxt.includes('HELLO') && bTxt.includes('HELLO'))
ok('替换前 .bak 留底', fs.existsSync(path.join(sandbox, 'Data', 'backup')) &&
  fs.readdirSync(path.join(sandbox, 'Data', 'backup')).length >= 2,
  (() => { try { return fs.readdirSync(path.join(sandbox, 'Data', 'backup')).join(',') } catch { return 'no dir' } })())

// --- 4. fileOpen / pluginList / workspaceList 回包 ---
await sendBridge({ t: 'fileOpen', path: path.join(wsRoot, 'a.txt').replaceAll('\\', '/') })
const foHit = await waitMsg('fileOpened', 15000)
ok('fileOpened 回包（后台读盘）', !!foHit && foHit.data.text.includes('HELLO'))
await sendBridge({ t: 'pluginList' })
const plHit = await waitMsg('pluginListResult', 15000)
ok('pluginListResult ≥9 系统插件', !!plHit && (plHit.data.plugins?.length ?? 0) >= 9,
  `plugins=${plHit?.data?.plugins?.length}`)
await sendBridge({ t: 'workspaceList', path: wsRoot })
const wlHit = await waitMsg('workspaceEntries', 15000)
ok('workspaceEntries 回包', !!wlHit && (wlHit.data.entries?.length ?? 0) >= 2,
  `entries=${wlHit?.data?.entries?.length}`)

console.log(`\n== ${pass} PASS / ${fail} FAIL ==`)
ws.close()
process.exit(fail > 0 ? 1 : 0)
