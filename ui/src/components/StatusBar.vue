<script setup lang="ts">
/** 状态栏：左（路径/格式/编码/保存态）右（行,列） */

import { useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()
</script>

<template>
  <footer class="statusbar">
    <template v-if="docs.activeTab">
      <span class="sb-path" :title="docs.activeTab.path ?? '未保存'">{{ docs.activeTab.path ?? '未保存' }}</span>
      <span>{{ docs.activeTab.format }}</span>
      <span>{{ docs.activeTab.encoding }}</span>
      <span :class="{ 'sb-dirty': docs.activeTab.dirty }">
        {{ docs.activeTab.dirty ? '未保存' : '已保存' }}
      </span>
      <span class="sb-spacer"></span>
      <span>行 {{ ui.line }}，列 {{ ui.column }}</span>
    </template>
    <span v-else>就绪</span>
  </footer>
</template>
