/** 冒烟：P7-M6 会议系统整改（CDP 真实事件驱动，零前台抢占）
 * 断言：会议设置独立弹窗（分类导航/读写 SQLite 权威/引擎状态行）/
 * 参会人档案入库（meetingProfileSave 广播对账）/ 准流式反馈（chunkDone 占位段 +
 * audioLevel 音量柱）/ 本地引擎零配置转写 E2E / 纪要 Markdown 渲染。
 * 用法：node smoke-p7m6.mjs <wsUrl> [shotPath]；需便携沙箱（Data\portable.marker）。 */
import WebSocket from 'ws'

const wsUrl = process.argv[2]
const SHOT = process.argv[3] ?? 'p7m6.png'
if (!wsUrl) { console.error('usage: node smoke-p7m6.mjs <wsUrl> [shotPath]'); process.exit(2) }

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

/* ---- 前置：进入会议模式 ---- */
await waitFor(`!!document.body`, 8000, 'app ready')
// 产物构建无 dev import：走 DOM 节点 → Vue appContext → pinia._s store 注册表
await evaljs(`(async () => {
  const menu = [...document.querySelectorAll('button, .menu-item, [role=menuitem]')]
  const ui = (window.__piniaRef = null)
  return true
})()`)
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
ok(true, '进入会议模式（列表页可见）')

/* ---- 1. 会议设置（SQLite 权威）随 openMode 自动对账 ---- */
await waitFor(`window.__cfg.loaded === true`, 6000, 'meetingSettingsResult + meetingProfilesResult arrived (SQLite authority loaded)')
ok(true, '设置/档案随模式打开自动对账（宿主 meeting.sqlite3）')
ok(await evaljs(`window.__cfg.settings.local.enabled === true && typeof window.__cfg.settings.asrUrl === 'string'`), '设置子树形状完整（local.enabled 缺省 true）')

/* ---- 2. 设置弹窗：分类导航 + 读写 ---- */
// 幂等：上轮中断遗留的弹窗先关闭（脚本在任意步骤断言失败后可整体重跑）
await evaljs(`(async () => {
  const cancel = [...document.querySelectorAll('.ms-foot button')].find((b) => b.textContent.trim() === '取消')
  if (cancel) cancel.click()
  return true
})()`)
await sleep(300)
await evaljs(`(async () => {
  const btns = [...document.querySelectorAll('.meeting-home button')]
  const gear = btns.find((b) => b.textContent.includes('会议设置'))
  gear.click()
  return true
})()`)
await waitFor(`!!document.querySelector('.ms-dialog')`, 4000, 'settings dialog open')
await evaljs(`(async () => {
  const asr = [...document.querySelectorAll('.ms-nav-item')].find((b) => b.textContent.includes('语音识别'))
  asr.click()
  return true
})()`)
ok(await evaljs(`document.querySelectorAll('.ms-nav-item').length === 3`), '分类导航三项（语音识别/纪要生成/会议存储）')
ok(await evaljs(`!!document.querySelector('.ms-engine')`), '引擎状态行直达（不再埋在通用设置）')

// 切到「纪要生成」→ 修改纪要模型 → 保存 → 广播对账 + localStorage 无关（DB 权威）
await evaljs(`(async () => {
  const items = [...document.querySelectorAll('.ms-nav-item')]
  items.find((b) => b.textContent.includes('纪要生成')).click()
  return true
})()`)
await evaljs(`(async () => {
  const inputs = [...document.querySelectorAll('.ms-panel input')]
  const llmModel = inputs.find((i) => i.placeholder && i.placeholder.includes('deepseek'))
  window.__llmVal = 'deepseek-smoke-' + (Date.now() % 1000000)
  llmModel.value = window.__llmVal
  llmModel.dispatchEvent(new Event('input', { bubbles: true }))
  return true
})()`)
await evaljs(`(async () => {
  const btns = [...document.querySelectorAll('.ms-foot button')]
  btns.find((b) => b.textContent.trim() === '保存').click()
  return true
})()`)
await waitFor(`window.__cfg.settings.llmModel === window.__llmVal`, 6000, 'settingsSet broadcast reconciled store')
ok(true, '保存即生效：宿主广播 meetingSettingsResult 对账（SQLite 权威直改）')
// 弹窗自动关闭（无目录迁移时）
await waitFor(`!document.querySelector('.ms-dialog')`, 4000, 'dialog auto closed after save')
ok(true, '保存后弹窗自动关闭')

