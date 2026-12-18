<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { AppButton, AppConfigProvider, AppModal } from 'crabpad-ui'
import { AppTitleBar } from 'crabpad-sdk/shell'
import { useWindow } from 'crabpad-sdk/window'
import { nextCount } from './counter.js'

const win = useWindow()
const count = ref(0)
const dirty = ref(false)
const lastAction = ref('Ready')
const confirmCloseOpen = ref(false)
let pendingCloseResolve = null

const menus = computed(() => [
  {
    id: 'file',
    label: 'File',
    items: [
      {
        id: 'file.new',
        label: 'New Counter',
        shortcut: 'Ctrl+N',
        action: () => {
          count.value = 0
          dirty.value = false
          lastAction.value = 'Reset counter'
        },
      },
      {
        id: 'file.save',
        label: 'Mark Saved',
        shortcut: 'Ctrl+S',
        disabled: !dirty.value,
        action: () => {
          dirty.value = false
          lastAction.value = 'Saved state'
        },
      },
      { kind: 'separator' },
      {
        id: 'file.exit',
        label: 'Exit',
        shortcut: 'Alt+F4',
        action: () => win.close(),
      },
    ],
  },
  {
    id: 'view',
    label: 'View',
    items: [
      {
        id: 'view.alwaysOnTop',
        label: 'Always on Top',
        checked: win.state.alwaysOnTop,
        action: () => {
          win.setAlwaysOnTop(!win.state.alwaysOnTop)
          lastAction.value = win.state.alwaysOnTop ? 'Pinned on top' : 'Unpinned'
        },
      },
      {
        id: 'view.center',
        label: 'Center Window',
        action: () => {
          win.center()
          lastAction.value = 'Centered window'
        },
      },
    ],
  },
])

function increment() {
  count.value = nextCount(count.value)
  dirty.value = true
  lastAction.value = `Count updated to ${count.value}`
}

function settleClose(allow) {
  confirmCloseOpen.value = false
  const resolve = pendingCloseResolve
  pendingCloseResolve = null
  resolve?.(allow)
}

let unsubClose = null
onMounted(() => {
  unsubClose = win.onCloseRequested(async event => {
    if (!dirty.value) return
    const allow = await new Promise(resolve => {
      pendingCloseResolve = resolve
      confirmCloseOpen.value = true
    })
    if (!allow) event.preventDefault()
  })
})

onBeforeUnmount(() => {
  unsubClose?.()
  unsubClose = null
})
</script>

<template>
  <AppConfigProvider abstract>
    <div class="shell">
      <AppTitleBar
        :title="dirty ? 'CrabPad Desktop App *' : 'CrabPad Desktop App'"
        :menus="menus"
      />

      <main class="workspace">
        <h1>Desktop Shell Starter</h1>
        <p>Frameless cross-platform window powered by Rust/wgpu/QuickJS and Vue 3.</p>
        <div class="actions">
          <AppButton type="primary" @click="increment">Count: {{ count }}</AppButton>
          <AppButton @click="win.toggleMaximize()">
            {{ win.state.maximized ? 'Restore' : 'Maximize' }}
          </AppButton>
        </div>
      </main>

      <footer class="statusbar">
        <span>{{ lastAction }}</span>
        <span>{{ Math.round(win.state.width) }} × {{ Math.round(win.state.height) }}</span>
      </footer>

      <AppModal v-model:show="confirmCloseOpen" preset="card" title="Unsaved Changes">
        <p>You have unsaved changes. Close anyway?</p>
        <div class="modal-actions">
          <AppButton @click="settleClose(false)">Cancel</AppButton>
          <AppButton type="error" @click="settleClose(true)">Discard and Close</AppButton>
        </div>
      </AppModal>
    </div>
  </AppConfigProvider>
</template>

<style>
body {
  margin: 0;
  background: #f6f7fb;
  color: #202431;
  font-family: sans-serif;
  font-size: 14px;
}

.shell {
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 100%;
}

.workspace {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 16px;
  padding: 28px 32px;
}

.workspace h1 {
  margin: 0;
  font-size: 24px;
  line-height: 32px;
}

.actions {
  display: flex;
  flex-direction: row;
  gap: 12px;
}

.statusbar {
  display: flex;
  flex-direction: row;
  align-items: center;
  justify-content: space-between;
  height: 26px;
  padding: 0 12px;
  background: #eceff5;
  border-top: 1px solid #dde1ea;
  font-size: 12px;
  color: #4f586b;
  flex-shrink: 0;
}

.modal-actions {
  display: flex;
  flex-direction: row;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 16px;
}
</style>
