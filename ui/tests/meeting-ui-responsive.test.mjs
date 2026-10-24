/**
 * 会议 UI 响应式重设计回归测试（2026-09-12 设计规格 §5.1）。
 * 方法论：视觉布局问题翻译为源码级几何断言（零依赖 node:test）——
 * 横向滚动条根因（H1-H8）与弹窗顶部锚定规范的关键 CSS 规则必须存在，
 * 防止后续改动回退出横滚/弹窗居中问题。
 */
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'src')
// 归一化排版空白：断言锁「声明形状」（display:flex / flex:1 1 220px），
// 不该因为源码写成多行缩进而误判。
const read = (p) =>
  readFileSync(join(root, p), 'utf8')
    .replace(/:\s+/g, ':')
    .replace(/\s*\{\s*/g, '{')
    .replace(/\s*\}/g, '}')

const styles = read('styles.css')
const meetingMode = read('components/MeetingMode.vue')
const meetingHome = read('components/MeetingHome.vue')
const transcriptStream = read('meeting/TranscriptStream.vue')
const createDialog = read('components/MeetingCreateDialog.vue')
const addDialog = read('components/ParticipantAddDialog.vue')
const managerDialog = read('components/ParticipantManagerDialog.vue')

test('dialog token: --dialog-top anchored overlay spec exists', () => {
  assert.match(styles, /--dialog-top:\s*clamp\(40px,\s*14vh,\s*200px\)/)
})

test('all modal overlays anchor top (not vertical center)', () => {
  // modal-overlay（设置/关于/运行/别名共用）+ msgbox-overlay：flex-start + padding-top
  const overlayBlock = styles.match(/\.modal-overlay\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(overlayBlock, /align-items:\s*flex-start/, 'modal-overlay 须顶部锚定')
  assert.match(overlayBlock, /padding-top:\s*var\(--dialog-top\)/)
  // modal max-height 与锚定联动（矮窗口不出屏）
  const modalBlock = styles.match(/\.modal\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(modalBlock, /max-height:\s*calc\(100vh - var\(--dialog-top\) - 20px\)/)
  const msgboxBlock = styles.match(/\.msgbox-overlay\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(msgboxBlock, /align-items:\s*flex-start/)
  assert.match(msgboxBlock, /padding-top:\s*var\(--dialog-top\)/)
  // 会议新建弹窗：flex 顶部锚定（V 线不支持 place-items 居中）
  const maskBlock = createDialog.match(/\.mcd-mask\{[^}]+\}/)?.[0] ?? ''
  assert.match(maskBlock, /display:flex/)
  assert.match(maskBlock, /align-items:\s*flex-start/)
  assert.match(maskBlock, /justify-content:\s*center/)
  assert.match(maskBlock, /padding-top:\s*var\(--dialog-top\)/)
})

test('H1: participant profile row flex-wraps instead of fixed columns', () => {
  const block = meetingMode.match(/\.mm-profile\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(block, /display:flex/, '参会人资料行须弹性换行布局')
  assert.match(block, /flex-wrap:wrap/)
  assert.doesNotMatch(block, /grid-template-columns/, '禁网格列模板（V 线丢弃该声明）')
  const input = meetingMode.match(/\.mm-profile \.mm-input\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(input, /flex:1 1 150px/, '资料输入框须可收缩到窄窗单列')
})

test('H2/H3: meeting home rows wrap and list never scrolls horizontally', () => {
  const head = meetingHome.match(/\.mh-head\{[^}]+\}/)?.[0] ?? ''
  assert.match(head, /flex-wrap:wrap/)
  const row = meetingHome.match(/\.mh-row\{[^}]+\}/)?.[0] ?? ''
  assert.match(row, /flex-wrap:wrap/)
  assert.match(row, /min-width:0/)
  const list = meetingHome.match(/\.mh-list\{[^}]+\}/)?.[0] ?? ''
  assert.match(list, /overflow-x:hidden/, '列表禁横滚（内容行自身自适应）')
  const snippet = meetingHome.match(/\.mh-snippet\{[^}]+\}/)?.[0] ?? ''
  assert.match(snippet, /min-width:0/, '摘要须可收缩（去固定 280px）')
  assert.doesNotMatch(snippet, /max-width:280px/)
  const name = meetingHome.match(/\.mh-name\{[^}]+\}/)?.[0] ?? ''
  assert.match(name, /max-width:100%/, '会议名不超行宽（去固定 320px）')
  assert.doesNotMatch(name, /max-width:320px/)
})

test('H4: home search input grows and shrinks', () => {
  const input = meetingHome.match(/\.mh-search-input\{[^}]+\}/)?.[0] ?? ''
  assert.match(input, /flex:1 1 220px/)
  assert.match(input, /min-width:0/)
})

