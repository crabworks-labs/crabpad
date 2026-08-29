<script setup lang="ts">
/** Monaco 宿主：单编辑器实例 + 激活标签 model 切换 + Ctrl+S + 光标采集 */

import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { loadMonaco } from '../monaco'
import { useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const settings = useSettings()
const ui = useUi()

const container = ref<HTMLElement | null>(null)
let editor: MonacoStandaloneCodeEditor | null = null

onMounted(async () => {
  const monaco = await loadMonaco()
  if (!container.value) return
  editor = monaco.editor.create(container.value, {
    model: null,
    fontSize: settings.fontSize,
    lineHeight: Math.round(settings.fontSize * settings.lineHeight),
    automaticLayout: true,
    minimap: { enabled: false },
    wordWrap: 'on',
  })
  editor.setModel(docs.activeTab?.model ?? null)
  // 编辑器内 Ctrl+S（KeyMod.CtrlCmd 在 Windows = Ctrl）
  editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => docs.saveActive())
  editor.onDidChangeCursorPosition((e) => ui.setCursor(e.position.lineNumber, e.position.column))
  window.addEventListener('keydown', onKeydown)
})

/** 焦点在编辑器外（标签栏/工具栏等）时的 Ctrl+S 兜底；已被处理的按键不重复触发 */
function onKeydown(ev: KeyboardEvent): void {
  if (ev.defaultPrevented) return
  if (ev.code !== 'KeyS' || !(ev.ctrlKey || ev.metaKey) || ev.shiftKey || ev.altKey) return
  ev.preventDefault()
  docs.saveActive()
}

// sync：closeTab 摘除标签后立即切走 model，再 dispose 旧 model
watch(
  () => docs.activeTab?.model ?? null,
  (m) => editor?.setModel(m),
  { flush: 'sync' },
)

watch(
  () => [settings.fontSize, settings.lineHeight] as const,
  ([fontSize, lineHeight]) => {
    editor?.updateOptions({ fontSize, lineHeight: Math.round(fontSize * lineHeight) })
  },
)

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
  editor?.dispose()
  editor = null
})
</script>

<template>
  <div ref="container" class="editor-host"></div>
</template>