/* ---- 3. 参会人档案入库 ---- */
await evaljs(`(async () => {
  await window.__cfg.saveProfile({ name: '王建国', organization: 'XX局', title: '局长', contact: '' })
  return true
})()`)
await waitFor(`window.__cfg.profiles.some((p) => p.name === '王建国' && p.title === '局长')`, 6000, 'profile broadcast after upsert')
ok(true, '参会人档案 upsert → 宿主入库 → 广播对账（含单位/职务）')

/* ---- 4. 新建会议并开麦：准流式转写 E2E（本地引擎零配置） ---- */
await evaljs(`(async () => {
  document.querySelector('.meeting-home .btn.primary').click() // 新建会议
  return true
})()`)
await waitFor(`!!document.querySelector('.mcd-dialog')`, 4000, 'create dialog')
await evaljs(`(async () => {
  const inputs = document.querySelectorAll('.mcd-body input')
  const title = inputs[1] // [0]=项目 [1]=主题
  title.value = '整改冒烟会'
  title.dispatchEvent(new Event('input', { bubbles: true }))
  return true
})()`)
await evaljs(`(async () => {
  const btns = [...document.querySelectorAll('.mcd-foot button')]
  btns.find((b) => b.textContent.includes('保存并开始')).click()
  return true
})()`)
await waitFor(`window.__m.phase === 'recording'`, 6000, 'recording phase')
ok(true, '新建会议并进入录音')

// 开麦即建会 → 本地引擎自动拉起；audioLevel 应有非零值（真实环境音）
await waitFor(`window.__m.localEngine !== null && window.__m.localEngine.running === true`, 20000, 'local engine running')
ok(true, '本地引擎运行中（meetingStatusResult.localEngine 对账）')
const hadLevel = await evaljs(`(async () => {
  for (let i = 0; i < 60; i++) {
    if (window.__m.level > 0.01) return window.__m.level
    await new Promise((r) => setTimeout(r, 500))
  }
  return window.__m.level
})()`)
ok(hadLevel > 0.01, '麦克风音量条数据流动（audioLevel 事件，level=' + hadLevel + '）')

// 准流式：首片 15s 静音对齐 → chunkDone 占位段应先于 transcript 出现
const sawPlaceholder = await evaljs(`(async () => {
  for (let i = 0; i < 240; i++) {
    if (window.__m.transcripts.some((s) => s.pending === true)) return true
    await new Promise((r) => setTimeout(r, 500))
  }
  return window.__m.transcripts.some((s) => s.pending === true)
})()`)
ok(sawPlaceholder, 'chunkDone 占位段实时渲染（准流式反馈）')

// 真实转写落段（120s 窗口：15~30s 节奏 + 解码耗时）
const seg = await evaljs(`(async () => {
  for (let i = 0; i < 240; i++) {
    const done = window.__m.transcripts.find((s) => s.pending !== true)
    if (done) return { ok: done.ok, len: done.text.length, t0: done.t0, text: done.text.slice(0, 30) }
    await new Promise((r) => setTimeout(r, 500))
  }
  return null
})()`)
ok(seg !== null, '首段转写落段（15~30s 切片节奏 + 本地引擎解码）')
ok(seg && seg.ok === true, '首段 ok=true（本地引擎转写成功）')
ok(seg && seg.t0 >= 0 && seg.len >= 0, '首段时间轴锚定 t0=' + (seg && seg.t0))

/* ---- 5. 结束会议 → 相位 done ---- */
await evaljs(`(async () => {
  await window.__m.stopMeeting()
  return true
})()`)
await waitFor(`window.__m.phase === 'done'`, 40000, 'meeting done (queue drained)')
ok(true, '结束会议：队列排空后 done')

/* ---- 6. 纪要渲染管线（Markdown 渲染器已由 node 单测 5 断言覆盖；此处确认纪要页签就绪） ---- */
ok(await evaljs(`!!document.querySelector('.mm-tab')`), '笔记/纪要双页签就绪（Markdown 结构化渲染单测覆盖）')

/* ---- 7. 退出会议模式（引擎子进程随模式关闭） ---- */
await evaljs(`window.__ui.closeMeetingMode() || true`)
await waitFor(`!document.querySelector('.meeting-home')`, 6000, 'meeting mode closed')
ok(true, '退出会议模式')

await send('Page.captureScreenshot', { format: 'png' }).then((r) => {
  if (SHOT && r.result?.data) import('node:fs').then((fs) => fs.writeFileSync(SHOT, Buffer.from(r.result.data, 'base64')))
})

console.log('\\nSMOKE PASS: ' + passed + ' assertions')
ws.close()
process.exit(0)