test('H5: create dialog chips wrap; participant inputs use AppInput with definite flex basis', () => {
  // 2026-09-13 重设计：内联资料行迁入 ParticipantAddDialog，新建弹窗只留 chips
  // 2026-10-23 重排 + AppInput 统一组件：布局由 wrapper（.app-input.ai-grow）扛，
  // 内层 input 只管文字。不变量两代同源：① 行内可换行/可收缩不横滚；
  // ② 可打字 input 必须带确定 flex-basis——flex:1 1 0 曾把文字测量打没
  //（占位符消失、单位/职务/联系方式无法输入），用户实测红样 2026-10-23。
  const chips = createDialog.match(/\.mcd-chips\{[^}]+\}/)?.[0] ?? ''
  assert.match(chips, /flex-wrap:wrap/, '已选参会人 chips 须换行布局')
  assert.doesNotMatch(addDialog, /repeat\(4/)
  assert.match(addDialog, /<AppInput/, '参会人弹窗输入框须走统一 AppInput 组件')
  for (const row of [...addDialog.match(/\.pad-new-row\{[^}]+\}/g) ?? [], ...managerDialog.match(/\.pmd-new-row\{[^}]+\}/g) ?? []]) {
    assert.match(row, /flex-wrap:wrap/, '表单行须可换行（窄窗横滚根因锁）')
  }
  const grow = styles.match(/\.app-input\.ai-grow\{[^}]+\}/)?.[0] ?? ''
  assert.match(grow, /flex:1 1 120px/, 'AppInput 弹性行内须带确定 basis（V 线文字测量法则）')
  assert.match(grow, /min-width:0/)
})

test('H6: transcript meta row wraps; edit speaker input shrinks', () => {
  const meta = transcriptStream.match(/\.ts-meta\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(meta, /flex-wrap:\s*wrap/)
  const speaker = transcriptStream.match(/\.ts-edit-speaker\s*\{[^}]+\}/)?.[0] ?? ''
  // a698195 修复：flex-basis 在纵向容器作用高度 → 弹性收缩（flex:1 + min-width:0）
  assert.match(speaker, /flex:\s*1/)
  assert.match(speaker, /min-width:\s*0/)
  assert.doesNotMatch(speaker, /(^|[^-])width:\s*180px/, '固定宽须改弹性收缩')
})

test('H7: participant history menu clamps to viewport', () => {
  const menu = meetingMode.match(/\.mm-history-menu\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(menu, /width:\s*min\(320px,\s*80vw\)/)
})

test('H8: meeting mode layer clips overflow; split panes shrink without page scroll', () => {
  const layer = meetingMode.match(/\.meeting-mode\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(layer, /overflow:\s*hidden/, '工作台整层兜底禁页面级横滚')
  const body = meetingMode.match(/\.mm-body\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(body, /display:\s*flex/)
  const notes = meetingMode.match(/\.mm-notes\s*\{[^}]+\}/)?.[0] ?? ''
  const transcript = meetingMode.match(/\.mm-transcript\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(notes, /min-width:\s*0/, '左栏须可收缩')
  assert.match(transcript, /min-width:\s*0/, '右栏须可收缩')
})

test('meeting surfaces avoid CSS the native renderer drops', () => {
  // V 线丢弃 @media / @keyframes / grid-template-columns / 伪元素 —— 会议面曾因此「变形」
  for (const [name, src] of [
    ['MeetingHome', meetingHome],
    ['MeetingMode', meetingMode],
    ['MeetingCreateDialog', createDialog],
    ['ParticipantAddDialog', addDialog],
  ]) {
    assert.ok(!/@media/.test(src), `${name} 不得依赖 @media（宿主不消费）`)
    assert.ok(!/@keyframes/.test(src), `${name} 不得依赖 @keyframes（宿主不消费）`)
    assert.ok(!/grid-template-columns/.test(src), `${name} 不得依赖网格列模板`)
  }
  // 设置弹窗导航列：grid 模板列会被丢弃 → 必须改成固定宽 + flex 主列
  const settings = read('meeting/MeetingSettingsDialog.vue')
  assert.ok(!/grid-template-columns/.test(settings))
  const settingsBody = settings.match(/\.ms-body\{[^}]+\}/)?.[0] ?? ''
  assert.match(settingsBody, /display:flex/)
})

test('controls cluster into semantic groups with group gap token', () => {
  assert.match(styles, /--mm-group-gap:\s*18px/)
  const controls = meetingMode.match(/\.mm-controls\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(controls, /var\(--mm-group-gap\)/)
  const group = meetingMode.match(/\.mm-group\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(group, /inline-flex/, '控制按钮须聚簇成组')
})

test('phase timer capsule replaces bare phase text + flex spacer', () => {
  const capsule = meetingMode.match(/\.mm-capsule\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(capsule, /border-radius:\s*999px/, '相位计时聚合为胶囊')
  assert.match(capsule, /flex-shrink:\s*0/, '胶囊不可压缩（压缩会换行错乱）')
  assert.ok(!meetingMode.includes('mm-flex'), '占位 span 已移除（胶囊锚定右缘）')
})
