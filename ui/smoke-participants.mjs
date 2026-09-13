/** 冒烟：参会人组件重设计（CDP 真实事件驱动，零前台抢占）
 * 断言：独立参会人管理弹窗（分单位分组/搜索/组内快捷新增/行内编辑/删除）+
 * 新建会议「添加」弹窗化（档案库分单位点选 + 新建入库一步完成 + chips 回填）。
 * 用法：node smoke-participants.mjs <wsUrl> [shotPath]；需便携沙箱（Data\portable.marker）。 */
import WebSocket from 'ws'

const wsUrl = process.argv[2]
const SHOT = process.argv[3] ?? 'participants.png'
if (!wsUrl) { console.error('usage: node smoke-participants.mjs <wsUrl> [shotPath]'); process.exit(2) }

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

async function waitFor(expr, timeout = 8000, label = expr) {
  const t0 = Date.now()
  while (Date.now() - t0 < timeout) {
    if (await evaljs(expr)) return true
    await sleep(200)
  }
  throw new Error('waitFor timeout: ' + label)
}

let passed = 0
function ok(cond, label) {
  if (!cond) throw new Error('ASSERT FAIL: ' + label)
  passed += 1
  console.log('  ok', passed, '-', label)
}

/** 设 input 值并派发 input 事件（Vue v-model 生效） */
function setInput(selector, value) {
  return `(async () => {
  const el = document.querySelector(${JSON.stringify(selector)})
  el.value = ${JSON.stringify(value)}
  el.dispatchEvent(new Event('input', { bubbles: true }))
  return true
})()`
}

/* ---- 前置：进入会议模式 + pinia 桥 ---- */
await waitFor(`!!document.body`, 8000, 'app ready')
await evaljs(`(async () => {
  const app = document.querySelector('#app')?.__vue_app__ ?? document.body.firstElementChild?.__vue_app__
  if (!app) return false
  const pinia = app.config.globalProperties.$pinia
  window.__pinia = pinia
  window.__ui = pinia._s.get('ui')
  window.__m = pinia._s.get('meeting')
  window.__cfg = pinia._s.get('meetingConfig')
  return true
})()`)
await waitFor(`window.__ui && window.__m && window.__cfg`, 6000, 'pinia store bridge')
await evaljs(`window.__ui.openMeetingMode() || true`)
await waitFor(`!!document.querySelector('.meeting-home')`, 8000, 'meeting home visible')
await waitFor(`window.__cfg.loaded === true`, 6000, 'profiles loaded from SQLite')
ok(true, '进入会议模式（列表页可见，档案库已对账）')

// 幂等清理：上轮中断遗留的弹窗与全部档案（沙箱复用时按现存全量清空再播种）
await evaljs(`(async () => { document.querySelector('.pmd-foot .btn')?.click(); return true })()`)
await sleep(300)
await evaljs(`(async () => { for (const p of [...window.__cfg.profiles]) window.__cfg.deleteProfile(p.name); return true })()`)
await waitFor(`window.__cfg.profiles.length === 0`, 6000, 'profiles wiped')
await evaljs(`window.__cfg.saveProfile({ name: '王建国', organization: 'XX局', title: '局长', contact: '' })`)
await evaljs(`window.__cfg.saveProfile({ name: '李红', organization: 'YY中心', title: '科员', contact: '1234' })`)
await evaljs(`window.__cfg.saveProfile({ name: '赵六', organization: '', title: '', contact: '' })`)
await waitFor(`window.__cfg.profiles.length >= 3`, 6000, 'seed profiles broadcast')
ok(true, '预置 3 条档案（XX局/YY中心/未填单位）')

