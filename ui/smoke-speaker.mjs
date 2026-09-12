/** 冒烟：转写段说话人编辑重设计（CDP 真实输入事件驱动，零前台抢占）
 * 断言：布局修复（说话人输入框高度正常）/ 选人候选下拉（参会人 + 转写说话人）/
 * 输入过滤 / 点选回填 / Escape 收起 / 取消不留草稿。
 * 用法：node smoke-speaker.mjs <wsUrl> [shotPath]；需便携沙箱 + 伪造 done 会议
 *（参会人 王建国/李红，转写段 seq1 speaker 空、seq2 王建国、seq3 赵六）。 */
import WebSocket from 'ws'
import fs from 'node:fs'

const wsUrl = process.argv[2]
const SHOT = process.argv[3] ?? 'edit-open.png'
if (!wsUrl) { console.error('usage: node smoke-speaker.mjs <wsUrl> [shotPath]'); process.exit(2) }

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

/** 真实鼠标事件（走 CDP Input 域，可触发 CSS :hover 与原生 focus） */
async function realClick(sel, selText = null) {
  const box = await evaljs(`(() => {
    const els = [...document.querySelectorAll('${sel}')]
    const want = ${JSON.stringify(selText)}
    const el = want !== null ? els.find(e => e.textContent.trim() === want) : els[0]
    if (!el) return null
    el.scrollIntoView({ block: 'nearest' })
    const r = el.getBoundingClientRect()
    return { x: r.x + r.width / 2, y: r.y + Math.min(r.height / 2, 100), w: r.width, h: r.height }
  })()`)
  if (!box) throw new Error(`not found: ${sel} ${selText ?? ''}`)
  await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x, y: box.y })
  await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: box.x, y: box.y, button: 'left', clickCount: 1 })
  await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: box.x, y: box.y, button: 'left', clickCount: 1 })
  await sleep(150)
  return box
}

