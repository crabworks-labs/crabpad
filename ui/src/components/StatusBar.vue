<script setup lang="ts">
/** 状态栏：左（路径/格式/编码/保存态 + 大文件模式指示与窗口范围）右（行,列） */

import { computed } from 'vue'
import { t, tf } from '../i18n'
import { useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()
const settings = useSettings()

/** P3 Task 6：大文件标签的窗口范围「第 X–Y / 共 N 行」 */
const largeRange = computed<string>(() => {
  const tab = docs.activeTab
  if (tab === null || tab.large !== true || tab.largeState === undefined) return ''
  const ls = tab.largeState
  const end = ls.startLine + Math.max(0, ls.windowLines - 1)
  return tf('sb.range', ls.startLine, end, ls.totalLines)
})
</script>

<template>
  <footer class="statusbar">
    <template v-if="docs.activeTab">
      <span class="sb-path" :title="docs.activeTab.path ?? t('doc.untitled')">{{ docs.activeTab.path ?? t('doc.untitled') }}</span>
      <span>{{ docs.activeTab.format }}</span>
      <span>{{ docs.activeTab.encoding }}</span>
      <span v-if="docs.activeTab.large" class="sb-large">{{ t('sb.large') }}</span>
      <span v-if="settings.editor.columnMode" class="sb-column">{{ t('sb.column') }}</span>
      <span v-if="largeRange !== ''">{{ largeRange }}</span>
      <span v-if="docs.activeTab.large !== true" :class="{ 'sb-dirty': docs.activeTab.dirty }">
        {{ docs.activeTab.dirty ? t('sb.dirty') : t('sb.saved') }}
      </span>
      <span class="sb-spacer"></span>
      <span>{{ tf('sb.pos', ui.line, ui.column) }}</span>
    </template>
    <span v-else>{{ t('sb.ready') }}</span>
  </footer>
</template>
