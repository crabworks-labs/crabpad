<script setup lang="ts">
/** 标签栏：文件名 + 脏点（●）+ 关闭 ×；点击切换激活 */

import { t } from '../i18n'
import { basename, useDocuments } from '../stores/documents'

const docs = useDocuments()
</script>

<template>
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
  </div>
</template>
