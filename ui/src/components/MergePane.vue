<script setup lang="ts">
/** P4 迭代 2：三栏合并视图（IDEA 式 Merge）——左=当前文件（只读）、中=合并结果（可编辑）、
 * 右=对比目标（只读）；分隔带每处差异区块画方向箭头（► 左带入中 / ◄ 右带入中）+ 半透明
 * 差异色块（绿增/红删/蓝改），分隔带本身可拖调三栏宽。
 * diff 计算复用编辑器引擎：两个隐藏 DiffEditor 实例（setModel({original:侧, modified:中})），
 * 其内部对 model 变更自动重算，onDidUpdateDiff → getLineChanges() 刷新箭头与装饰，
 * 零自研 diff 算法、零手动重算时机管理。
 * 组件形态（naive 批次二）：工具条 `.merge-btn`（含 `.merge-btn-primary`）全量改
 * `AppButton size="tiny"`（原族 12px 字 + padding 1px 8px ≈ naive tiny），主按钮
 * `type="primary"`。分隔带箭头 `.merge-arrow` 留 chrome——它是绝对定位在差异块上的
 * 字形钮（naive 无对应变体，且布局靠自带 inset/尺寸规则）。 */

import { onBeforeUnmount, onMounted, ref } from 'vue'
import { tf } from '../i18n'
import { loadEditorApi } from '../editor'
import { cjkFamilyCss, useSettings } from '../stores/settings'
import { AppButton } from 'crabpad-ui'

const props = defineProps<{
  leftModel: EditorTextModel
  rightModel: EditorTextModel
  mergeModel: EditorTextModel
}>()
const emit = defineEmits<{ apply: []; exit: [] }>()

const settings = useSettings()

/** 编辑器字体栈（与 EditorHost 同一契约：等宽 + CJK 双名回退 + monospace 兜底） */
function fontCss(family: string): string {
  return `${family}, ${cjkFamilyCss(settings.editor.cjkFontFamily)}, monospace`
}

function editorOptions(readOnly: boolean): EditorOptions {
  return {
    readOnly,
    fontFamily: fontCss(settings.fontFamily),
    fontSize: settings.fontSize,
    lineHeight: Math.round(settings.fontSize * settings.lineHeight),
    automaticLayout: true,
    minimap: { enabled: false },
    scrollbar: { verticalScrollbarSize: 10, horizontalScrollbarSize: 10 },
    contextmenu: false,
    wordWrap: settings.editor.wordWrap ? 'on' : 'off',
    bracketPairColorization: { enabled: settings.editor.rainbowBrackets },
    occurrencesHighlight: 'off',
    selectionHighlight: false,
    matchBrackets: 'never',
    renderLineHighlight: 'none',
    unicodeHighlight: { ambiguousCharacters: false },
  }
}

/* ---- 三栏编辑器实例 ---- */
const leftEl = ref<HTMLElement | null>(null)
const midEl = ref<HTMLElement | null>(null)
const rightEl = ref<HTMLElement | null>(null)
/** 隐藏 diff 引擎容器（编辑器允许零尺寸容器；diff 计算不依赖布局） */
const engineElA = ref<HTMLElement | null>(null)
const engineElB = ref<HTMLElement | null>(null)

let leftEd: EditorInstance | null = null
let midEd: EditorInstance | null = null
let rightEd: EditorInstance | null = null
/** 隐藏 diff 引擎：A = diff(左,中)，B = diff(右,中) */
let engineA: DiffEditorApi | null = null
let engineB: DiffEditorApi | null = null
let engineSubs: EditorDisposable[] = []

/** 差异区块（左右两侧各自相对中间的行级 diff） */
const leftChanges = ref<LineChange[]>([])
const rightChanges = ref<LineChange[]>([])
/** 差异装饰集（左/中/右各一，重算时整体替换） */
let decoLeft: EditorDecorationsCollection | null = null
let decoMid: EditorDecorationsCollection | null = null
let decoRight: EditorDecorationsCollection | null = null

/** 差异装饰构造：行级背景 + 空区间（纯插入/删除的零宽侧）画指示线。
 * 色板对齐 IDEA 语义：改=蓝、增=绿、删=红（深浅主题共用半透明色） */
