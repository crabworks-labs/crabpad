<script setup lang="ts">
/** 标签栏：文件名 + 脏点（●）+ 关闭 ×；点击切换激活。
 * 行右侧固定操作区：统一预览按钮（P4）——不区分文件类型的单一入口，
 * 可预览性由 previewKind 按当前标签门控（Markdown/SVG），不可预览置灰；
 * 点亮态 = 预览已开启（与非 Markdown 标签下保留开关状态的语义一致）。 */

import { computed } from 'vue'
import { t } from '../i18n'
import { previewKind } from '../preview'
import { basename, useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()

/** 当前标签是否可预览（统一门控；null = 置灰） */
const previewable = computed(() => previewKind(docs.activeTab) !== null)
</script>

<template>
  <div class="tabbar-row">
    <div class="tabbar">
      <div
        v-for="(tab, i) in docs.tabs"
        :key="tab.id"
        class="tab"
        :class="{ active: i === docs.activeIndex }"
        :title="tab.path ?? t('tab.unsaved')"
        @click="docs.setActive(i)"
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
