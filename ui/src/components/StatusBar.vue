<script setup lang="ts">
/** 状态栏：左（路径/格式/编码/保存态 + 大文件模式指示与窗口范围 + P-C 插件项）
 * 右（行,列）。插件项来自 ctx.ui.statusBarItem 注册（registry reactive 数组）。 */

import { computed } from 'vue'
import { t, tf } from '../i18n'
import { pluginStatusItems } from '../plugins/registry'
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
      <!-- P-C 插件状态项：text 展示，tooltip 悬停，onClick 可点击 -->
      <span
        v-for="item in pluginStatusItems"
        :key="item.id"
        class="sb-plugin"
        :class="{ clickable: item.onClick !== undefined }"
        :title="item.tooltip ?? ''"
        @click="item.onClick?.()"
      >{{ item.text }}</span>
      <span class="sb-spacer"></span>
      <span>{{ tf('sb.pos', ui.line, ui.column) }}</span>
    </template>
    <span v-else>{{ t('sb.ready') }}</span>
  </footer>
</template>
