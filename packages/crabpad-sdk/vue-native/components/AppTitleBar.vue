<script setup>
import { computed } from 'vue'
import AppMenuBar from './AppMenuBar.vue'

const props = defineProps({
  title: {
    type: String,
    default: '',
  },
  menus: {
    type: Array,
    default: () => [],
  },
  showControls: {
    type: Boolean,
    default: true,
  },
  minimizable: {
    type: Boolean,
    default: true,
  },
  maximizable: {
    type: Boolean,
    default: true,
  },
  closable: {
    type: Boolean,
    default: true,
  },
})

const emit = defineEmits(['menuSelect', 'minimize', 'toggleMaximize', 'close'])

function nativeWindow() {
  return globalThis.crabpad?.window || null
}

const resolvedTitle = computed(() => props.title || nativeWindow()?.state?.title || '')
const isMaximized = computed(() => !!nativeWindow()?.state?.maximized)

function onDragStart() {
  nativeWindow()?.startDragging()
}

function onDragDoubleClick() {
  if (!props.maximizable) return
  nativeWindow()?.toggleMaximize()
  emit('toggleMaximize')
}

function onMinimize() {
  nativeWindow()?.minimize()
  emit('minimize')
}

function onToggleMaximize() {
  nativeWindow()?.toggleMaximize()
  emit('toggleMaximize')
}

function onClose() {
  nativeWindow()?.close()
  emit('close')
}
</script>

<template>
  <header class="cp-titlebar">
    <div class="cp-titlebar-left">
      <slot name="brand">
        <span class="cp-titlebar-title">{{ resolvedTitle }}</span>
      </slot>
      <slot name="menu">
        <AppMenuBar
          v-if="menus && menus.length"
          :menus="menus"
          @select="item => emit('menuSelect', item)"
        />
      </slot>
    </div>

    <div
      class="cp-titlebar-drag"
      @mousedown.left="onDragStart"
      @dblclick="onDragDoubleClick"
    >
      <slot name="center" />
    </div>

    <div class="cp-titlebar-right">
      <slot name="actions" />
      <div v-if="showControls" class="cp-window-controls">
        <button
          v-if="minimizable"
          type="button"
          class="cp-win-btn"
          aria-label="Minimize"
          @click="onMinimize"
        >—</button>
        <button
          v-if="maximizable"
          type="button"
          class="cp-win-btn"
          :aria-label="isMaximized ? 'Restore' : 'Maximize'"
          @click="onToggleMaximize"
        >{{ isMaximized ? '❐' : '□' }}</button>
        <button
          v-if="closable"
          type="button"
          class="cp-win-btn cp-win-btn-close"
          aria-label="Close"
          @click="onClose"
        >✕</button>
      </div>
    </div>
  </header>
</template>

<style>
.cp-titlebar {
  display: flex;
  flex-direction: row;
  align-items: center;
  height: 36px;
  width: 100%;
  padding-left: 12px;
  background: #f3f4f6;
  color: #1f2430;
  border-bottom: 1px solid #e2e5ec;
  user-select: none;
  flex-shrink: 0;
}

.cp-titlebar-left {
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: 8px;
  height: 100%;
  flex-shrink: 0;
}

.cp-titlebar-title {
  font-size: 13px;
  font-weight: 600;
  padding-right: 4px;
}

.cp-titlebar-drag {
  display: flex;
  flex-direction: row;
  align-items: center;
  justify-content: center;
  flex: 1;
  height: 100%;
  min-width: 24px;
}

.cp-titlebar-right {
  display: flex;
  flex-direction: row;
  align-items: center;
  height: 100%;
  flex-shrink: 0;
}

.cp-window-controls {
  display: flex;
  flex-direction: row;
  align-items: center;
  height: 100%;
}

.cp-win-btn {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 42px;
  height: 100%;
  border: 0;
  background: transparent;
  color: #1f2430;
  font-size: 12px;
  cursor: pointer;
}

.cp-win-btn:hover {
  background: #e4e7ee;
}

.cp-win-btn-close:hover {
  background: #d93848;
  color: #ffffff;
}
</style>