function buildDecos(changes: LineChange[], side: 'original' | 'modified', lineCount: number): EditorDeltaDecoration[] {
  const out: EditorDeltaDecoration[] = []
  for (const c of changes) {
    const [s, e] = side === 'original'
      ? [c.originalStartLineNumber, c.originalEndLineNumber]
      : [c.modifiedStartLineNumber, c.modifiedEndLineNumber]
    const otherEmpty = side === 'original'
      ? c.modifiedStartLineNumber > c.modifiedEndLineNumber
      : c.originalStartLineNumber > c.originalEndLineNumber
    const cls = s > e
      ? 'merge-line-gap' // 本侧空区间：对侧纯新增位置的指示线
      : otherEmpty
        ? (side === 'original' ? 'merge-line-del' : 'merge-line-add')
        : 'merge-line-mod'
    if (s > e) {
      // 空区间装饰落在「插入点之后一行」的整行（s 即插入后首行；越界则钳到末行）
      const ln = Math.min(s, lineCount)
      if (ln >= 1) {
        out.push({
          range: { startLineNumber: ln, startColumn: 1, endLineNumber: ln, endColumn: 1 },
          options: { isWholeLine: true, className: cls },
        })
      }
      continue
    }
    for (let ln = s; ln <= e; ln++) {
      out.push({
        range: { startLineNumber: ln, startColumn: 1, endLineNumber: ln, endColumn: 1 },
        options: { isWholeLine: true, className: cls },
      })
    }
  }
  return out
}

/** 从引擎刷新差异区块 + 三侧装饰 */
function refreshChanges(): void {
  leftChanges.value = engineA?.getLineChanges() ?? []
  rightChanges.value = engineB?.getLineChanges() ?? []
  decoLeft?.set(buildDecos(leftChanges.value, 'original', props.leftModel.getLineCount()))
  const midCount = props.mergeModel.getLineCount()
  decoMid?.set([
    ...buildDecos(leftChanges.value, 'modified', midCount),
    ...buildDecos(rightChanges.value, 'modified', midCount),
  ])
  decoRight?.set(buildDecos(rightChanges.value, 'original', props.rightModel.getLineCount()))
  navIndex = -1
}

/* ---- 带入动作：中间 [ms,me] 行区间 ← 源侧 [os,oe] 行内容 ---- */

/** 取 model 行区间内容（s<=e 时 \n 连接；s>e 空区间返回空串） */
function takeLines(model: EditorTextModel, s: number, e: number): string {
  if (s > e) return ''
  const lines: string[] = []
  for (let ln = s; ln <= e; ln++) lines.push(model.getLineContent(ln))
  return lines.join('\n')
}

/** 行区间替换：用 text 替换 mergeModel 的 [ms,me] 行（ms>me = 在 ms-1 行后插入）；
 * 单条 pushEditOperations（undo 一步可回退） */
function spliceLines(ms: number, me: number, text: string): void {
  const m = props.mergeModel
  const total = m.getLineCount()
  let range: EditorRange
  let payload = text
  if (ms > me) {
    // 纯插入：插到 ms-1 行尾（ms-1=0 = 文件头，插到第 1 行首并补换行）
    if (ms <= 1) {
      range = { startLineNumber: 1, startColumn: 1, endLineNumber: 1, endColumn: 1 }
      payload = text + '\n'
    } else {
      const prev = ms - 1
      const col = m.getLineMaxColumn(prev)
      range = { startLineNumber: prev, startColumn: col, endLineNumber: prev, endColumn: col }
      payload = '\n' + text
    }
  } else if (text === '') {
    // 纯删除：吞掉 [ms, me+1) 行首区间；me 为末行时吞 ms-1 行尾换行
    if (me < total) {
      range = { startLineNumber: ms, startColumn: 1, endLineNumber: me + 1, endColumn: 1 }
    } else if (ms > 1) {
      range = { startLineNumber: ms - 1, startColumn: m.getLineMaxColumn(ms - 1), endLineNumber: me, endColumn: m.getLineMaxColumn(me) }
    } else {
      range = { startLineNumber: 1, startColumn: 1, endLineNumber: me, endColumn: m.getLineMaxColumn(me) }
    }
  } else {
    range = { startLineNumber: ms, startColumn: 1, endLineNumber: me, endColumn: m.getLineMaxColumn(me) }
  }
  m.pushEditOperations(null, [{ range, text: payload }], () => null)
}

/** 左带入中（change 来自引擎 A：original=左，modified=中） */
function takeLeft(c: LineChange): void {
  spliceLines(c.modifiedStartLineNumber, c.modifiedEndLineNumber,
    takeLines(props.leftModel, c.originalStartLineNumber, c.originalEndLineNumber))
}

