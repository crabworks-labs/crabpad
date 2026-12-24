<script setup lang="ts">
/** 状态栏：左（路径/格式/编码/保存态 + 大文件模式指示与窗口范围 + P-C 插件项
 * + M1 会议最小化内置项）右（行,列）。插件项来自 ctx.ui.statusBarItem 注册
 * （registry reactive 数组）。编码项菜单（重读/转码/BOM，encRules 纯规则）；
 * 路径项点击复制全路径（clipboard.ts，成功闪现「已复制」）。 */

import { computed, onUnmounted, ref, watch } from 'vue'
import { t, tf } from '../i18n'
import { copyText } from '../clipboard'
import { pluginStatusItems } from '../plugins/registry'
import { canAddBom, canRemoveBom } from '../stores/bomRules'
import { ENCODINGS, canConvert, canReinterpret } from '../stores/encRules'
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

/** 编码菜单（状态栏编码项点击；Escape/点外部/切标签收起）——重读/转码/BOM 三分组 */
const encMenuOpen = ref(false)
const encLabel = computed(() => {
  const tab = docs.activeTab
  if (!tab) return ''
  return tab.bom ? `${tab.encoding} BOM` : tab.encoding
})
const active = computed(() => docs.activeTab)
const canRemove = computed(() => (active.value ? canRemoveBom(active.value) : false))
const canAdd = computed(() => (active.value ? canAddBom(active.value) : false))
function applyBom(target: boolean): void {
  docs.setBom(target)
  encMenuOpen.value = false
}
/** 编码菜单条目（重读 + 转码，均随 encRules 置灰；当前编码/大文件/切片不可用） */
function encItems(kind: 'reread' | 'convert') {
  const tab = active.value
  const key = kind === 'reread' ? 'enc.rereadItem' : 'enc.convertItem'
  return ENCODINGS.map((enc) => ({
    enc,
    label: tf(key, enc),
    disabled: tab === null || (kind === 'reread' ? !canReinterpret(tab, enc) : !canConvert(tab, enc)),
  }))
}
function onEncClick(kind: 'reread' | 'convert', enc: string): void {
  if (kind === 'reread') void docs.reinterpretAs(enc)
  else docs.convertEncoding(enc)
  encMenuOpen.value = false
}
function onDocPointerDown(ev: PointerEvent): void {
  if (!(ev.target instanceof Element) || !ev.target.closest('.sb-enc-wrap')) encMenuOpen.value = false
}
function onEncKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape') encMenuOpen.value = false
}
watch(encMenuOpen, (open) => {
  if (open) {
    document.addEventListener('pointerdown', onDocPointerDown, true)
    document.addEventListener('keydown', onEncKeydown)
  } else {
    document.removeEventListener('pointerdown', onDocPointerDown, true)
    document.removeEventListener('keydown', onEncKeydown)
  }
})
watch(() => docs.activeTab, () => { encMenuOpen.value = false })
onUnmounted(() => {
  document.removeEventListener('pointerdown', onDocPointerDown, true)
  document.removeEventListener('keydown', onEncKeydown)
})

/** 路径点击复制（clipboard.ts；成功后闪现「已复制」1.2s） */
const copiedFlash = ref(false)
let copiedTimer: number | undefined
function copyPath(): void {
  const path = active.value?.path
  if (path === undefined || path === null) return
  void copyText(path).then((ok) => {
    if (!ok) return
    copiedFlash.value = true
    if (copiedTimer !== undefined) window.clearTimeout(copiedTimer)
    copiedTimer = window.setTimeout(() => { copiedFlash.value = false }, 1200)
  })
}
onUnmounted(() => {
  if (copiedTimer !== undefined) window.clearTimeout(copiedTimer)
})
</script>

<template>
  <footer class="statusbar">
    <template v-if="docs.activeTab">
      <span
        class="sb-path"
        :class="{ 'sb-path-clickable': docs.activeTab.path !== null }"
        :title="docs.activeTab.path ?? t('doc.untitled')"
        @click="copyPath()"
      >{{ docs.activeTab.path ?? t('doc.untitled') }}</span>
      <span v-if="copiedFlash" class="sb-copied">{{ t('sb.copied') }}</span>
      <span>{{ docs.activeTab.format }}</span>
      <div class="sb-enc-wrap">
        <span class="sb-enc" :class="{ open: encMenuOpen }" @click="encMenuOpen = !encMenuOpen">{{ encLabel }}</span>
        <div v-if="encMenuOpen" class="sb-bom-menu sb-enc-menu">
          <div class="sb-bom-head">{{ tf('bom.currentLabel', encLabel) }}</div>
          <div class="sb-enc-section first">{{ t('enc.rereadSection') }}</div>
          <button
            v-for="it in encItems('reread')"
            :key="'r' + it.enc"
            class="sb-bom-item sb-enc-item"
            type="button"
            :disabled="it.disabled"
            @click="onEncClick('reread', it.enc)"
          >{{ it.label }}</button>
          <div class="sb-enc-section">{{ t('enc.convertSection') }}</div>
          <button
            v-for="it in encItems('convert')"
            :key="'c' + it.enc"
            class="sb-bom-item sb-enc-item"
            type="button"
            :disabled="it.disabled"
            @click="onEncClick('convert', it.enc)"
          >{{ it.label }}</button>
          <div class="sb-enc-section">BOM</div>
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
      <!-- M1 会议最小化内置项（最小化防丢：宿主管线自治，计时继续）；
        有错误时红点提示（最小化期间 error 事件此前完全不可见） -->
      <span
        v-if="meetingMinimized"
        class="sb-plugin clickable sb-meeting"
        :title="meeting.lastError !== null ? `${t('sb.meetingActive')} · ${meeting.lastError}` : t('sb.meetingActive')"
        @click="ui.openMeetingMode()"
      >{{ meeting.lastError !== null ? '⚠ ' : '' }}{{ tf('sb.meetingActive', meeting.elapsedText) }}</span>
      <span class="sb-spacer"></span>
      <span>{{ tf('sb.pos', ui.line, ui.column) }}</span>
    </template>
    <span v-else class="sb-idle-row">
      <span>{{ t('sb.ready') }}</span>
      <span
        v-if="meetingMinimized"
        class="sb-plugin clickable sb-meeting"
        :title="meeting.lastError !== null ? `${t('sb.meetingActive')} · ${meeting.lastError}` : t('sb.meetingActive')"
        @click="ui.openMeetingMode()"
      >{{ meeting.lastError !== null ? '⚠ ' : '' }}{{ tf('sb.meetingActive', meeting.elapsedText) }}</span>
    </span>
  </footer>
</template>
