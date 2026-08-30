<script setup lang="ts">
/** 状态栏：左（路径/格式/编码/保存态 + 大文件模式指示与窗口范围）右（行,列） */

import { computed } from 'vue'
import { useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()

/** P3 Task 6：大文件标签的窗口范围「第 X–Y / 共 N 行」 */
const largeRange = computed<string>(() => {
  const tab = docs.activeTab
  if (tab === null || tab.large !== true || tab.largeState === undefined) return ''
  const ls = tab.largeState
  const end = ls.startLine + Math.max(0, ls.windowLines - 1)
  return `第 ${ls.startLine}–${end} / 共 ${ls.totalLines} 行`
})
</script>

<template>
  <footer class="statusbar">
    <template v-if="docs.activeTab">
      <span class="sb-path" :title="docs.activeTab.path ?? '未保存'">{{ docs.activeTab.path ?? '未保存' }}</span>
      <span>{{ docs.activeTab.format }}</span>
      <span>{{ docs.activeTab.encoding }}</span>
      <span v-if="docs.activeTab.large" class="sb-large">大文件 · 只读窗口</span>
      <span v-if="largeRange !== ''">{{ largeRange }}</span>
      <span v-if="docs.activeTab.large !== true" :class="{ 'sb-dirty': docs.activeTab.dirty }">
        {{ docs.activeTab.dirty ? '未保存' : '已保存' }}
      </span>
      <span class="sb-spacer"></span>
      <span>行 {{ ui.line }}，列 {{ ui.column }}</span>
    </template>
    <span v-else>就绪</span>
  </footer>
</template>
