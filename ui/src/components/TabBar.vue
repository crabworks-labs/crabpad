<script setup lang="ts">
/** 标签栏：文件名 + 脏点（●）+ 关闭 ×；点击切换激活；右键弹标签菜单
 * （关闭/左侧/右侧/其他/全部——ContextMenu.vue 的 tab 形态）。
 * 行首固定工作区开关（P4 后迭代，标签栏唯一开关，侧栏头部无 ✕）：
 * Lucide panel-left-close/open 双态 SVG——展开态箭头‹（点击收起）、
 * 收起态箭头›（点击展开）、无根弹「打开文件夹为工作区」对话框。
 * 行右侧固定操作区：统一预览按钮（P4）——Lucide eye/eye-off 双态 SVG
 * （开=睁眼/关=闭眼斜杠），可预览性由 previewKind 按当前标签门控
 * （Markdown/SVG），不可预览置灰；点亮态 = 品牌珊瑚色底横线。 */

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

/** 工作区按钮三态 title：无根=打开 / 展开=收起 / 收起=展开 */
const wsTitle = computed(() => {
  if (ui.workspaceRoot === null) return t('menu.openWorkspace')
  return ui.workspaceVisible ? t('tab.wsCollapse') : t('tab.wsExpand')
})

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
        class="tab-new icon-btn ws-toggle"
        :class="{ on: ui.workspaceVisible && ui.workspaceRoot !== null }"
        :title="wsTitle"
        @click="toggleWorkspace()"
      >
        <!-- Lucide panel-left-close（展开态，箭头‹）/ panel-left-open（收起态，箭头›） -->
        <svg
          v-if="ui.workspaceVisible && ui.workspaceRoot !== null"
          width="16" height="16" viewBox="0 0 24 24" fill="none"
          stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"
        >
          <rect width="18" height="18" x="3" y="3" rx="2" />
          <path d="M9 3v18" />
          <path d="m16 15-3-3 3-3" />
        </svg>
        <svg
          v-else
          width="16" height="16" viewBox="0 0 24 24" fill="none"
          stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"
        >
          <rect width="18" height="18" x="3" y="3" rx="2" />
          <path d="M9 3v18" />
          <path d="m14 9 3 3-3 3" />
        </svg>
      </button>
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
        class="preview-toggle icon-btn"
        :class="{ on: previewable && ui.previewVisible }"
        :disabled="!previewable"
        :title="previewable ? t('tab.preview') : t('pv.unsupported')"
        @click="ui.togglePreview()"
      >
        <!-- Lucide eye（开=睁眼）/ eye-off（关=闭眼斜杠） -->
        <svg
          v-if="previewable && ui.previewVisible"
          width="16" height="16" viewBox="0 0 24 24" fill="none"
          stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"
        >
          <path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0" />
          <circle cx="12" cy="12" r="3" />
        </svg>
        <svg
          v-else
          width="16" height="16" viewBox="0 0 24 24" fill="none"
          stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"
        >
          <path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49" />
          <path d="M14.084 14.158a3 3 0 0 1-4.242-4.242" />
          <path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143" />
          <path d="m2 2 20 20" />
        </svg>
      </button>
    </div>
  </div>
</template>