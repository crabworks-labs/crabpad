<script setup lang="ts">
/** 标签栏：文件名 + 脏点（●）+ 关闭 ×；点击切换激活；右键弹标签菜单
 * （关闭/左侧/右侧/其他/全部——ContextMenu.vue 的 tab 形态）。
 * 行首固定工作区开关按钮（P4 后迭代）：有根 = 开/关侧栏（点亮 = 展开）；
 * 无根 = 触发「打开文件夹为工作区」对话框（文件菜单同款入口）。
 * 行右侧固定操作区：统一预览按钮（P4）——不区分文件类型的单一入口，
 * 可预览性由 previewKind 按当前标签门控（Markdown/SVG），不可预览置灰；
 * 点亮态 = 预览已开启（与非 Markdown 标签下保留开关状态的语义一致）。 */

import { computed } from 'vue'
import { sendWorkspaceOpen } from '../bridge/client'
import { t } from '../i18n'
import { previewKind } from '../preview'
import { basename, useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()

/** 当前标签是否可预览（统一门控；null = 置灰） */
const previewable = computed(() => previewKind(docs.activeTab) !== null)

/** 工作区按钮：有根开/关侧栏；无根弹打开对话框 */
function toggleWorkspace(): void {
  if (ui.workspaceRoot === null) {
    sendWorkspaceOpen()
    return
  }
  ui.workspaceVisible = !ui.workspaceVisible
}

/** 标签右键 → 标签菜单（tabId 定位，ContextMenu.vue 按 kind 分发） */
function onTabContextMenu(ev: MouseEvent, tabId: number): void {
  ev.preventDefault()
  ui.openTabContextMenu(ev.clientX, ev.clientY, tabId)
}
</script>

<template>
  <div class="tabbar-row">
    <div class="tabbar">
      <button
        type="button"
        class="tab-new ws-toggle"
        :class="{ on: ui.workspaceVisible && ui.workspaceRoot !== null }"
        :title="ui.workspaceRoot === null ? t('menu.openWorkspace') : t('tab.workspaceToggle')"
        @click="toggleWorkspace()"
      >&#x1F4C1;</button>
      <div
        v-for="(tab, i) in docs.tabs"
        :key="tab.id"
        class="tab"
        :class="{ active: i === docs.activeIndex }"
        :title="tab.path ?? t('tab.unsaved')"
        @click="docs.setActive(i)"
        @contextmenu.prevent="onTabContextMenu($event, tab.id)"
      >
        <span v-if="tab.dirty" class="dirty-dot">&#x25CF;</span>
        <span class="tab-name">{{ basename(tab.path) }}</span>
        <span class="tab-close" :title="t('tab.close')" @click.stop="docs.closeTab(i)">&#x2715;</span>
      </div>
      <button type="button" class="tab-new" :title="t('tab.new')" @click="docs.newTab()">+</button>
    </div>
    <div class="tabbar-actions">
      <button
        type="button"
        class="preview-toggle"
        :class="{ on: previewable && ui.previewVisible }"
        :disabled="!previewable"
        :title="previewable ? t('tab.preview') : t('pv.unsupported')"
        @click="ui.togglePreview()"
      >&#x29C9;</button>
    </div>
  </div>
</template>
