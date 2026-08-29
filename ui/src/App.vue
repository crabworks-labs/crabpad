<script setup lang="ts">
/** P1 编辑器主界面：标题栏（拖动/窗口控制）+ 工具栏（打开/保存/另存为）
 * + 标签栏 + Monaco 编辑器 + 状态栏；桥消息接线见 onHostMessage。 */

import { onMounted } from 'vue'
import EditorHost from './components/EditorHost.vue'
import StatusBar from './components/StatusBar.vue'
import TabBar from './components/TabBar.vue'
import {
  onHostMessage,
  sendFileOpen,
  sendReady,
  sendSettingsGet,
  sendWindowClose,
  sendWindowDrag,
  sendWindowMax,
  sendWindowMin,
} from './bridge/client'
import { useDocuments } from './stores/documents'
import { useSettings } from './stores/settings'

const docs = useDocuments()

function onDragStart(): void {
  sendWindowDrag()
}

/** 无 path = 宿主弹系统打开对话框 */
function openFile(): void {
  sendFileOpen()
}

onHostMessage((msg) => {
  switch (msg.t) {
    case 'fileOpened':
      void docs.openFromHost(msg)
      break
    case 'fileSaved':
      docs.handleFileSaved(msg.path)
      break
    case 'fileIOError':
      window.alert(`文件${msg.op === 'open' ? '打开' : msg.op === 'saveAs' ? '另存' : '保存'}失败：${msg.error}`)
      break
    case 'settingsLoaded':
      useSettings().applyEditor(msg.editor)
      break
    case 'recentFiles':
      console.log('[bridge] recentFiles:', msg.files) // 最近文件 UI 为后续任务
      break
    case 'fileOpenCancelled':
      break // 用户取消对话框，静默
    default:
      break // init/echoReply：P0 兼容消息，暂不处理
  }
})

onMounted(() => {
  sendReady()
  sendSettingsGet()
})
</script>

<template>
  <div class="app-shell">
    <header class="titlebar">
      <span class="title">CrabPad</span>
      <div class="drag-region" @mousedown="onDragStart"></div>
      <div class="window-controls">
        <button title="最小化" @click="sendWindowMin()">&#x2013;</button>
        <button title="最大化/还原" @click="sendWindowMax()">&#x25A1;</button>
        <button title="关闭" class="close" @click="sendWindowClose()">&#x2715;</button>
      </div>
    </header>

    <div class="toolbar">
      <button @click="openFile">打开</button>
      <button :disabled="!docs.activeTab" @click="docs.saveActive()">保存</button>
      <button :disabled="!docs.activeTab" @click="docs.saveAsActive()">另存为</button>
    </div>

    <main v-if="docs.tabs.length === 0" class="main-area">
      <span>暂无打开的文件</span>
      <button class="primary" @click="openFile">打开文件</button>
    </main>
    <div v-else class="editor-area">
      <TabBar />
      <EditorHost />
    </div>

    <StatusBar />
  </div>
</template>