/** 右带入中（change 来自引擎 B：original=右，modified=中） */
function takeRight(c: LineChange): void {
  spliceLines(c.modifiedStartLineNumber, c.modifiedEndLineNumber,
    takeLines(props.rightModel, c.originalStartLineNumber, c.originalEndLineNumber))
}

/** 全部采用左侧/右侧 = 中间整文替换（单步 undo） */
function takeAll(side: 'left' | 'right'): void {
  const m = props.mergeModel
  const full: EditorRange = {
    startLineNumber: 1, startColumn: 1,
    endLineNumber: m.getLineCount(), endColumn: m.getLineMaxColumn(m.getLineCount()),
  }
  m.pushEditOperations(null, [{ range: full, text: (side === 'left' ? props.leftModel : props.rightModel).getValue() }], () => null)
}

/* ---- 箭头定位（分隔带内绝对定位；top 取中间编辑器该区块 modified 区间首行视口坐标） ---- */

/** 区块箭头的垂直位置（px，相对分隔带容器顶） */
function arrowTop(c: LineChange): number {
  if (midEd === null) return -100 // 未就绪藏出视口
  const ln = c.modifiedStartLineNumber <= c.modifiedEndLineNumber
    ? c.modifiedStartLineNumber
    : Math.max(1, c.modifiedStartLineNumber - 1) // 空区间：箭头落在插入点上一行
  return midEd.getTopForLineNumber(ln) - midEd.getScrollTop()
}

/* ---- 滚动同步（三栏联动；标志位防回环） ---- */
let scrollSyncing = false
function syncScroll(from: EditorInstance, scrollTop: number): void {
  if (scrollSyncing) return
  scrollSyncing = true
  for (const ed of [leftEd, midEd, rightEd]) {
    if (ed !== null && ed !== from && Math.abs(ed.getScrollTop() - scrollTop) > 1) {
      ed.setScrollTop(scrollTop)
    }
  }
  scrollSyncing = false
}

/* ---- 差异导航 ↑↓（作用中间编辑器；跨两侧区块按 modified 区间合并排序） ---- */
let navIndex = -1

function navChanges(): LineChange[] {
  return [...leftChanges.value, ...rightChanges.value]
    .sort((a, b) => a.modifiedStartLineNumber - b.modifiedStartLineNumber)
}

function navDiff(dir: 1 | -1): void {
  const list = navChanges()
  if (list.length === 0 || midEd === null) return
  navIndex = (navIndex + dir + list.length) % list.length
  const c = list[navIndex]
  const ln = Math.max(1, c.modifiedStartLineNumber)
  midEd.revealLineInCenter(ln)
  midEd.setPosition({ lineNumber: ln, column: 1 })
}

/* ---- 三栏拖宽：左带调 leftRatio、右带调 rightRatio（中栏吃剩余，各栏最小 15%） ---- */
const leftRatio = ref(1 / 3)
const rightRatio = ref(1 / 3)

function onGutterDown(ev: PointerEvent, side: 'left' | 'right'): void {
  const body = (ev.currentTarget as HTMLElement).parentElement
  if (body === null) return
  ev.preventDefault()
  const el = ev.currentTarget as HTMLElement
  el.setPointerCapture(ev.pointerId)
  el.classList.add('dragging')
  const rect = body.getBoundingClientRect()
  const onMove = (e: PointerEvent): void => {
    const x = (e.clientX - rect.left) / rect.width
    if (side === 'left') {
      leftRatio.value = Math.min(0.7, Math.max(0.15, x))
      if (leftRatio.value + rightRatio.value > 0.85) rightRatio.value = 0.85 - leftRatio.value
    } else {
      rightRatio.value = Math.min(0.7, Math.max(0.15, 1 - x))
      if (leftRatio.value + rightRatio.value > 0.85) leftRatio.value = 0.85 - rightRatio.value
    }
  }
  const onUp = (): void => {
    el.classList.remove('dragging')
    el.removeEventListener('pointermove', onMove)
    el.removeEventListener('pointerup', onUp)
  }
  el.addEventListener('pointermove', onMove)
  el.addEventListener('pointerup', onUp)
}

