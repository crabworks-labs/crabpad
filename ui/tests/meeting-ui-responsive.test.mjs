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
const read = (p) => readFileSync(join(root, p), 'utf8')

const styles = read('styles.css')
const meetingMode = read('components/MeetingMode.vue')
const meetingHome = read('components/MeetingHome.vue')
const transcriptStream = read('meeting/TranscriptStream.vue')
const createDialog = read('components/MeetingCreateDialog.vue')
const addDialog = read('components/ParticipantAddDialog.vue')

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
  // 会议新建弹窗：grid 顶部锚定
  const maskBlock = createDialog.match(/\.mcd-mask\{[^}]+\}/)?.[0] ?? ''
  assert.match(maskBlock, /place-items:\s*start center/)
  assert.match(maskBlock, /padding-top:\s*var\(--dialog-top\)/)
})

test('H1: participant profile grid auto-fits instead of fixed 4 columns', () => {
  const block = meetingMode.match(/\.mm-profile\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(block, /auto-fit/, '参会人资料行须 auto-fit 自适应列数')
  assert.match(block, /minmax\(min\(150px,\s*100%\),\s*1fr\)/, '列轨道须可收缩到 100%')
  assert.doesNotMatch(block, /repeat\(4/, '禁止固定 4 列（窄窗横滚根因）')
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

test('H5: create dialog chips wrap; add-participant form row flexes instead of 4-column grid', () => {
  // 2026-09-13 重设计：内联资料行迁入 ParticipantAddDialog，新建弹窗只留 chips
  const chips = createDialog.match(/\.mcd-chips\{[^}]+\}/)?.[0] ?? ''
  assert.match(chips, /flex-wrap:wrap/, '已选参会人 chips 须换行布局')
  const block = addDialog.match(/\.pad-new-row\{[^}]+\}/)?.[0] ?? ''
  assert.match(block, /flex-wrap:wrap/, '弹窗内新建表单行须换行布局（720px 弹窗内横滚根因）')
  assert.doesNotMatch(block, /repeat\(4/)
  const inputRule = addDialog.match(/\.pad-new-row input\{[^}]+\}/)?.[0] ?? ''
  assert.match(inputRule, /flex:1 1 110px/)
  assert.match(inputRule, /min-width:0/)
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

test('H8: meeting mode layer clips overflow; narrow windows stack panes', () => {
  const layer = meetingMode.match(/\.meeting-mode\s*\{[^}]+\}/)?.[0] ?? ''
  assert.match(layer, /overflow:\s*hidden/, '工作台整层兜底禁页面级横滚')
  const media = meetingMode.match(/@media \(max-width: 760px\)\s*\{[\s\S]+?\n\}/)?.[0] ?? ''
  assert.match(media, /flex-direction:\s*column/, '窄窗口双栏改上下堆叠')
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