/* ---- 1. 独立参会人管理弹窗：入口 + 分单位分组 ---- */
await evaljs(`(async () => {
  const btns = [...document.querySelectorAll('.meeting-home .mh-head button')]
  btns.find((b) => b.textContent.includes('参会人管理')).click()
  return true
})()`)
await waitFor(`!!document.querySelector('.pmd-dialog')`, 4000, 'manager dialog open')
ok(true, '首页「参会人管理」入口打开独立弹窗')
await waitFor(`document.querySelectorAll('.pmd-group').length === 3`, 4000, 'org groups rendered')
const groupHeads = await evaljs(`[...document.querySelectorAll('.pmd-group-head strong')].map((el) => el.textContent.trim())`)
ok(JSON.stringify(groupHeads) === JSON.stringify(['XX局', 'YY中心', '未填写单位']), `分单位分组（XX局/YY中心/未填写单位排最后）：${groupHeads.join('/')}`)
ok(await evaljs(`[...document.querySelectorAll('.pmd-group')].map((g) => [...g.querySelectorAll('.pmd-name')].map((n) => n.textContent.trim())).flat().sort().join() === '李红,王建国,赵六'`), '全部档案按组渲染')

/* ---- 2. 搜索过滤（姓名/联系方式子串） ---- */
await evaljs(setInput('.pmd-search', '王'))
ok(await evaljs(`[...document.querySelectorAll('.pmd-name')].map((n) => n.textContent.trim()).join() === '王建国'`), '搜索过滤：按姓名命中')
await evaljs(setInput('.pmd-search', '1234'))
ok(await evaljs(`[...document.querySelectorAll('.pmd-name')].map((n) => n.textContent.trim()).join() === '李红'`), '搜索过滤：按联系方式命中')
await evaljs(setInput('.pmd-search', ''))
await sleep(200)

/* ---- 3. 分组头「添加」预填单位 + 新增入库 ---- */
await evaljs(`(async () => {
  const heads = [...document.querySelectorAll('.pmd-group')]
  const xx = heads.find((g) => g.querySelector('.pmd-group-head strong').textContent.trim() === 'XX局')
  xx.querySelector('.pmd-group-head .btn').click()
  return true
})()`)
ok(await evaljs(`document.querySelectorAll('.pmd-new-row input')[1].value === 'XX局'`), '分组头「添加」预填单位 XX局')
await evaljs(setInput('.pmd-new-row input', '张三'))
await evaljs(`(async () => {
  [...document.querySelectorAll('.pmd-new-row .btn')].find((b) => b.textContent.trim() === '添加').click()
  return true
})()`)
await waitFor(`window.__cfg.profiles.some((p) => p.name === '张三' && p.organization === 'XX局')`, 6000, '张三 broadcast')
ok(await evaljs(`(() => {
  const xx = [...document.querySelectorAll('.pmd-group')].find((g) => g.querySelector('.pmd-group-head strong').textContent.trim() === 'XX局')
  return [...xx.querySelectorAll('.pmd-name')].map((n) => n.textContent.trim()).join() === '王建国,张三'
})()`), '新档案落组渲染（组内按姓名排序）')

/* ---- 4. 行内编辑 + 删除 ---- */
await evaljs(`(async () => {
  const row = [...document.querySelectorAll('.pmd-row')].find((r) => r.querySelector('.pmd-name')?.textContent.trim() === '王建国')
  ;[...row.querySelectorAll('.btn')].find((b) => b.textContent.trim() === '编辑').click()
  return true
})()`)
await evaljs(setInput('.pmd-row input:nth-of-type(2)', '副局长'))
await evaljs(`(async () => {
  const row = [...document.querySelectorAll('.pmd-row')].find((r) => r.querySelector('.pmd-name')?.textContent.trim() === '王建国')
  ;[...row.querySelectorAll('.btn')].find((b) => b.textContent.trim() === '保存').click()
  return true
})()`)
await waitFor(`window.__cfg.profiles.some((p) => p.name === '王建国' && p.title === '副局长')`, 6000, 'edit broadcast')
ok(true, '行内编辑保存 → 宿主入库 → 广播对账（局长→副局长）')
await evaljs(`(async () => {
  const row = [...document.querySelectorAll('.pmd-row')].find((r) => r.querySelector('.pmd-name')?.textContent.trim() === '李红')
  ;[...row.querySelectorAll('.btn')].find((b) => b.textContent.trim() === '移除').click()
  return true
})()`)
await waitFor(`!window.__cfg.profiles.some((p) => p.name === '李红')`, 6000, 'delete broadcast')
ok(true, '删除 → 宿主入库对账（李红移除）')