const results = []
function check(name, ok, detail = '') { results.push({ name, ok, detail }); console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ' | ' + detail : ''}`) }

// ---- 进入会议模式（工具菜单 → 会议纪要…；MenuBar 是 mousedown 展开） ----
if (!(await waitFor(`document.querySelector('.menubar .menu-title') !== null`))) throw new Error('menubar missing')
await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 10, y: 10 })
await realClick('.menubar .menu-title', '工具')
if (!(await waitFor(`[...document.querySelectorAll('.menu-item .mi-label')].some(e => e.textContent.includes('会议纪要'))`, 2500))) {
  await realClick('.menubar .menu-title', '工具') // 菜单偶发首点不展开（已知），重试
  await waitFor(`[...document.querySelectorAll('.menu-item .mi-label')].some(e => e.textContent.includes('会议纪要'))`, 2500)
}
await realClick('.menu-item', '会议纪要…')
if (!(await waitFor(`document.querySelector('.meeting-home') !== null`))) throw new Error('meeting home missing')
check('进入会议模式（home 列表出现）', true)

// ---- 打开伪造的已结束会议 ----
if (!(await waitFor(`[...document.querySelectorAll('.mh-name')].some(e => e.textContent.includes('冒烟会议'))`))) throw new Error('fixture meeting not listed')
await realClick('.mh-row .btn.primary', '查看')
if (!(await waitFor(`document.querySelectorAll('.ts-seg').length >= 3`, 8000))) throw new Error('transcript segments missing')
const segCount = await evaljs(`document.querySelectorAll('.ts-seg').length`)
check('打开会议，转写 3 段渲染', segCount === 3, `count=${segCount}`)

// ---- hover 第 1 段出操作钮，点编辑 ----
const segBox = await evaljs(`(() => { const el = document.querySelectorAll('.ts-seg')[0]; const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + Math.min(r.height / 2, 30) } })()`)
await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: segBox.x, y: segBox.y })
await sleep(120)
await realClick('.ts-seg .ts-btn', '编辑')
if (!(await waitFor(`document.querySelector('.ts-edit') !== null`))) throw new Error('edit block missing')
check('点「编辑」进入草稿态', true)

// ---- 布局修复断言：说话人输入框高度正常（旧 bug：column flex-basis 撑成 180px 高） ----
const speakerBox = await evaljs(`(() => { const r = document.querySelector('.ts-edit-speaker').getBoundingClientRect(); return { h: r.height, w: r.width } })()`)
check('说话人输入框高度正常（<40px，旧 bug 180px 高）', speakerBox.h > 18 && speakerBox.h < 40, JSON.stringify(speakerBox))

// ---- 自动聚焦 + 候选菜单自动展开 ----
const focusInfo = await evaljs(`document.activeElement && document.activeElement.classList.contains('ts-edit-speaker')`)
check('编辑态说话人输入框自动聚焦', focusInfo === true)
const menuInfo = await evaljs(`(() => {
  const items = [...document.querySelectorAll('.ts-combo-item')]
  return items.map(i => ({
    name: i.querySelector('.ts-combo-name')?.textContent ?? '',
    sub: i.querySelector('.ts-combo-sub')?.textContent ?? '',
  }))
})()`)
const names = menuInfo.map((i) => i.name)
check('候选菜单自动展开且含全部候选（参会人优先）', JSON.stringify(names) === JSON.stringify(['王建国', '李红', '赵六']), JSON.stringify(menuInfo))
check('参会人副行显示单位·职务', menuInfo[0]?.sub === '市府办 · 主任', menuInfo[0]?.sub)
check('非参会人副行显示「转写中出现」', menuInfo[2]?.sub === '转写中出现', menuInfo[2]?.sub)

// ---- 点选回填（按姓名 span 匹配，整块 textContent 含副行） ----
const liBox = await evaljs(`(() => {
  const el = [...document.querySelectorAll('.ts-combo-item')].find(i => i.querySelector('.ts-combo-name')?.textContent === '李红')
  if (!el) return null
  const r = el.getBoundingClientRect()
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 }
})()`)
if (!liBox) throw new Error('candidate 李红 not found')
await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: liBox.x, y: liBox.y })
await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: liBox.x, y: liBox.y, button: 'left', clickCount: 1 })
await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: liBox.x, y: liBox.y, button: 'left', clickCount: 1 })
await sleep(150)
const picked = await evaljs(`document.querySelector('.ts-edit-speaker')?.value`)
const menuClosed = await evaljs(`document.querySelector('.ts-combo-menu') === null`)
check('点选「李红」回填输入框', picked === '李红', `value=${picked}`)
check('点选后菜单收起', menuClosed === true)

// ---- 输入过滤 ----
await realClick('.ts-edit-speaker') // 重新聚焦 → 菜单展开
await evaljs(`(() => { const i = document.querySelector('.ts-edit-speaker'); i.focus(); i.value = '王'; i.dispatchEvent(new Event('input')) })()`)
await sleep(150)
const filtered = await evaljs(`[...document.querySelectorAll('.ts-combo-item .ts-combo-name')].map(e => e.textContent)`)
check('输入「王」过滤到仅王建国', JSON.stringify(filtered) === JSON.stringify(['王建国']), JSON.stringify(filtered))

// ---- Escape 收起 ----
await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 })
await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 })
await sleep(120)
const escClosed = await evaljs(`document.querySelector('.ts-combo-menu') === null`)
check('Escape 收起候选菜单', escClosed === true)

// ---- 截图留档（重开菜单 + hover 第 2 段） ----
await evaljs(`document.querySelector('.ts-edit-speaker').focus()`)
await sleep(150)
const shot = await send('Page.captureScreenshot', { format: 'png' })
fs.writeFileSync(SHOT, Buffer.from(shot.result.data, 'base64'))
check('截图落盘', fs.existsSync(SHOT), SHOT)

// ---- 取消不留草稿 ----
await realClick('.ts-edit .ts-btn', '取消')
const after = await evaljs(`(() => ({
  editGone: document.querySelector('.ts-edit') === null,
  speaker1: document.querySelectorAll('.ts-seg')[0].querySelector('.ts-speaker')?.textContent ?? '',
}))()`)
check('取消后草稿态消失', after.editGone === true)
check('取消后原说话人（?）不变', after.speaker1 === '?', after.speaker1)

const failed = results.filter((r) => !r.ok)
console.log(`\n== ${results.length - failed.length}/${results.length} passed ==`)
ws.close()
process.exit(failed.length > 0 ? 1 : 0)
