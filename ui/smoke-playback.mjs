/** 冒烟：会议详情「总录音回放」（完整录音合并 + 原生控件回放）
 * 断言：完整录音按钮出现 / 点击合并（宿主后台线程落 recording-full.wav）/
 * 音频控件出现且时长 = 切片拼接时长 / 再点停止控件消失 / 切片段数不含合并产物 /
 * 缓存复用（再次点击秒开）。
 * 用法：node smoke-playback.mjs <wsUrl>；需便携沙箱 + 伪造 done 会议
 *（默认会议\20260913\20260913-120000，chunk-001/002.wav 各 1s 正弦波）。 */
import WebSocket from 'ws'
import fs from 'node:fs'

const wsUrl = process.argv[2]
const SESSION_DIR = process.argv[3] ?? '../target/smoke-playback/App/Data/meetings/默认会议/20260913/20260913-120000'
if (!wsUrl) { console.error('usage: node smoke-playback.mjs <wsUrl> [sessionDir]'); process.exit(2) }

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

async function waitFor(expr, timeout = 8000) {
  const t0 = Date.now()
  while (Date.now() - t0 < timeout) {
    if (await evaljs(expr)) return true
    await sleep(150)
  }
  return false
}

async function realClick(sel, selText = null) {
  const box = await evaljs(`(() => {
    const els = [...document.querySelectorAll('${sel}')]
    const want = ${JSON.stringify(selText)}
    const el = want !== null ? els.find(e => e.textContent.trim() === want) : els[0]
    if (!el) return null
    el.scrollIntoView({ block: 'nearest' })
    const r = el.getBoundingClientRect()
    return { x: r.x + r.width / 2, y: r.y + Math.min(r.height / 2, 100) }
  })()`)
  if (!box) throw new Error(`not found: ${sel} ${selText ?? ''}`)
  await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x, y: box.y })
  await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: box.x, y: box.y, button: 'left', clickCount: 1 })
  await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: box.x, y: box.y, button: 'left', clickCount: 1 })
  await sleep(150)
}

const results = []
function check(name, ok, detail = '') { results.push({ name, ok, detail }); console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ' | ' + detail : ''}`) }

// ---- 进入会议模式（工具菜单 → 会议纪要…） ----
if (!(await waitFor(`document.querySelector('.menubar .menu-title') !== null`))) throw new Error('menubar missing')
await realClick('.menubar .menu-title', '工具')
if (!(await waitFor(`[...document.querySelectorAll('.menu-item .mi-label')].some(e => e.textContent.includes('会议纪要'))`, 2500))) {
  await realClick('.menubar .menu-title', '工具') // 菜单偶发首点不展开（已知），重试
  await waitFor(`[...document.querySelectorAll('.menu-item .mi-label')].some(e => e.textContent.includes('会议纪要'))`, 2500)
}
await realClick('.menu-item', '会议纪要…')
if (!(await waitFor(`document.querySelector('.meeting-home') !== null`))) throw new Error('meeting home missing')
check('进入会议模式', true)

// ---- 打开伪造的已结束会议 ----
if (!(await waitFor(`[...document.querySelectorAll('.mh-name')].some(e => e.textContent.includes('回放冒烟会议'))`))) throw new Error('fixture meeting not listed')
await realClick('.mh-row .btn.primary', '查看')
if (!(await waitFor(`document.querySelectorAll('.ts-seg').length >= 2`, 8000))) throw new Error('transcript segments missing')
check('打开会议详情（转写段渲染）', true)

// ---- 完整录音按钮出现（有切片 + 已结束） ----
const btnText = await evaljs(`document.querySelector('.ts-full-btn')?.textContent.trim() ?? null`)
check('完整录音回放按钮出现', btnText !== null && btnText.includes('完整录音回放'), btnText ?? 'missing')

// ---- 点击 → 宿主合并 → 音频控件出现 ----
await realClick('.ts-full-btn')
if (!(await waitFor(`document.querySelector('.ts-full-audio') !== null`, 15000))) {
  const err = await evaljs(`document.querySelector('.mm-error')?.textContent ?? ''`)
  throw new Error('audio element missing after merge click; lastError=' + err)
}
check('合并完成后音频控件出现', true)

// ---- 时长 = 两片拼接（2.0s）；源地址走 meeting-audio 回放通道 ----
let dur = null
for (let i = 0; i < 30; i++) {
  dur = await evaljs(`(() => { const a = document.querySelector('.ts-full-audio'); return a ? a.duration : null })()`)
  if (typeof dur === 'number' && Number.isFinite(dur)) break
  await sleep(200)
}
check('音频时长 = 切片拼接 2s', typeof dur === 'number' && Math.abs(dur - 2) < 0.05, String(dur))
const src = await evaljs(`document.querySelector('.ts-full-audio')?.src ?? ''`)
check('音源走 meeting-audio 通道', src.includes('meeting-audio/recording-full.wav'), src)

// ---- 宿主磁盘：合并产物落会话目录，大小 = 44 + 32000×2 ----
const merged = `${SESSION_DIR}/recording-full.wav`
const okDisk = fs.existsSync(merged) && fs.statSync(merged).size === 44 + 64000
check('合并产物落盘且大小正确', okDisk, fs.existsSync(merged) ? `${fs.statSync(merged).size}B` : 'missing')

// ---- 切片账目不含合并产物（状态栏「录音 2 段」） ----
const chunksText = await evaljs(`document.querySelector('.mm-status')?.textContent ?? ''`)
check('切片账目不受合并产物污染', chunksText.includes('2'), chunksText.trim().slice(0, 60))

// ---- 再点停止：控件消失 ----
await realClick('.ts-full-btn')
await sleep(300)
const gone = await evaljs(`document.querySelector('.ts-full-audio') === null`)
check('停止回放后控件消失', gone)

// ---- 缓存复用：再次点击秒开（不重合并） ----
await realClick('.ts-full-btn')
const cached = await waitFor(`document.querySelector('.ts-full-audio') !== null`, 3000)
check('缓存复用再次回放', cached)
await realClick('.ts-full-btn') // 收尾停掉

const failed = results.filter((r) => !r.ok)
console.log(failed.length === 0 ? 'ALL PASS' : `${failed.length} FAILED`)
process.exit(failed.length === 0 ? 0 : 1)