/* ---- 5. 管理弹窗关闭 ---- */
await evaljs(`(async () => {
  [...document.querySelectorAll('.pmd-foot .btn')].find((b) => b.textContent.trim() === '关闭').click()
  return true
})()`)
await waitFor(`!document.querySelector('.pmd-dialog')`, 4000, 'manager closed')
ok(true, '管理弹窗关闭')

/* ---- 6. 新建会议：添加弹窗化 ---- */
await evaljs(`(async () => {
  ;[...document.querySelectorAll('.meeting-home .mh-head button')].find((b) => b.textContent.trim() === '新建会议').click()
  return true
})()`)
await waitFor(`!!document.querySelector('.mcd-dialog')`, 4000, 'create dialog open')
ok(await evaljs(`!document.querySelector('.mcd-profile') && !document.querySelector('.mcd-history')`), '常驻内联输入行与历史搜索块已移除（重设计）')
await evaljs(`(async () => {
  ;[...document.querySelectorAll('.mcd-section-head .btn')].find((b) => b.textContent.trim() === '添加').click()
  return true
})()`)
await waitFor(`!!document.querySelector('.pad-dialog')`, 4000, 'add dialog open')
ok(await evaljs(`document.querySelectorAll('.pad-group').length >= 2`), '添加弹窗：档案库分单位分组点选')
// 点选 王建国 → create 弹窗 chip 回填
await evaljs(`(async () => {
  const btn = [...document.querySelectorAll('.pad-member')].find((b) => b.querySelector('strong').textContent.trim() === '王建国')
  btn.click()
  return true
})()`)
await waitFor(`window.__m.participants.some((p) => p.name === '王建国' && p.organization === 'XX局')`, 4000, 'picked into meeting')
ok(await evaljs(`[...document.querySelectorAll('.mcd-chip')].some((c) => c.textContent.includes('王建国'))`), '点选档案 → 新建会议 chip 回填（带单位）')
ok(await evaljs(`(() => {
  const btn = [...document.querySelectorAll('.pad-member')].find((b) => b.querySelector('strong').textContent.trim() === '王建国')
  return btn.disabled && btn.textContent.includes('已添加')
})()`), '已选档案按钮置灰标「已添加」')
// 新建表单一步入库 + 入会
await evaljs(setInput('.pad-new-row input', '张三丰'))
await evaljs(setInput('.pad-new-row input:nth-of-type(2)', '测试局'))
await evaljs(`(async () => {
  ;[...document.querySelectorAll('.pad-new-row .btn')].find((b) => b.textContent.trim() === '添加').click()
  return true
})()`)
await waitFor(`window.__cfg.profiles.some((p) => p.name === '张三丰') && window.__m.participants.some((p) => p.name === '张三丰')`, 6000, 'new profile saved + joined')
ok(true, '新建参会人一步完成：入库档案 + 加入本场会议')
ok(await evaljs(`document.querySelectorAll('.mcd-chip').length === 2`), 'chip 数 = 2（王建国 + 张三丰）')
// Escape 关添加弹窗，新建弹窗仍在
await evaljs(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`)
await waitFor(`!document.querySelector('.pad-dialog') && !!document.querySelector('.mcd-dialog')`, 4000, 'escape closes add dialog only')
ok(true, 'Escape 只关添加弹窗（新建弹窗保持）')
// 停留超过 5s 状态轮询周期：草稿参会人不得被宿主 status 对账清空（真 bug 回归）
await sleep(6500)
ok(await evaljs(`document.querySelectorAll('.mcd-chip').length === 2 && window.__m.participants.length === 2`), '停留 6.5s（>5s 轮询周期）chips 不被状态轮询清空')

/* ---- 截图 ---- */
const shot = await send('Page.captureScreenshot', { format: 'png' })
if (shot.result?.data) {
  const { writeFileSync } = await import('node:fs')
  writeFileSync(SHOT, Buffer.from(shot.result.data, 'base64'))
  console.log('  shot ->', SHOT)
}

console.log(`\nALL PASS: ${passed} assertions`)
ws.close()
process.exit(0)
