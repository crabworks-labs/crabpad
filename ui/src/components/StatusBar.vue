<script setup lang="ts">
/** 状态栏：左（路径/格式/编码/保存态 + 大文件模式指示与窗口范围 + P-C 插件项
 * + M1 会议最小化内置项）右（行,列）。插件项来自 ctx.ui.statusBarItem 注册
 * （registry reactive 数组）。 */

import { computed, onUnmounted, ref, watch } from 'vue'
import { t, tf } from '../i18n'
import { pluginStatusItems } from '../plugins/registry'
import { canAddBom, canRemoveBom } from '../stores/bomRules'
import { useDocuments } from '../stores/documents'
import { useMeeting } from '../meeting/store'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()
const settings = useSettings()
const meeting = useMeeting()

/** P3 Task 6：大文件标签的窗口范围「第 X–Y / 共 N 行」 */
const largeRange = computed<string>(() => {
  const tab = docs.activeTab
  if (tab === null || tab.large !== true || tab.largeState === undefined) return ''
  const ls = tab.largeState
  const end = ls.startLine + Math.max(0, ls.windowLines - 1)
  return tf('sb.range', ls.startLine, end, ls.totalLines)
})

/** M1 会议最小化内置项：工作台隐藏且会话进行中显示（点击回到工作台） */
const meetingMinimized = computed(() => meeting.isActive && meeting.minimized)

/** BOM 菜单（状态栏编码项点击；Escape/点外部/切标签收起） */
const bomMenuOpen = ref(false)
const encLabel = computed(() => {
  const tab = docs.activeTab
  if (!tab) return ''
  return tab.bom ? `${tab.encoding} BOM` : tab.encoding
})
const canRemove = computed(() => (docs.activeTab ? canRemoveBom(docs.activeTab) : false))
const canAdd = computed(() => (docs.activeTab ? canAddBom(docs.activeTab) : false))
function applyBom(target: boolean): void {
  docs.setBom(target)
  bomMenuOpen.value = false
}
function onDocPointerDown(ev: PointerEvent): void {
  if (!(ev.target instanceof Element) || !ev.target.closest('.sb-enc-wrap')) bomMenuOpen.value = false
}
function onBomKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape') bomMenuOpen.value = false
}
watch(bomMenuOpen, (open) => {
  if (open) {
    document.addEventListener('pointerdown', onDocPointerDown, true)
    document.addEventListener('keydown', onBomKeydown)
  } else {
    document.removeEventListener('pointerdown', onDocPointerDown, true)
    document.removeEventListener('keydown', onBomKeydown)
  }
})
watch(() => docs.activeTab, () => { bomMenuOpen.value = false })
onUnmounted(() => {
  document.removeEventListener('pointerdown', onDocPointerDown, true)
  document.removeEventListener('keydown', onBomKeydown)
})
</script>

<template>
  <footer class="statusbar">
    <template v-if="docs.activeTab">
      <span class="sb-path" :title="docs.activeTab.path ?? t('doc.untitled')">{{ docs.activeTab.path ?? t('doc.untitled') }}</span>
      <span>{{ docs.activeTab.format }}</span>
      <div class="sb-enc-wrap">
        <span class="sb-enc" :class="{ open: bomMenuOpen }" @click="bomMenuOpen = !bomMenuOpen">{{ encLabel }}</span>
        <div v-if="bomMenuOpen" class="sb-bom-menu">
          <div class="sb-bom-head">{{ tf('bom.currentLabel', encLabel) }}</div>
          <button class="sb-bom-item" type="button" :disabled="!canRemove" @click="applyBom(false)">{{ t('bom.remove') }}</button>
          <button class="sb-bom-item" type="button" :disabled="!canAdd" @click="applyBom(true)">{{ t('bom.add') }}</button>
        </div>
      </div>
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
      <!-- M1 会议最小化内置项（最小化防丢：宿主管线自治，计时继续） -->
      <span
        v-if="meetingMinimized"
        class="sb-plugin clickable sb-meeting"
        :title="t('meeting.confirmExit')"
        @click="ui.openMeetingMode()"
      >{{ tf('sb.meetingActive', meeting.elapsedText) }}</span>
      <span class="sb-spacer"></span>
      <span>{{ tf('sb.pos', ui.line, ui.column) }}</span>
    </template>
    <span v-else class="sb-idle-row">
      <span>{{ t('sb.ready') }}</span>
      <span
        v-if="meetingMinimized"
        class="sb-plugin clickable sb-meeting"
        :title="t('meeting.confirmExit')"
        @click="ui.openMeetingMode()"
      >{{ tf('sb.meetingActive', meeting.elapsedText) }}</span>
    </span>
  </footer>
</template>
