<script setup lang="ts">
/** Monaco 宿主：单编辑器实例 + 激活标签 model 切换 + 光标采集 + ready 上报。
 * Ctrl+S 等全局快捷键统一在 App.vue 的 window keydown 处理（编辑器内按键经冒泡到达）。 */

import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { loadMonaco } from '../monaco'
import { useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const emit = defineEmits<{ ready: [] }>()

const docs = useDocuments()
const settings = useSettings()
const ui = useUi()

const container = ref<HTMLElement | null>(null)
let editor: MonacoStandaloneCodeEditor | null = null

onMounted(async () => {
  let monaco: MonacoApi
  try {
    monaco = await loadMonaco()
  } catch (err) {
    console.error('[monaco] 装载失败，编辑器不可用', err)
    emit('ready') // 失败也放行，避免启动加载层永久停留
    return
  }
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
  editor.onDidChangeCursorPosition((e) => ui.setCursor(e.position.lineNumber, e.position.column))
  docs.setEditor(editor) // 格式化写回时保持光标位置（documents store 消费）
  emit('ready')
})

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
  docs.setEditor(null)
  editor?.dispose()
  editor = null
})
</script>

<template>
  <div ref="container" class="editor-host"></div>
</template>
