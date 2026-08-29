<script setup lang="ts">
/** P1 骨架页：标题栏（拖动/窗口控制）+ 工具栏（打开）+ 主区占位 + 状态栏。
 * Task 6 将把主区替换为 Monaco 编辑器并接入标签栏。 */

function send(msg: Record<string, unknown>): void {
  window.chrome?.webview?.postMessage(msg)
}

function onDragStart(): void {
  send({ t: 'windowDrag' })
}

function openFile(): void {
  send({ t: 'fileOpen' }) // 宿主侧 Task 4 接线；此前被白名单忽略（安全）
}

function logHostMessage(ev: MessageEvent): void {
  // P1 骨架阶段：宿主消息仅控制台观察（Task 6 起由 stores 消费）
  console.log('[bridge]', ev.data)
}

window.chrome?.webview?.addEventListener('message', logHostMessage)
send({ t: 'ready' })
</script>

<template>
  <div class="app-shell">
    <header class="titlebar">
      <span class="title">CrabPad</span>
      <div class="drag-region" @mousedown="onDragStart"></div>
      <div class="window-controls">
        <button title="最小化" @click="send({ t: 'windowMin' })">&#x2013;</button>
        <button title="最大化/还原" @click="send({ t: 'windowMax' })">&#x25A1;</button>
        <button title="关闭" class="close" @click="send({ t: 'windowClose' })">&#x2715;</button>
      </div>
    </header>

    <div class="toolbar">
      <button @click="openFile">打开</button>
    </div>

    <main class="main-area">
      编辑器加载中（Task 6 接入 Monaco）…
    </main>

    <footer class="statusbar">
      <span>就绪</span>
    </footer>
  </div>
</template>
