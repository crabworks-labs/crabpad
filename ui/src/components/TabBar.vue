<script setup lang="ts">
/** 标签栏：文件类型图标（FileIcon，按扩展名 Lucide+类型色）+ 脏点（●，
 * 脏点替换图标位——脏态信号优先）+ 文件名 + 关闭 ×；点击切换激活；右键弹
 * 标签菜单（关闭/左侧/右侧/其他/全部——ContextMenu.vue 的 tab 形态）。
 * 行首固定工作区开关（P4 后迭代，标签栏唯一开关，侧栏头部无 ✕）：
 * 纯开/关侧栏——无根时展开显示空态引导（侧栏内按钮弹打开对话框，
 * 不直接弹窗避免突兀）；Lucide panel-left-close/open 双态 SVG。
 * 行右侧固定操作区：统一预览按钮（P4）——Lucide eye/eye-off 双态 SVG
 * （开=睁眼/关=闭眼斜杠），可预览性由 previewKind 按当前标签门控
 * （Markdown/SVG），不可预览置灰；点亮态 = 品牌珊瑚色底横线。 */

import { computed, ref, watch } from 'vue'
import { t } from '../i18n'
import { previewKind } from '../preview'
import { basename, useDocuments } from '../stores/documents'
import { centerScrollLeft } from '../stores/tabScroll'
import { useUi } from '../stores/ui'
import FileIcon from './FileIcon.vue'

const docs = useDocuments()
const ui = useUi()

/** 标签条容器（活动标签居中滚动的横滚容器；外层全 overflow:hidden，唯一横滚祖先） */
const tabbarEl = ref<HTMLElement | null>(null)

/** 当前标签是否可预览（统一门控；null = 置灰） */
const previewable = computed(() => previewKind(docs.activeTab) !== null)

/** 工作区按钮 title：展开=收起 / 收起=展开 */
const wsTitle = computed(() =>
  ui.workspaceVisible ? t('tab.wsCollapse') : t('tab.wsExpand'),
)

/** 工作区按钮：开/关侧栏（无根时侧栏显示空态引导） */
function toggleWorkspace(): void {
  ui.workspaceVisible = !ui.workspaceVisible
}

/** 标签右键 → 标签菜单（tabId 定位，ContextMenu.vue 按 kind 分发） */
function onTabContextMenu(ev: MouseEvent, tabId: number): void {
  ev.preventDefault()
  ui.openTabContextMenu(ev.clientX, ev.clientY, tabId)
}

/** 活动标签自动居中（打开文件多时定位当前文件）：activeIndex 变更全路径
 * （appendTab/openFromHost/setActive/关闭补正）经单 watch 覆盖；flush post 等 DOM 更新后
 * 取 .tab.active 几何手算 scrollLeft（未溢出时 delta≈0 无可见滚动） */
watch(
  () => docs.activeIndex,
  () => {
    const c = tabbarEl.value
    if (!c) return
    const el = c.querySelector<HTMLElement>('.tab.active')
    if (!el) return
    const cRect = c.getBoundingClientRect()
    const eRect = el.getBoundingClientRect()
    c.scrollTo({
      left: centerScrollLeft(c.scrollLeft, c.clientWidth, cRect.left, eRect.left, eRect.width),
      behavior: 'smooth',
    })
  },
  { flush: 'post' },
)
</script>

<template>
  <div class="tabbar-row">
    <div class="tabbar" ref="tabbarEl">
      <button
        type="button"
        class="tab-new icon-btn ws-toggle"
        :class="{ on: ui.workspaceVisible }"
        :title="wsTitle"
        @click="toggleWorkspace()"
      >
        <!-- Lucide panel-left-close（展开态，箭头‹）/ panel-left-open（收起态，箭头›） -->
        <svg
          v-if="ui.workspaceVisible"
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
        <!-- 点亮态指示条：必须是真子元素（V 线丢弃 ::after 伪元素规则） -->
        <span class="toggle-indicator" aria-hidden="true"></span>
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
        <FileIcon v-else :name="basename(tab.path)" />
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
        <span class="toggle-indicator" aria-hidden="true"></span>
      </button>
    </div>
  </div>
</template>