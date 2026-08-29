<script setup lang="ts">
/** P2 主界面：标题栏（拖动/窗口控制）+ 菜单栏 + 标签栏 + Monaco 编辑器 + 状态栏
 * + 启动加载层；全局快捷键（Ctrl+O/Ctrl+S/Ctrl+Shift+S）集中于本组件，
 * 桥消息接线见 onHostMessage。 */

import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import EditorHost from './components/EditorHost.vue'
import MenuBar from './components/MenuBar.vue'
import Splash from './components/Splash.vue'
import StatusBar from './components/StatusBar.vue'
import TabBar from './components/TabBar.vue'
import {
  onHostMessage,
  sendFileOpen,
  sendRecentFiles,
  sendReady,
  sendSettingsGet,
  sendWindowClose,
  sendWindowDrag,
  sendWindowMax,
  sendWindowMin,
} from './bridge/client'
import { loadMonaco } from './monaco'
import { useDocuments } from './stores/documents'
import { useSettings } from './stores/settings'

const docs = useDocuments()

/* ---- 启动加载层：Monaco 单例装载完成 && 首个编辑器实例就绪 → 淡出 ---- */
const showSplash = ref(true)
const monacoReady = ref(false)
const editorReady = ref(false)

function onEditorReady(): void {
  editorReady.value = true
}

watch([monacoReady, editorReady], ([m, e]) => {
  if (m && e) showSplash.value = false
})

function onDragStart(): void {
  sendWindowDrag()
}

/** 无 path = 宿主弹系统打开对话框 */
function openFile(): void {
  sendFileOpen()
}

/** 全局快捷键唯一入口（EditorHost 不再重复注册，避免双发） */
function onKeydown(ev: KeyboardEvent): void {
  if (ev.defaultPrevented || !(ev.ctrlKey || ev.metaKey) || ev.altKey) return
  if (ev.code === 'KeyO' && !ev.shiftKey) {
    ev.preventDefault()
    sendFileOpen()
  } else if (ev.code === 'KeyS' && !ev.shiftKey) {
    ev.preventDefault()
    docs.saveActive()
  } else if (ev.code === 'KeyS' && ev.shiftKey) {
    ev.preventDefault()
    docs.saveAsActive()
  }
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
      docs.setRecentFiles(msg.files)
      break
    case 'fileOpenCancelled':
      break // 用户取消对话框，静默
    default:
      break // init/echoReply：P0 兼容消息，暂不处理
  }
})

onMounted(() => {
  window.addEventListener('keydown', onKeydown)
  sendReady()
  sendSettingsGet()
  sendRecentFiles() // 预热最近文件列表（文件菜单展开时还会刷新）
  void loadMonaco()
    .then(() => {
      monacoReady.value = true
    })
    .catch((err: unknown) => {
      // 失败也放行加载层（EditorHost 侧同样兜底 emit ready），后续文件打开再报错
      console.error('[monaco] 装载失败', err)
      monacoReady.value = true
    })
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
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

    <MenuBar />

    <div class="editor-area">
      <TabBar v-if="docs.tabs.length > 0" />
      <div class="editor-stack">
        <EditorHost @ready="onEditorReady" />
        <div v-if="docs.tabs.length === 0" class="main-area">
          <span>暂无打开的文件</span>
          <button class="primary" @click="openFile">打开文件</button>
        </div>
      </div>
    </div>

    <StatusBar />

    <Transition name="splash">
      <Splash v-if="showSplash" />
    </Transition>
  </div>
</template>
