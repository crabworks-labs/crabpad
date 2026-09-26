<script setup lang="ts">
/** 手工记录区（会议模式左栏，设计 v1.1「笔记第一公民」）：
 * Monaco 第二实例（MergePane 三实例先例；loadMonaco 单例复用），markdown 语言，
 * 全程可编辑——内容镜像进 meeting store 并 2s 节流经 meetingNotes 落盘会话目录。
 * 「标记要点」在光标处插入 [MM:SS] ● （Otter 高亮语义，时间戳 = 会议计时）；
 * 「引用到笔记」承接 store.insertRequest（TranscriptStream 发起），以
 * > [MM:SS] 说话人: 内容 形态插入光标处（双栏桥接）。
 * 主题/字体/字号/行高/换行跟随 settings（与主编辑器同源，响应式生效）。 */

import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { loadMonaco } from '../monaco'
import { useMeeting } from '../meeting/store'
import { cjkFamilyCss, useSettings } from '../stores/settings'
import type { ThemeName } from '../bridge/protocol'

const meeting = useMeeting()
const settings = useSettings()

const container = ref<HTMLElement | null>(null)
let editor: MonacoStandaloneCodeEditor | null = null
let model: MonacoTextModel | null = null
let contentSub: MonacoDisposable | null = null
/** 卸载竞态守卫：loadMonaco resolve 时组件可能已卸载 */
let disposed = false

/** Monaco 主题名映射（与 EditorHost 同源；crabpad-green 由 EditorHost 启动期 defineTheme） */
function monacoThemeName(theme: ThemeName): string {
  if (theme === 'dark') return 'vs-dark'
  if (theme === 'green') return 'crabpad-green'
  return 'vs'
}

/** 字体栈（与 EditorHost 同源：等宽 + CJK 双名回退 + monospace 兜底） */
function fontCss(): string {
  return `${settings.editor.fontFamily}, ${cjkFamilyCss(settings.editor.cjkFontFamily)}, monospace`
}

onMounted(async () => {
  const monaco = await loadMonaco()
  if (disposed || container.value === null) return
  model = monaco.editor.createModel(meeting.notes, 'markdown')
  model.onDidChangeContent(() => {
    if (model === null) return
    meeting.onNotesInput(model.getValue())
  })
  editor = monaco.editor.create(container.value, {
    model,
    automaticLayout: true,
    fontFamily: fontCss(),
    fontSize: settings.editor.fontSize,
    lineHeight: settings.editor.lineHeight,
    wordWrap: settings.editor.wordWrap ? 'on' : 'off',
    minimap: { enabled: false },
    lineNumbers: 'on',
    theme: monacoThemeName(settings.editor.theme),
    occurrencesHighlight: 'off',
    selectionHighlight: false,
    unicodeHighlight: { ambiguousCharacters: false },
  })
  // 就绪前到达的插入请求补放（此前 tick 消费即丢，「标记要点/引用到笔记」
  // 点得过早静默丢失）
  applyPendingInsert()
})

onBeforeUnmount(() => {
  disposed = true
  contentSub?.dispose()
  contentSub = null
  // dispose 顺序：先摘编辑器再 dispose model（MergePane 教训：model 晚于消费方摘除）
  editor?.dispose()
  editor = null
  model?.dispose()
  model = null
})

/* 主题/字体设置实时跟随（与主编辑器一致的全局主题切换） */
watch(
  () => settings.editor.theme,
  (theme) => window.monaco?.editor.setTheme(monacoThemeName(theme)),
)
watch(
  () => [settings.editor.fontSize, settings.editor.lineHeight, settings.editor.wordWrap],
  () => {
    editor?.updateOptions({
      fontSize: settings.editor.fontSize,
      lineHeight: settings.editor.lineHeight,
      wordWrap: settings.editor.wordWrap ? 'on' : 'off',
    })
  },
)

/** store.insertRequest 消费：光标处插入（标记要点 / 引用到笔记共用通道） */
function applyPendingInsert(): void {
  const req = meeting.insertRequest
  if (req === null || editor === null || model === null) return
  const sel = editor.getSelection()
  const range: MonacoRange =
    sel !== null
      ? {
          startLineNumber: sel.startLineNumber,
          startColumn: sel.startColumn,
          endLineNumber: sel.endLineNumber,
          endColumn: sel.endColumn,
        }
      : { startLineNumber: 1, startColumn: 1, endLineNumber: 1, endColumn: 1 }
  editor.executeEdits('meeting-insert', [{ range, text: req.text }])
  const pos = editor.getPosition()
  if (pos !== null) editor.revealLineInCenter(pos.lineNumber)
}
watch(() => meeting.insertRequest?.tick, applyPendingInsert)
</script>

<template>
  <div class="notes-pane">
    <div ref="container" class="notes-editor"></div>
  </div>
</template>

<style scoped>
.notes-pane {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  border-right: 1px solid var(--border);
}
.notes-editor {
  flex: 1;
  min-height: 0;
}
</style>