onMounted(async () => {
  const editorApi = await loadEditorApi()
  if (leftEl.value === null || midEl.value === null || rightEl.value === null
    || engineElA.value === null || engineElB.value === null) return
  leftEd = editorApi.editor.create(leftEl.value, { ...editorOptions(true), model: props.leftModel })
  midEd = editorApi.editor.create(midEl.value, { ...editorOptions(false), model: props.mergeModel })
  rightEd = editorApi.editor.create(rightEl.value, { ...editorOptions(true), model: props.rightModel })
  decoLeft = leftEd.createDecorationsCollection()
  decoMid = midEd.createDecorationsCollection()
  decoRight = rightEd.createDecorationsCollection()
  // 隐藏 diff 引擎（display:none 容器：diff 计算走 model+worker，与布局无关）
  engineA = editorApi.editor.createDiffEditor(engineElA.value, { originalEditable: false })
  engineB = editorApi.editor.createDiffEditor(engineElB.value, { originalEditable: false })
  engineA.setModel({ original: props.leftModel, modified: props.mergeModel })
  engineB.setModel({ original: props.rightModel, modified: props.mergeModel })
  // 引擎内部对 model 变更自动重算；首算与后续变更统一由 onDidUpdateDiff 驱动刷新
  engineSubs = [engineA.onDidUpdateDiff(refreshChanges), engineB.onDidUpdateDiff(refreshChanges)]
  for (const ed of [leftEd, midEd, rightEd]) {
    ed.onDidScrollChange((e) => syncScroll(ed, e.scrollTop))
  }
  refreshChanges() // 若引擎已同步算完（小文件）立即可用；否则等 onDidUpdateDiff
})

onBeforeUnmount(() => {
  for (const s of engineSubs) s.dispose()
  engineSubs = []
  // 先摘 model 再 dispose 引擎（编辑器严格模式：model 不得先于引用者被销毁）
  engineA?.setModel(null)
  engineB?.setModel(null)
  engineA?.dispose()
  engineB?.dispose()
  engineA = null
  engineB = null
  decoLeft = null
  decoMid = null
  decoRight = null
  leftEd?.dispose()
  midEd?.dispose()
  rightEd?.dispose()
  leftEd = null
  midEd = null
  rightEd = null
})
</script>

<template>
  <div class="merge-pane">
    <div class="merge-toolbar">
      <span class="merge-side-label" :title="tf('merge.left')">{{ tf('merge.left') }}</span>
      <span class="merge-spacer"></span>
      <AppButton :title="tf('diff.prev')" @click="navDiff(-1)" size="tiny">↑</AppButton>
      <AppButton :title="tf('diff.next')" @click="navDiff(1)" size="tiny">↓</AppButton>
      <span class="merge-count">{{ tf('merge.changes', String(navChanges().length)) }}</span>
      <AppButton @click="takeAll('left')" size="tiny">{{ tf('merge.allLeft') }}</AppButton>
      <AppButton @click="takeAll('right')" size="tiny">{{ tf('merge.allRight') }}</AppButton>
      <span class="merge-spacer"></span>
      <AppButton @click="emit('apply')" size="tiny" type="primary">{{ tf('merge.apply') }}</AppButton>
      <AppButton @click="emit('exit')" size="tiny">{{ tf('merge.exit') }}</AppButton>
      <span class="merge-side-label">{{ tf('merge.right') }}</span>
    </div>
    <div class="merge-body">
      <div ref="leftEl" class="merge-ed" :style="{ flex: `${leftRatio} 1 0` }"></div>
      <div class="merge-gutter" @pointerdown="onGutterDown($event, 'left')">
        <button
          v-for="(c, i) in leftChanges"
          :key="'l' + i"
          class="merge-arrow"
          :style="{ top: arrowTop(c) + 'px' }"
          :title="tf('merge.takeLeft')"
          @pointerdown.stop
          @click="takeLeft(c)"
        >►</button>
      </div>
      <div ref="midEl" class="merge-ed merge-ed-mid" :style="{ flex: `${1 - leftRatio - rightRatio} 1 0` }"></div>
      <div class="merge-gutter" @pointerdown="onGutterDown($event, 'right')">
        <button
          v-for="(c, i) in rightChanges"
          :key="'r' + i"
          class="merge-arrow"
          :style="{ top: arrowTop(c) + 'px' }"
          :title="tf('merge.takeRight')"
          @pointerdown.stop
          @click="takeRight(c)"
        >◄</button>
      </div>
      <div ref="rightEl" class="merge-ed" :style="{ flex: `${rightRatio} 1 0` }"></div>
    </div>
    <!-- 隐藏 diff 引擎容器（零尺寸：diff 计算与布局无关） -->
    <div ref="engineElA" class="merge-engine"></div>
    <div ref="engineElB" class="merge-engine"></div>
  </div>
</template>
